//! Connects a run's rules to the models they call.
//!
//! The CLI and the MCP server share this module, so a configuration needs the
//! same credentials and budget, and reaches the same models, on both (ADR 0060).
use std::{path::PathBuf, sync::Arc};

use omnicaliber_core::{
    accounting::Account,
    config::{Config, Selected},
    decision_cache::DecisionCache,
    decisions::{
        Dialect, OpenRouter, OpenRouterConfig, PARALLEL_DECISIONS_ENDPOINT, ProviderConfig,
    },
    execution::{file_type::DeferredModel, model_calls::ModelService, run::RunServices},
    extractors::ConfiguredPrograms,
    plugins::Host,
    rule_services::{RuleService, RuleServices},
};

use crate::{CacheArguments, HostArguments, env_api_key_at};

/// The providers that a configuration names.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Providers {
    decisions: ProviderConfig,
    parallel: OpenRouterConfig,
}

impl Providers {
    pub(crate) fn of(config: &Config) -> Self {
        Self {
            decisions: config.decisions.clone(),
            parallel: config.parallel.clone(),
        }
    }
}

pub(super) const REVIEW_MODEL: &str = "openai/gpt-4.1-mini";
pub(super) const REVIEW_LIMIT: u32 = 2048;

/// Which model services the selected rules use.
#[derive(Clone, Copy, Default)]
pub(crate) struct Needs {
    services: RuleServices,
    /// A worker rule calls models through the host.
    workers: bool,
}

impl Needs {
    /// Built-in rules gate on the decision model, not on host services in
    /// general: rules such as `omnicaliber/url-reachability` use other services,
    /// so they must not force a credential (ADR 0028).
    ///
    /// # Errors
    /// Reports a worker rule that calls models when there is no budget. A worker
    /// decides its own requests, so only an account can bound them.
    pub(crate) fn of<'a>(
        host: &Host,
        rules: impl IntoIterator<Item = &'a Selected>,
        access: &ModelAccess,
    ) -> Result<Self, String> {
        // Input preparation during an estimate has no model callbacks.
        let workers_run =
            !access.planning && !matches!(host.programs(), ConfiguredPrograms::Blocked { .. });
        let mut needs = Self::default();
        for selected in rules {
            for rule in &selected.builtin {
                for service in rule.metadata().services().iter() {
                    needs.services = needs.services.with(service);
                }
            }
            for rule in selected.workers.iter().filter(|_| workers_run) {
                if host.calls_models(rule)? {
                    if access.account.is_none() {
                        return Err(format!(
                            "{} calls models, which needs --budget with price assumptions",
                            rule.id()
                        ));
                    }
                    needs.workers = true;
                }
            }
        }
        if needs.services.contains(RuleService::DocumentReview) && access.account.is_none() {
            return Err(
                "approved document review requires --budget with decision and generation prices"
                    .into(),
            );
        }
        if needs.workers {
            needs.services = needs.services.with(RuleService::DecisionModel);
        }
        Ok(needs)
    }
}

/// The decision cache, opened once and shared by every client of a run.
pub(crate) type SharedCache = Arc<tokio::sync::Mutex<Option<DecisionCache>>>;

/// Connected providers; each is absent when no selected rule needs it.
#[derive(Default)]
pub(crate) struct ModelServices {
    pub(crate) provider: Option<OpenRouter>,
    /// Serves worker rules that call models.
    pub(crate) workers: Option<ModelService>,
    /// Classifies files when no selected rule calls the model. It connects only
    /// when a file's signals leave its type open.
    pub(crate) classifier: Option<DeferredModel>,
}

impl ModelServices {
    /// What a run takes from its host.
    pub(crate) fn into_services(self, network: crate::Network) -> RunServices {
        RunServices {
            provider: self.provider,
            classifier: self.classifier,
            workers: self.workers,
            network: Some(network),
        }
    }

    fn deferred(classifier: DeferredModel) -> Self {
        Self {
            classifier: Some(classifier),
            ..Self::default()
        }
    }

    fn new(model: OpenRouter, verifier: Option<OpenRouter>, needs: Needs) -> Result<Self, String> {
        // Worker rules share the ledger and the cache, but not the verifier.
        let workers = needs
            .workers
            .then(|| ModelService::new(model.clone()))
            .transpose()?;
        let provider = match verifier {
            Some(verifier) => model.with_verifier(verifier),
            None => model,
        };
        Ok(Self {
            provider: Some(provider),
            workers,
            classifier: None,
        })
    }
}

/// Where a host finds credentials and its decision cache, and what it meters.
#[derive(Clone)]
pub(crate) struct ModelAccess {
    /// Relative dotenv and cache paths resolve here.
    root: PathBuf,
    env_file: Option<PathBuf>,
    no_env_file: bool,
    cache: CacheArguments,
    diagnostics: Option<omnicaliber_core::cache_diagnostics::Diagnostics>,
    trace: Option<(PathBuf, PathBuf)>,
    pub(super) charges: Option<omnicaliber_core::accounting::Charges>,
    track_utilization: bool,
    account: Option<Account>,
    /// Estimates requests without sending them, so it needs no credential.
    planning: bool,
}

impl ModelAccess {
    pub(crate) fn new(
        args: &HostArguments,
        planning: bool,
        root: PathBuf,
        account: Option<Account>,
    ) -> Self {
        Self {
            root,
            env_file: args.env_file.clone(),
            no_env_file: args.no_env_file,
            cache: args.cache.clone(),
            diagnostics: None,
            trace: None,
            charges: None,
            track_utilization: false,
            account,
            planning,
        }
    }

    pub(crate) fn with_utilization(mut self, enabled: bool) -> Self {
        self.track_utilization = enabled;
        self
    }

    pub(crate) fn with_diagnostics(
        mut self,
        diagnostics: Option<omnicaliber_core::cache_diagnostics::Diagnostics>,
    ) -> Self {
        self.diagnostics = diagnostics;
        self
    }

    pub(crate) fn with_trace(mut self, trace: Option<(PathBuf, PathBuf)>) -> Self {
        self.trace = trace;
        self
    }

    pub(crate) const fn account(&self) -> Option<&Account> {
        self.account.as_ref()
    }

    fn key(&self, variable: &str) -> Result<String, String> {
        if self.planning || self.account.as_ref().is_some_and(Account::is_cache_only) {
            return Ok("planning-only".into());
        }
        env_api_key_at(
            variable,
            self.no_env_file,
            self.env_file.as_deref(),
            &self.root,
        )
    }

    fn model_key(&self, providers: &Providers) -> Result<String, String> {
        match providers.decisions.credential_variable() {
            Some(variable) => self.key(variable),
            None => Ok(String::new()),
        }
    }

    /// Connect what `needs` names, and defer the model that classification
    /// might use. `cache` is opened once and reused by later runs, so its warm
    /// in-memory layer survives between them.
    ///
    /// # Errors
    /// Reports a missing credential, or a model that the budget doesn't price.
    pub(crate) async fn connect(
        &self,
        providers: &Providers,
        needs: Needs,
        cache: &SharedCache,
    ) -> Result<ModelServices, String> {
        if !needs.services.contains(RuleService::DecisionModel) {
            let (access, providers, cache) = (self.clone(), providers.clone(), Arc::clone(cache));
            return Ok(ModelServices::deferred(DeferredModel::new(move || {
                let (access, providers, cache) =
                    (access.clone(), providers.clone(), Arc::clone(&cache));
                Box::pin(async move {
                    let key = access.model_key(&providers)?;
                    let mut cache = cache.lock().await;
                    access.model(&providers, &key, &mut cache).await
                })
            })));
        }
        let key = self.model_key(providers)?;
        let mut cache = cache.lock().await;
        let model = self.model(providers, &key, &mut cache).await?;
        let verifier = needs
            .services
            .contains(RuleService::WebSearch)
            .then(|| self.verifier(providers, &self.key("PARALLEL_API_KEY")?, cache.as_ref()))
            .transpose()?;
        let model = self.review_model(model, providers, needs, &key)?;
        ModelServices::new(model, verifier, needs)
    }

    fn review_model(
        &self,
        model: OpenRouter,
        providers: &Providers,
        needs: Needs,
        key: &str,
    ) -> Result<OpenRouter, String> {
        if !needs.services.contains(RuleService::DocumentReview) {
            return Ok(model);
        }
        if providers.decisions.provider != omnicaliber_core::decisions::Provider::Openrouter
            || providers.decisions.endpoint.is_some()
        {
            return Err("approved document review requires the default OpenRouter endpoint".into());
        }
        let generator = omnicaliber_core::generation::Client::new(
            key,
            omnicaliber_core::generation::Config {
                model: REVIEW_MODEL.into(),
                endpoint: "https://openrouter.ai/api/v1/chat/completions".into(),
                max_tokens: REVIEW_LIMIT,
                timeout_seconds: providers.decisions.settings.timeout_seconds,
            },
            self.account
                .clone()
                .ok_or("document review requires --budget")?,
        )?;
        Ok(model.with_review_generator(if self.cache.network.no_cache {
            generator.without_cache()
        } else {
            generator
        }))
    }

    async fn model(
        &self,
        providers: &Providers,
        key: &str,
        cache: &mut Option<DecisionCache>,
    ) -> Result<OpenRouter, String> {
        let provider = providers.decisions.clone().build(key)?;
        if !self.cache.network.no_cache && !self.planning && cache.is_none() {
            let opened = DecisionCache::open(
                self.cache.network.database(&self.root),
                std::time::Duration::from_secs(self.cache.cache_ttl_seconds),
                &self.cache.cache_namespace,
            )
            .await?;
            let opened = if let Some(lookup) = self.cache.remote.clone() {
                opened.with_remote_lookup(move |key| lookup.clone().get(key))
            } else if self.track_utilization {
                opened.track_utilization().await?
            } else {
                opened
            };
            *cache = Some(if let Some((path, salt)) = &self.trace {
                let bytes = std::fs::read(salt).map_err(|_| "cannot read trace salt")?;
                opened.with_trace(
                    path,
                    bytes
                        .try_into()
                        .map_err(|_| "trace salt must contain 32 bytes")?,
                )?
            } else {
                opened
            });
        }
        self.metered(provider, cache.as_ref())
    }

    /// The web-grounded verifier for `omnicaliber/fact-check`.
    fn verifier(
        &self,
        providers: &Providers,
        key: &str,
        cache: Option<&DecisionCache>,
    ) -> Result<OpenRouter, String> {
        let verifier = OpenRouter::with_endpoint_dialect(
            key,
            providers.parallel.clone(),
            PARALLEL_DECISIONS_ENDPOINT,
            Dialect::ParallelGrounded,
        )?;
        self.metered(verifier, cache)
    }

    fn metered(
        &self,
        mut provider: OpenRouter,
        cache: Option<&DecisionCache>,
    ) -> Result<OpenRouter, String> {
        if let Some(cache) = cache {
            provider = provider.with_cache(cache.clone());
        }
        if let Some(d) = &self.diagnostics {
            provider = provider.with_cache_diagnostics(d.clone());
        }
        match &self.account {
            Some(account) => provider.with_account(account.clone()),
            None => Ok(if let Some(charges) = &self.charges {
                provider.with_charges(charges.clone())
            } else {
                provider
            }),
        }
    }
}

/// A connected client, and the settings and credential that it was built from.
struct Connected {
    providers: Providers,
    key: String,
    client: OpenRouter,
}

impl Connected {
    fn serves(&self, providers: &Providers, key: &str) -> bool {
        self.providers == *providers && self.key == key
    }
}

/// What a session keeps between calls.
#[derive(Default)]
struct Connections {
    cache: Option<DecisionCache>,
    model: Option<Connected>,
    verifier: Option<Connected>,
}

/// Model access for a server session. Calls share one cache and one client, so
/// the configured concurrency and rate-limit pauses hold across simultaneous
/// calls. With a budget they also share one ledger, so the ceiling covers the
/// whole session (ADR 0020).
#[derive(Clone)]
pub(crate) struct SessionModels {
    access: ModelAccess,
    /// The launch configuration's providers, which the budget priced. Without a
    /// budget, each call uses the configuration that it reads.
    priced: Option<Providers>,
    connections: Arc<tokio::sync::Mutex<Connections>>,
}

impl SessionModels {
    /// With a budget, connect the decision model at once, so that its missing
    /// credential or price stops the launch and not a later call. The verifier
    /// connects when a call first needs it.
    pub(crate) async fn launch(
        access: ModelAccess,
        config: impl FnOnce() -> Result<Providers, String>,
    ) -> Result<Self, String> {
        let priced = access.account.is_some().then(config).transpose()?;
        let session = Self {
            access,
            priced,
            connections: Arc::default(),
        };
        if let Some(providers) = &session.priced {
            let mut connections = session.connections.lock().await;
            session.model(providers, &mut connections).await?;
        }
        Ok(session)
    }

    pub(crate) const fn account(&self) -> Option<&Account> {
        self.access.account()
    }

    /// Connect what `rules` need for one call, where `configured` is the
    /// configuration that the call read.
    pub(crate) async fn connect<'a>(
        &self,
        configured: &Providers,
        host: &Host,
        rules: impl IntoIterator<Item = &'a Selected>,
    ) -> Result<ModelServices, String> {
        let needs = Needs::of(host, rules, &self.access)?;
        // A budgeted session is already connected.
        if !needs.services.contains(RuleService::DecisionModel) && self.priced.is_none() {
            let (session, providers) = (self.clone(), configured.clone());
            return Ok(ModelServices::deferred(DeferredModel::new(move || {
                let (session, providers) = (session.clone(), providers.clone());
                Box::pin(async move {
                    let mut connections = session.connections.lock().await;
                    session.model(&providers, &mut connections).await
                })
            })));
        }
        let providers = self.priced.as_ref().unwrap_or(configured);
        let mut connections = self.connections.lock().await;
        let model = self.model(providers, &mut connections).await?;
        let verifier = if needs.services.contains(RuleService::WebSearch) {
            Some(self.verifier(providers, &mut connections)?)
        } else {
            None
        };
        let connected = connections
            .model
            .as_ref()
            .ok_or("missing connected decision model")?;
        let model = self
            .access
            .review_model(model, providers, needs, &connected.key)?;
        ModelServices::new(model, verifier, needs)
    }

    async fn model(
        &self,
        providers: &Providers,
        connections: &mut Connections,
    ) -> Result<OpenRouter, String> {
        // The launch credential lasts for a budgeted session.
        if self.priced.is_some()
            && let Some(connected) = &connections.model
        {
            return Ok(connected.client.clone());
        }
        let key = self.access.model_key(providers)?;
        if let Some(connected) = &connections.model
            && connected.serves(providers, &key)
        {
            return Ok(connected.client.clone());
        }
        let client = self
            .access
            .model(providers, &key, &mut connections.cache)
            .await?;
        connections.model = Some(Connected {
            providers: providers.clone(),
            key,
            client: client.clone(),
        });
        Ok(client)
    }

    fn verifier(
        &self,
        providers: &Providers,
        connections: &mut Connections,
    ) -> Result<OpenRouter, String> {
        let key = self.access.key("PARALLEL_API_KEY")?;
        if let Some(connected) = &connections.verifier
            && connected.serves(providers, &key)
        {
            return Ok(connected.client.clone());
        }
        let client = self
            .access
            .verifier(providers, &key, connections.cache.as_ref())?;
        connections.verifier = Some(Connected {
            providers: providers.clone(),
            key,
            client: client.clone(),
        });
        Ok(client)
    }
}
