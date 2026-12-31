//! Awaitable Noul decisions with shared provider concurrency and cooldown.
use crate::runtime_time::Instant;
use crate::{accounting::RequestContext, cancellation::Cancellation, execution::ExecutionError};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc, time::Duration};
use tokio::sync::{Mutex, Semaphore};

mod config;
#[cfg(not(target_arch = "wasm32"))]
mod pangram;
pub use config::{Provider, ProviderConfig};
#[cfg(not(target_arch = "wasm32"))]
pub use pangram::{Detection, DetectionInput, Passage};
pub mod transport;
use transport::DecisionTransport;

/// A request was planned, or its judgments were evaluated and validated.
/// Callers must match the outcome before using probabilities or findings.
#[derive(Clone, Debug, PartialEq)]
#[must_use]
pub enum DecisionOutcome<T> {
    /// Work was estimated without evaluating any questions.
    Planned,
    /// Validated judgments, including answers reused from the cache.
    Evaluated(T),
}

/// The Parallel Decisions API endpoint for the web-grounded verifier dialect.
pub const PARALLEL_DECISIONS_ENDPOINT: &str = "https://api.parallel.ai/v1/decisions";

/// A typed yes/no question; the answer is a probability.
#[derive(Clone, Debug, Serialize)]
pub struct NoulQuestion {
    #[serde(rename = "type")]
    kind: &'static str,
    /// A single judgment to make about the supplied state.
    pub instructions: String,
}
impl NoulQuestion {
    /// Construct a Noul question.
    #[must_use]
    pub fn new(instructions: impl Into<String>) -> Self {
        Self {
            kind: "noul",
            instructions: instructions.into(),
        }
    }
}

/// A typed ordinal question; the answer is a bounded score in `0.0..=1.0`.
///
/// Used for a System One `score` primitive (the overlay's salience estimate),
/// distinct from the yes/no `noul`. Both share the request and cache machinery.
#[derive(Clone, Debug, Serialize)]
pub struct ScoreQuestion {
    #[serde(rename = "type")]
    kind: &'static str,
    /// A single ordinal judgment to make about the supplied state.
    pub instructions: String,
}
impl ScoreQuestion {
    /// Construct a Score question.
    #[must_use]
    pub fn new(instructions: impl Into<String>) -> Self {
        Self {
            kind: "score",
            instructions: instructions.into(),
        }
    }
}

/// A typed bounded-pick question; the answer is one calibrated score per option.
///
/// A System One `Choice` (the sibling of `noul`/`score`): the model picks one
/// value from a closed set, yielding a probability per option rather than a
/// string to parse (ADR 0026). The caller takes the argmax and gates on its
/// calibrated score, routing the uncertain middle to `unknown`.
///
/// `options` and `version` ride in the request body, so the decision cache key
/// changes whenever the candidate set or the question wording changes: adding a
/// conceptual type to the config widens `options` and invalidates the affected
/// cache rows (ADR 0026), and a reworded question bumps `version`.
#[derive(Clone, Debug, Serialize)]
pub struct ChoiceQuestion {
    #[serde(rename = "type")]
    kind: &'static str,
    /// The single bounded pick to make about the supplied state.
    pub instructions: String,
    /// The closed candidate set, in canonical (sorted) order.
    pub options: Vec<String>,
    /// Question wording version, folded into the cache key.
    pub version: u32,
}
impl ChoiceQuestion {
    /// Construct a Choice question over a candidate set.
    ///
    /// Options are deduplicated and sorted so the cache key depends on the set,
    /// not the order the caller happened to list it in.
    #[must_use]
    pub fn new(instructions: impl Into<String>, options: impl IntoIterator<Item = String>) -> Self {
        let mut options: Vec<String> = options.into_iter().collect();
        options.sort();
        options.dedup();
        Self {
            kind: "choice",
            instructions: instructions.into(),
            options,
            version: 1,
        }
    }

    /// Set the question version folded into the cache key.
    #[must_use]
    pub fn with_version(mut self, version: u32) -> Self {
        self.version = version;
        self
    }
}

/// A validated answer to a [`ChoiceQuestion`]: one calibrated score per option.
#[derive(Clone, Debug, PartialEq, Default, Deserialize, Serialize)]
pub struct ChoiceAnswer {
    /// Calibrated score in `0.0..=1.0` for each candidate option.
    pub scores: BTreeMap<String, f64>,
}
impl ChoiceAnswer {
    /// The highest-scoring option and its calibrated score, if any.
    /// Ties break on the option name so the pick is deterministic.
    #[must_use]
    pub fn best(&self) -> Option<(&str, f64)> {
        self.scores
            .iter()
            .max_by(|a, b| {
                a.1.partial_cmp(b.1)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| b.0.cmp(a.0))
            })
            .map(|(option, score)| (option.as_str(), *score))
    }
}

/// A single named judgment: a `noul` boolean, an ordinal `score`, or a bounded
/// `choice`. Noul and score answer as a probability; choice answers as one
/// calibrated score per option.
#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
pub enum Question {
    /// A yes/no judgment answered with a probability.
    Noul(NoulQuestion),
    /// An ordinal judgment answered with a bounded score.
    Score(ScoreQuestion),
    /// A bounded pick answered with one calibrated score per option.
    Choice(ChoiceQuestion),
}
impl Question {
    /// The wire `type` an answer to this question must carry.
    fn kind(&self) -> &'static str {
        match self {
            Self::Noul(_) => "noul",
            Self::Score(_) => "score",
            Self::Choice(_) => "choice",
        }
    }
    /// The candidate option set, for a `choice` question only.
    fn options(&self) -> Option<&[String]> {
        match self {
            Self::Choice(question) => Some(&question.options),
            _ => None,
        }
    }
}
impl From<NoulQuestion> for Question {
    fn from(question: NoulQuestion) -> Self {
        Self::Noul(question)
    }
}
impl From<ScoreQuestion> for Question {
    fn from(question: ScoreQuestion) -> Self {
        Self::Score(question)
    }
}
impl From<ChoiceQuestion> for Question {
    fn from(question: ChoiceQuestion) -> Self {
        Self::Choice(question)
    }
}

/// Selects request encoding, authentication, and answer interpretation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dialect {
    /// OpenRouter/Jev: `Authorization: Bearer`, ungrounded, no citations. The
    /// default, so every existing caller speaks it unchanged.
    #[default]
    Jev,
    /// Parallel Decisions: `x-api-key`, web-grounded, request-level citations.
    ParallelGrounded,
    /// Local text decisions without authentication, using System One criteria.
    SystemOne,
}
impl Dialect {
    /// Whether this dialect grounds answers in retrieved web evidence.
    #[must_use]
    pub const fn web_grounded(self) -> bool {
        matches!(self, Self::ParallelGrounded)
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn auth_header(self) -> reqwest::header::HeaderName {
        match self {
            Self::Jev | Self::SystemOne => reqwest::header::AUTHORIZATION,
            Self::ParallelGrounded => reqwest::header::HeaderName::from_static("x-api-key"),
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn auth_value(self, key: &str) -> String {
        match self {
            Self::Jev | Self::SystemOne => format!("Bearer {key}"),
            Self::ParallelGrounded => key.to_owned(),
        }
    }
    /// The environment variable that supplies this dialect's credential, named in
    /// credential errors so an operator knows which key to set.
    #[cfg(not(target_arch = "wasm32"))]
    fn key_name(self) -> &'static str {
        match self {
            Self::Jev | Self::SystemOne => "OPENROUTER_API_KEY",
            Self::ParallelGrounded => "PARALLEL_API_KEY",
        }
    }
    /// The provider named in request errors.
    const fn provider(self) -> &'static str {
        match self {
            Self::Jev => "OpenRouter",
            Self::ParallelGrounded => "Parallel",
            Self::SystemOne => "System One",
        }
    }
    /// The body sent on the wire. Parallel Decisions rejects unknown fields, so
    /// the model name and the cache-only dialect tag stay out of its requests.
    fn wire(self, body: &serde_json::Value) -> serde_json::Value {
        let mut wire = body.clone();
        if self == Self::ParallelGrounded
            && let Some(fields) = wire.as_object_mut()
        {
            fields.remove("model");
            fields.remove("dialect");
        }
        wire
    }
    /// Tag grounded requests so they cannot reuse a Jev answer from the same
    /// endpoint and model. System One has a separate cache body.
    fn body_tag(self) -> Option<&'static str> {
        match self {
            Self::Jev | Self::SystemOne => None,
            Self::ParallelGrounded => Some("parallel-grounded"),
        }
    }
}

/// A web source behind a grounded answer: its URL, an optional page title, and
/// the passages the provider relied on. Citations are request-level, which is
/// why a grounded verdict binds one claim per request (ADR 0023).
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Citation {
    /// Source webpage address.
    pub url: String,
    /// Page heading, when the provider supplies one.
    #[serde(default)]
    pub title: Option<String>,
    /// Relevant passages drawn from the source.
    #[serde(default)]
    pub excerpts: Vec<String>,
}

/// Validated answers with any web-grounding evidence that accompanied them.
/// Jev answers carry no citations; a grounded dialect carries request-level ones.
#[derive(Clone, Debug, PartialEq, Default, Deserialize, Serialize)]
pub struct Grounded {
    /// Every requested `noul`/`score` answer as a probability in `0.0..=1.0`.
    pub answers: BTreeMap<String, f64>,
    /// Every requested `choice` answer as calibrated per-option scores. Empty
    /// for a call with no choice questions; defaulted so cassettes and cache
    /// rows recorded before the choice primitive deserialize unchanged.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub choices: BTreeMap<String, ChoiceAnswer>,
    /// Web sources behind the call, empty for an ungrounded dialect.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub citations: Vec<Citation>,
}

impl Grounded {
    fn trial_scores(&self) -> Vec<(String, f64)> {
        let mut scores: Vec<_> = self.answers.iter().map(|(k, v)| (k.clone(), *v)).collect();
        for (question, choice) in &self.choices {
            for (option, score) in &choice.scores {
                scores.push((format!("{question}[{option}]"), *score));
            }
        }
        scores
    }
}

/// Provider settings shared by every clone of a client.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OpenRouterConfig {
    /// Decision model identifier.
    pub model: String,
    /// Maximum simultaneous HTTP requests.
    pub concurrency: usize,
    /// Retries after HTTP 429 or 5xx responses, at most ten.
    pub max_retries: u32,
    /// Total deadline per decision, including queueing and retries.
    pub timeout_seconds: u64,
}
impl Default for OpenRouterConfig {
    fn default() -> Self {
        Self {
            model: "typesafe/jev-1.14".into(),
            concurrency: 4,
            max_retries: 3,
            timeout_seconds: 120,
        }
    }
}

fn displayable_model(model: &str, key: &str) -> bool {
    model.len() <= 128
        && (key.is_empty() || !model.contains(key))
        && model.split('/').all(|part| {
            !part.is_empty()
                && !part.to_ascii_lowercase().starts_with("sk-")
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-:".contains(&b))
        })
}

struct Shared {
    show_model: bool,
    slots: Semaphore,
    cooldown: Mutex<Instant>,
}

#[derive(Clone)]
enum Backend {
    Decisions(Arc<dyn DecisionTransport>),
    #[cfg(not(target_arch = "wasm32"))]
    Pangram(reqwest::Client),
}

impl Backend {
    #[cfg_attr(
        target_arch = "wasm32",
        expect(
            clippy::unnecessary_wraps,
            reason = "only native builds include the fallible Pangram branch"
        )
    )]
    fn decisions(&self) -> Result<&dyn DecisionTransport, &'static str> {
        match self {
            Self::Decisions(transport) => Ok(transport.as_ref()),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Pangram(_) => Err("Pangram cannot answer decision questions"),
        }
    }
}

/// Clone this client to share connection pooling, queueing, and rate-limit pauses.
#[derive(Clone)]
pub struct OpenRouter {
    backend: Backend,
    #[cfg(not(target_arch = "wasm32"))]
    endpoint: String,
    dialect: Dialect,
    settings: OpenRouterConfig,
    shared: Arc<Shared>,
    account: Option<crate::accounting::Account>,
    charges: Option<crate::accounting::Charges>,
    selections: Option<std::sync::mpsc::Sender<crate::accounting::Selection>>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) cache: Option<crate::decision_cache::DecisionCache>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) diagnostics: Option<crate::cache_diagnostics::Diagnostics>,
    #[cfg(not(target_arch = "wasm32"))]
    cassette: Option<crate::decision_cassette::Cassette>,
    #[cfg(not(target_arch = "wasm32"))]
    host_cache_identity: Option<String>,
    artifact: Option<String>,
    sources: BTreeMap<String, crate::accounting::context::SourceSnapshot>,
    cancel: Option<Cancellation>,
    /// A distinct web-grounded verifier for fact-checking, when configured. The
    /// main client stays the local/ungrounded decision provider; a grounded
    /// verifier rides alongside so the omnicaliber/fact-check rule can reach it without a
    /// second provider threaded through every lint entry point (ADR 0023).
    verifier: Option<Arc<OpenRouter>>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) review_generator: Option<Arc<crate::generation::Client>>,
}
impl OpenRouter {
    /// Construct a provider with a host-owned transport and no persistent cache.
    /// The host retains credentials; the core enforces policy and accounting.
    /// For caches and cassettes, `cache_identity` must identify the endpoint and
    /// any deployment or routing settings that affect answers. Omit credentials.
    /// # Errors
    /// Rejects invalid concurrency, retry, timeout, or model settings.
    pub fn with_transport(
        settings: OpenRouterConfig,
        transport: Arc<dyn DecisionTransport>,
        cache_identity: &str,
    ) -> Result<Self, String> {
        Self::with_backend(settings, Backend::Decisions(transport), cache_identity)
    }

    fn with_backend(
        settings: OpenRouterConfig,
        backend: Backend,
        cache_identity: &str,
    ) -> Result<Self, String> {
        if settings.concurrency == 0
            || settings.concurrency > 1024
            || settings.max_retries > 10
            || settings.timeout_seconds == 0
            || settings.timeout_seconds > 3600
            || settings.model.trim().is_empty()
        {
            return Err("invalid decision provider settings".into());
        }
        if cache_identity.trim().is_empty() {
            return Err("host transport requires a cache identity".into());
        }
        Ok(Self {
            shared: Arc::new(Shared {
                show_model: displayable_model(&settings.model, ""),
                slots: Semaphore::new(settings.concurrency),
                cooldown: Mutex::new(Instant::now()),
            }),
            settings,
            backend,
            dialect: Dialect::Jev,
            account: None,
            charges: None,
            selections: None,
            artifact: None,
            sources: BTreeMap::new(),
            cancel: None,
            #[cfg(not(target_arch = "wasm32"))]
            review_generator: None,
            verifier: None,
            #[cfg(not(target_arch = "wasm32"))]
            endpoint: "host-transport".into(),
            #[cfg(not(target_arch = "wasm32"))]
            host_cache_identity: Some(format!("host-transport:{cache_identity}")),
            #[cfg(not(target_arch = "wasm32"))]
            cache: None,
            #[cfg(not(target_arch = "wasm32"))]
            diagnostics: None,
            #[cfg(not(target_arch = "wasm32"))]
            cassette: None,
        })
    }

    /// Create a client for the `OpenRouter` Decisions API.
    ///
    /// # Errors
    /// Rejects an empty key, invalid settings, or an invalid authorization header.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new(key: &str, settings: OpenRouterConfig) -> Result<Self, String> {
        Self::with_endpoint(key, settings, "https://openrouter.ai/api/alpha/decisions")
    }

    /// Create a client for a compatible endpoint, including a local test server.
    /// Speaks the default [`Dialect::Jev`].
    ///
    /// # Errors
    /// Rejects invalid credentials, settings, or endpoint URLs.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn with_endpoint(
        key: &str,
        settings: OpenRouterConfig,
        endpoint: &str,
    ) -> Result<Self, String> {
        Self::with_endpoint_dialect(key, settings, endpoint, Dialect::Jev)
    }

    /// Create a client for an endpoint speaking a specific [`Dialect`]. The
    /// dialect selects the authentication header and whether answers ground in
    /// retrieved web evidence (ADR 0023).
    ///
    /// # Errors
    /// Rejects invalid credentials, settings, or endpoint URLs.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn with_endpoint_dialect(
        key: &str,
        settings: OpenRouterConfig,
        endpoint: &str,
        dialect: Dialect,
    ) -> Result<Self, String> {
        if dialect != Dialect::SystemOne && key.trim().is_empty() {
            return Err(format!(
                "{} is required for remote rules",
                dialect.key_name()
            ));
        }
        if settings.concurrency == 0
            || settings.concurrency > 1024
            || settings.max_retries > 10
            || settings.timeout_seconds == 0
            || settings.timeout_seconds > 3600
            || settings.model.trim().is_empty()
        {
            return Err("invalid OpenRouter settings: concurrency 1..1024, retries 0..10, timeout 1..3600, nonempty model required".into());
        }
        let url = reqwest::Url::parse(endpoint).map_err(|_| "invalid decision endpoint")?;
        if !matches!(url.scheme(), "http" | "https")
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err("decision endpoint must be an HTTP(S) URL without credentials".into());
        }
        let mut headers = reqwest::header::HeaderMap::new();
        if dialect != Dialect::SystemOne {
            let mut authorization =
                reqwest::header::HeaderValue::from_str(&dialect.auth_value(key))
                    .map_err(|_| format!("invalid {}", dialect.key_name()))?;
            authorization.set_sensitive(true);
            headers.insert(dialect.auth_header(), authorization);
        }
        let http = reqwest::Client::builder()
            .default_headers(headers)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(settings.timeout_seconds))
            .build()
            .map_err(|_| "could not create OpenRouter HTTP client")?;
        let shared = Arc::new(Shared {
            show_model: displayable_model(&settings.model, key.trim()),
            slots: Semaphore::new(settings.concurrency),
            cooldown: Mutex::new(Instant::now()),
        });
        Ok(Self {
            backend: Backend::Decisions(Arc::new(transport::HttpTransport {
                client: http,
                endpoint: endpoint.into(),
            })),
            endpoint: endpoint.into(),
            dialect,
            settings,
            shared,
            account: None,
            charges: None,
            selections: None,
            cache: None,
            #[cfg(not(target_arch = "wasm32"))]
            diagnostics: None,
            cassette: None,
            artifact: None,
            sources: BTreeMap::new(),
            cancel: None,
            #[cfg(not(target_arch = "wasm32"))]
            review_generator: None,
            verifier: None,
            host_cache_identity: None,
        })
    }

    /// Supply the companion client for rules that declare document review.
    /// The review engine verifies that the clients share a budget.
    #[cfg(not(target_arch = "wasm32"))]
    #[must_use]
    pub fn with_review_generator(mut self, client: crate::generation::Client) -> Self {
        self.review_generator = Some(Arc::new(client));
        self
    }

    /// Attach a distinct web-grounded verifier used only for omnicaliber/fact-check verdicts.
    /// The main client remains the local decision provider (the egress gate and
    /// ungrounded Jev checks); this verifier backs the paid, grounded call.
    #[must_use]
    pub fn with_verifier(mut self, verifier: OpenRouter) -> Self {
        self.verifier = Some(Arc::new(verifier));
        self
    }

    /// This client with no verifier, for a rule that declares no web search.
    pub(crate) fn without_verifier(&self) -> Self {
        Self {
            verifier: None,
            ..self.clone()
        }
    }

    /// The attached omnicaliber/fact-check verifier, when one was configured.
    #[must_use]
    pub fn verifier(&self) -> Option<&OpenRouter> {
        self.verifier.as_deref()
    }

    /// Track charges from attempts without a budget across client clones.
    #[must_use]
    pub fn with_charges(mut self, charges: crate::accounting::Charges) -> Self {
        self.charges = Some(charges);
        self
    }

    /// Attach a shared account before cloning the client.
    /// Planning accounts return `DecisionOutcome::Planned` without HTTP calls.
    /// # Errors
    /// Execution requires prices up front. Plans check prices when recording requests.
    pub fn with_account(mut self, account: crate::accounting::Account) -> Result<Self, String> {
        if !account.planning()
            && !account.is_cache_only()
            && matches!(self.backend, Backend::Decisions(_))
        {
            account.check_model(&self.settings.model)?;
        }
        self.account = Some(account);
        Ok(self)
    }

    /// Record lookups and transport attempts for this client.
    #[cfg(not(target_arch = "wasm32"))]
    #[must_use]
    pub fn with_cache_diagnostics(
        mut self,
        diagnostics: crate::cache_diagnostics::Diagnostics,
    ) -> Self {
        if let Some(cache) = &mut self.cache {
            cache.diagnostics = Some(diagnostics.clone());
        }
        self.diagnostics = Some(diagnostics);
        self
    }

    /// Attach an exact request cache. Planning bypasses reads and writes.
    /// Credentials do not partition entries. Use distinct namespaces when
    /// accounts route the same model to different deployments.
    #[must_use]
    #[cfg(not(target_arch = "wasm32"))]
    pub fn with_cache(mut self, cache: crate::decision_cache::DecisionCache) -> Self {
        let mut cache = cache;
        cache.diagnostics.clone_from(&self.diagnostics);
        self.cache = Some(cache);
        self
    }

    /// Attach a record/replay cassette for tests (ADR 0013). Replay serves
    /// recorded answers offline and errors on a miss; record fetches a miss once
    /// and appends it. Planning still bypasses it. Takes precedence over a cache.
    /// See [`crate::decision_cassette`] for a record-then-replay example.
    #[must_use]
    #[cfg(not(target_arch = "wasm32"))]
    pub fn with_cassette(mut self, cassette: crate::decision_cassette::Cassette) -> Self {
        self.cassette = Some(cassette);
        self
    }

    /// Scope cloned clients to a host artifact label. Do not include secrets or content.
    #[must_use]
    pub fn with_artifact(mut self, artifact: impl Into<String>) -> Self {
        self.artifact = Some(artifact.into());
        self
    }

    /// Record the checked file's bytes as the source of every request from this clone.
    #[cfg(not(target_arch = "wasm32"))]
    #[must_use]
    pub(crate) fn with_source(mut self, bytes: &[u8]) -> Self {
        let snapshot = crate::artifacts::evidence::Snapshot::new(bytes);
        self.sources = BTreeMap::from([(
            "primary".into(),
            crate::accounting::context::SourceSnapshot {
                role: "primary".into(),
                path: self.artifact.clone().unwrap_or_default(),
                digest: snapshot.digest().to_owned(),
                byte_length: bytes.len() as u64,
            },
        )]);
        self
    }

    /// Whether dispatch has an execution account attached.
    #[must_use]
    pub fn metered(&self) -> bool {
        self.account
            .as_ref()
            .is_some_and(|account| !account.planning())
    }

    /// Observe `cancel` so a superseding edit abandons an in-flight decision.
    ///
    /// The dropped request stops reading its response, but any charge already
    /// reserved for the dispatched attempt stays on the account: a cancellation
    /// is not free for budgeting. See [ADR 0011] and the accounting contract.
    ///
    /// [ADR 0011]: ../docs/decisions/0011-resident-core-cancellation.md
    #[must_use]
    pub fn with_cancellation(mut self, cancel: Cancellation) -> Self {
        self.cancel = Some(cancel);
        self
    }

    pub(crate) fn for_artifact(&self) -> Self {
        if self.artifact.is_some() {
            self.clone()
        } else {
            self.clone()
                .with_artifact(format!("anonymous-{}", crate::accounting::next_identity()))
        }
    }

    /// The wire dialect this client speaks.
    #[must_use]
    pub fn dialect(&self) -> Dialect {
        self.dialect
    }

    /// The configured decision-model identifier, recorded on derived features.
    #[must_use]
    pub fn model(&self) -> &str {
        &self.settings.model
    }

    /// Settings that can change a judgment. Credentials, retries, and
    /// concurrency are left out, so a baseline works for every contributor.
    /// `grounded` adds the web-grounded verifier.
    pub(crate) fn identity(&self, grounded: bool) -> serde_json::Value {
        #[cfg(not(target_arch = "wasm32"))]
        let endpoint = self.endpoint.as_str();
        #[cfg(target_arch = "wasm32")]
        let endpoint = "host-transport";
        let mut identity = serde_json::json!({
            "model": self.settings.model,
            "dialect": format!("{:?}", self.dialect),
            "endpoint": endpoint,
        });
        if grounded && let Some(verifier) = &self.verifier {
            identity["verifier"] = verifier.identity(false);
        }
        identity
    }

    /// Whether this client's answers ground in retrieved web evidence.
    #[must_use]
    pub fn web_grounded(&self) -> bool {
        self.dialect.web_grounded()
    }

    /// Observe candidate selection on this client and its subsequent clones,
    /// including checks without a budget or a network request.
    #[must_use]
    pub fn observe_selections(
        &mut self,
    ) -> std::sync::mpsc::Receiver<crate::accounting::Selection> {
        let (sender, receiver) = std::sync::mpsc::channel();
        self.selections = Some(sender);
        receiver
    }

    /// Send the selection to any attached observer and append it to the
    /// accounting ledger if present, even when no candidate needs a model request.
    ///
    /// # Errors
    /// Returns an error if the ledger or an attached observer cannot accept the selection.
    pub fn record_selection(&self, selection: crate::accounting::Selection) -> Result<(), String> {
        let disconnected = self
            .selections
            .as_ref()
            .is_some_and(|sender| sender.send(selection.clone()).is_err());
        if let Some(account) = &self.account {
            account.record_selection(selection)?;
        }
        if disconnected {
            return Err("selection observer disconnected".into());
        }
        Ok(())
    }

    /// Allocate diagnostic context without changing semantic cache identity.
    #[must_use]
    pub fn request_context(&self, rule_id: &str) -> RequestContext {
        let mut context = RequestContext::new(
            self.artifact
                .clone()
                .unwrap_or_else(|| format!("anonymous-{}", crate::accounting::next_identity())),
            rule_id,
        );
        context.sources = self.sources.clone();
        context
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn uses_account(&self, account: &crate::accounting::Account) -> bool {
        self.account
            .as_ref()
            .is_some_and(|own| own.shares_ledger(account))
    }

    /// Whether requests are planned without evaluating model judgments.
    #[must_use]
    pub fn planning(&self) -> bool {
        self.account
            .as_ref()
            .is_some_and(crate::accounting::Account::planning)
    }

    /// Ask named questions and validate every returned probability.
    /// Planning returns a distinct outcome, including for an empty question map.
    ///
    /// # Errors
    /// Reports deadlines, transport failures, HTTP errors, and malformed answers.
    /// Error messages omit credentials and provider response bodies.
    pub async fn decide(
        &self,
        state: serde_json::Value,
        questions: &BTreeMap<String, NoulQuestion>,
    ) -> Result<DecisionOutcome<BTreeMap<String, f64>>, String> {
        self.decide_with_context(&self.request_context("direct"), state, questions)
            .await
            .map_err(|error| error.message)
    }

    /// Decide with explicit attribution. Reuse this context only for this logical call.
    /// # Errors
    /// Returns caller context and any shared request origin with the failure.
    pub async fn decide_with_context(
        &self,
        context: &RequestContext,
        state: serde_json::Value,
        questions: &BTreeMap<String, NoulQuestion>,
    ) -> Result<DecisionOutcome<BTreeMap<String, f64>>, ExecutionError> {
        let questions = questions
            .iter()
            .map(|(id, question)| (id.clone(), Question::Noul(question.clone())))
            .collect();
        Ok(match self.evaluate(context, state, &questions).await? {
            DecisionOutcome::Planned => DecisionOutcome::Planned,
            DecisionOutcome::Evaluated(grounded) => DecisionOutcome::Evaluated(grounded.answers),
        })
    }

    /// Ask mixed (`noul` and `score`) questions and return the answers with any
    /// web-grounding evidence the dialect supplied. An ungrounded dialect returns
    /// empty citations; a grounded one returns request-level citations, which is
    /// why a grounded verdict binds one claim per request (ADR 0023).
    ///
    /// # Errors
    /// Returns caller context and any shared request origin with the failure.
    pub async fn decide_grounded(
        &self,
        context: &RequestContext,
        state: serde_json::Value,
        questions: &BTreeMap<String, Question>,
    ) -> Result<DecisionOutcome<Grounded>, ExecutionError> {
        self.evaluate(context, state, questions).await
    }

    /// Classify state over a single bounded [`ChoiceQuestion`], returning one
    /// calibrated score per option (ADR 0026). The caller takes the argmax with
    /// [`ChoiceAnswer::best`] and gates on its score, routing the uncertain
    /// middle to `unknown`. Shares the cache, cassette, accounting, and
    /// cancellation of every other decision; the candidate set and question
    /// version ride in the cache key.
    ///
    /// # Errors
    /// Returns caller context and any shared request origin with the failure.
    pub async fn classify(
        &self,
        context: &RequestContext,
        state: serde_json::Value,
        id: &str,
        question: ChoiceQuestion,
    ) -> Result<DecisionOutcome<ChoiceAnswer>, ExecutionError> {
        let questions = BTreeMap::from([(id.to_owned(), Question::Choice(question))]);
        Ok(match self.evaluate(context, state, &questions).await? {
            DecisionOutcome::Planned => DecisionOutcome::Planned,
            DecisionOutcome::Evaluated(mut grounded) => {
                DecisionOutcome::Evaluated(grounded.choices.remove(id).unwrap_or_default())
            }
        })
    }

    async fn evaluate(
        &self,
        context: &RequestContext,
        state: serde_json::Value,
        questions: &BTreeMap<String, Question>,
    ) -> Result<DecisionOutcome<Grounded>, ExecutionError> {
        self.backend
            .decisions()
            .map_err(|e| ExecutionError::from(e).for_caller(context))?;
        if questions.is_empty() {
            return Ok(if self.planning() {
                DecisionOutcome::Planned
            } else {
                DecisionOutcome::Evaluated(Grounded::default())
            });
        }
        let work = async {
            crate::runtime_time::timeout(
                Duration::from_secs(self.settings.timeout_seconds),
                self.cached_request(context, state, questions),
            )
            .await
            .map_err(|_| {
                ExecutionError::from("OpenRouter decision deadline exceeded").for_caller(context)
            })?
            .map_err(|error| error.for_caller(context))
        };
        // Dropping `work` on cancel abandons the in-flight request; the charge it
        // already reserved stays on the account (see `with_cancellation`).
        match &self.cancel {
            None => work.await,
            Some(cancel) => tokio::select! {
                biased;
                () = cancel.wait() => {
                    Err(ExecutionError::from("OpenRouter decision cancelled").for_caller(context))
                }
                result = work => result,
            },
        }
    }

    async fn cached_request(
        &self,
        context: &RequestContext,
        state: serde_json::Value,
        questions: &BTreeMap<String, Question>,
    ) -> Result<DecisionOutcome<Grounded>, ExecutionError> {
        if self.dialect == Dialect::SystemOne && contains_image(&state) {
            return Err(
                "System One provider supports text only; image decisions are unavailable".into(),
            );
        }
        let mut body = serde_json::json!({"model": self.settings.model, "state": state, "questions": questions});
        for (id, question) in questions {
            match question {
                Question::Choice(choice) => {
                    body["questions"][id] = serde_json::json!({
                        "type": "choice", "instructions": choice.instructions,
                        "criteria": choice.options.iter().map(|option| (option.clone(), serde_json::Value::Null)).collect::<serde_json::Map<_, _>>()
                    });
                    if self.dialect != Dialect::SystemOne {
                        body["questions"][id]["version"] = choice.version.into();
                    }
                }
                Question::Score(_) => {
                    body["questions"][id]["criteria"] =
                        serde_json::json!(["Minimum (0)", "Maximum (1)"]);
                }
                Question::Noul(_) => {}
            }
        }
        if let Some(tag) = self.dialect.body_tag() {
            body["dialect"] = serde_json::Value::from(tag);
        }
        if let Some(account) = &self.account
            && account.planning()
        {
            account.plan_decision(
                &self.settings.model,
                &body,
                context,
                self.verifier().map(Self::model),
            )?;
            return Ok(DecisionOutcome::Planned);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let cache_body = if self.dialect == Dialect::SystemOne {
            serde_json::json!({"dialect": "system-one-v1", "request": body, "questions": questions})
        } else {
            body.clone()
        };
        #[cfg(not(target_arch = "wasm32"))]
        let cache_endpoint = self
            .host_cache_identity
            .as_deref()
            .unwrap_or(&self.endpoint);
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(cassette) = &self.cassette {
            use crate::decision_cassette::CassetteMode;
            let key = cassette.key(cache_endpoint, &cache_body);
            let grounded = match cassette.lookup(&key) {
                Some(grounded) => grounded,
                None => match cassette.mode() {
                    CassetteMode::Replay => {
                        return Err(ExecutionError::from(
                            "decision cassette miss; record the cassette before replaying",
                        )
                        .for_caller(context));
                    }
                    CassetteMode::Record => {
                        let (grounded, _) = self.request(context, body.clone(), questions).await?;
                        cassette
                            .record_answers(&key, &grounded)
                            .map_err(|error| ExecutionError::from_request(error, context))?;
                        grounded
                    }
                },
            };
            if !grounded_matches(questions, &grounded) {
                return Err("invalid decision cassette answer set".into());
            }
            return Ok(DecisionOutcome::Evaluated(grounded));
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(d) = &self.diagnostics {
            d.decision(
                context,
                self.cache.as_ref().map(|c| c.namespace.as_str()),
                cache_endpoint,
                &cache_body,
            );
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(cache) = &self.cache {
            let key = cache.key(cache_endpoint, &cache_body);
            return self.lookup(cache, key, context, &body, questions).await;
        }
        self.uncached_request(context, body, questions).await
    }

    async fn uncached_request(
        &self,
        context: &RequestContext,
        body: serde_json::Value,
        questions: &BTreeMap<String, Question>,
    ) -> Result<DecisionOutcome<Grounded>, ExecutionError> {
        let (answer, _) = self.request(context, body, questions).await?;
        if let Some(account) = &self.account {
            account.record_decision(context, || answer.trial_scores());
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.observe_answer(context, &answer);
        Ok(DecisionOutcome::Evaluated(answer))
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn observe_answer(&self, context: &RequestContext, answer: &Grounded) {
        if !self.web_grounded()
            && let Some(d) = &self.diagnostics
        {
            d.answer(context, answer);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    async fn lookup(
        &self,
        cache: &crate::decision_cache::DecisionCache,
        key: String,
        context: &RequestContext,
        body: &serde_json::Value,
        questions: &BTreeMap<String, Question>,
    ) -> Result<DecisionOutcome<Grounded>, ExecutionError> {
        use crate::decision_cache::Sharing;
        let sharing = if self.dialect.web_grounded() {
            Sharing::None
        } else if questions.values().any(|q| q.options().is_some()) {
            Sharing::RemoteOnly
        } else {
            Sharing::SnapshotAndRemote
        };
        if let Some(account) = &self.account
            && account.is_cache_only()
        {
            let Some((answer, hit)) = cache.inspect_decision(key.clone(), sharing).await? else {
                account.outstanding(key, &self.settings.model, body, context)?;
                return Ok(DecisionOutcome::Planned);
            };
            let crate::decision_cache::Cached::Decisions(answer) = answer else {
                cache.reject_hit();
                return Err("invalid decision cache result type".into());
            };
            if !grounded_matches(questions, &answer) {
                cache.reject_hit();
                return Err("invalid decision cache answer set".into());
            }
            cache.record_hit(&hit)?;
            account.cache_hit(context, hit.origin, hit.cost)?;
            self.observe_answer(context, &answer);
            return Ok(DecisionOutcome::Evaluated(answer));
        }
        let observation = if let Some(trace) = &cache.trace {
            Some((trace, trace.begin(context, &key, sharing)?))
        } else {
            None
        };
        let result = cache
            .decide(key, context, sharing, self.account.as_ref(), || async {
                self.request(context, body.clone(), questions).await
            })
            .await
            .and_then(|entry| {
                if grounded_matches(questions, &entry.0) {
                    Ok(entry)
                } else {
                    cache.reject_hit();
                    Err("invalid decision cache answer set".into())
                }
            });
        if let Some((trace, id)) = observation {
            let outcome = match &result {
                Ok((_, Some(_))) => "hit",
                Ok(_) => "write",
                Err(_) => "failure",
            };
            let cost = match (&self.account, outcome) {
                (Some(account), "write") => account.reported_cost(context.request_id)?,
                _ => None,
            };
            if let Err(error) = trace.finish(id, outcome, cost) {
                return Err(trace_failure(result.err(), error));
            }
        }
        let (grounded, hit) = result?;
        if let Some(hit) = hit {
            cache.record_hit(&hit)?;
            if let Some(account) = &self.account {
                account.cache_hit(context, hit.origin, hit.cost)?;
            }
        }
        self.observe_answer(context, &grounded);
        Ok(DecisionOutcome::Evaluated(grounded))
    }

    async fn permit(&self) -> Result<tokio::sync::SemaphorePermit<'_>, String> {
        loop {
            let until = *self.shared.cooldown.lock().await;
            crate::runtime_time::sleep_until(until).await;
            let permit = self
                .shared
                .slots
                .acquire()
                .await
                .map_err(|_| "provider queue closed")?;
            if *self.shared.cooldown.lock().await <= Instant::now() {
                return Ok(permit);
            }
            drop(permit);
        }
    }

    fn http_error(&self, status: reqwest::StatusCode) -> String {
        let mut message = format!("{} HTTP {status}", self.dialect.provider());
        if self.dialect != Dialect::ParallelGrounded {
            let model = if self.shared.show_model {
                self.settings.model.as_str()
            } else {
                "[redacted]"
            };
            message.push_str(" (decisions.model=");
            message.push_str(model);
            message.push(')');
        }
        let help = match status.as_u16() {
            400 if self.dialect == Dialect::ParallelGrounded => {
                "Check the request against the Parallel Decisions API."
            }
            400 if self.dialect == Dialect::SystemOne => {
                "Check the model against the models installed on the server and verify the request parameters."
            }
            400 => {
                "Check the model identifier against the provider's catalog and verify the request parameters."
            }
            401 | 403 if self.dialect == Dialect::SystemOne => {
                "Check access to the configured System One endpoint."
            }
            401 | 403 => "Check the API key and its permissions for this request.",
            429 => "Rate limit reached. Wait before retrying or reduce request concurrency.",
            500..=599 => "Check the provider's service status and try again later.",
            _ => "Check the provider's API documentation for this status.",
        };
        format!("{message}. {help}")
    }

    async fn request(
        &self,
        context: &RequestContext,
        body: serde_json::Value,
        questions: &BTreeMap<String, Question>,
    ) -> Result<(Grounded, Option<f64>), ExecutionError> {
        self.send_request(context, body, questions)
            .await
            .map_err(|error| ExecutionError {
                origin: Some(Box::new(context.clone())),
                ..error
            })
    }

    fn decode_response(
        &self,
        context: &RequestContext,
        questions: &BTreeMap<String, Question>,
        decoded: Option<serde_json::Value>,
    ) -> Result<Grounded, ExecutionError> {
        let mut result: Response =
            serde_json::from_value(decoded.ok_or("invalid OpenRouter decision response")?)
                .map_err(|_| "invalid OpenRouter decision response")?;
        let mut answers = BTreeMap::new();
        let mut choices = BTreeMap::new();
        let mut failures = Vec::new();
        for (id, question) in questions {
            let validated = result
                .answers
                .remove(id)
                .ok_or_else(|| format!("missing decision answer: {id}"))
                .and_then(|value| {
                    serde_json::from_value(value)
                        .map_err(|_| format!("invalid decision answer: {id}"))
                })
                .and_then(|answer| validate_answer(id, question, &answer));
            match validated {
                Ok(Answered::Probability(value)) => {
                    answers.insert(id.clone(), value);
                }
                Ok(Answered::Choice(choice)) => {
                    choices.insert(id.clone(), choice);
                }
                Err(message) => {
                    failures.push(message);
                }
            }
        }
        if !failures.is_empty() {
            let mut error = ExecutionError::from(failures.join(", "));
            if !context.prose_targets.is_empty() && !answers.is_empty() {
                if let Some(account) = &self.account {
                    account.record_decision(context, || {
                        answers.iter().map(|(k, v)| (k.clone(), *v)).collect()
                    });
                }
                error.partial_scores = Some(Box::new(answers));
            }
            return Err(error);
        }
        Ok(Grounded {
            answers,
            choices,
            citations: if self.dialect.web_grounded() {
                result.citations
            } else {
                Vec::new()
            },
        })
    }

    async fn send_request(
        &self,
        context: &RequestContext,
        body: serde_json::Value,
        questions: &BTreeMap<String, Question>,
    ) -> Result<(Grounded, Option<f64>), ExecutionError> {
        let transport = self.backend.decisions()?;
        for attempt in 0..=self.settings.max_retries {
            let permit = self.permit().await?;
            let reservation = self
                .account
                .as_ref()
                .map(|account| account.reserve(&self.settings.model, &body, attempt, context))
                .transpose()?;
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(d) = &self.diagnostics {
                d.record(
                    serde_json::json!({"kind":"attempt","id":context.request_id,"attempt":attempt}),
                );
            }
            let charges = self.charges.as_ref().filter(|_| self.account.is_none());
            if let Some(charges) = charges {
                charges.dispatch()?;
            }
            let response = transport
                .post(self.dialect.wire(&body))
                .await
                .map_err(|_| format!("{} transport failure", self.dialect.provider()))?;
            let status = reqwest::StatusCode::from_u16(response.status)
                .map_err(|_| "invalid HTTP status")?;
            let retry_delay = response.retry_after.as_deref().and_then(retry_after);
            let retryable = status.as_u16() == 429 || status.is_server_error();
            if retryable {
                let delay =
                    retry_delay.unwrap_or_else(|| Duration::from_millis(250 * 2_u64.pow(attempt)));
                // Publish the pause as soon as headers arrive, before reading the body.
                let mut cooldown = self.shared.cooldown.lock().await;
                *cooldown = (*cooldown).max(Instant::now() + delay.min(Duration::from_secs(3600)));
            }
            let response_body =
                if status.is_success() || self.account.is_some() || charges.is_some() {
                    response.body.await
                } else {
                    None
                };
            let decoded = response_body
                .as_ref()
                .and_then(|body| serde_json::from_slice(body).ok());
            let cost = if response_body.is_some()
                && let (Some(account), Some(id)) = (&self.account, reservation)
            {
                Some(account.settle(id, decoded.as_ref())?)
            } else {
                decoded.as_ref().and_then(crate::accounting::response_cost)
            };
            if let (Some(charges), Some(amount)) = (charges, cost) {
                charges.record(amount)?;
            }
            if retryable {
                drop(permit);
                if attempt < self.settings.max_retries {
                    continue;
                }
            } else if status.is_success() {
                let answer = self.decode_response(context, questions, decoded)?;
                #[cfg(not(target_arch = "wasm32"))]
                if attempt == 0
                    && self.cassette.is_none()
                    && let (Some(cache), Some(cost)) = (&self.cache, cost)
                {
                    cache.price_miss(cost)?;
                }
                #[cfg(not(target_arch = "wasm32"))]
                if let Some(d) = &self.diagnostics {
                    d.record(serde_json::json!({"kind":"price","id":context.request_id,
                        "usd":cost.filter(|_| attempt == 0)}));
                }
                return Ok((answer, cost));
            }
            return Err(self.http_error(status).into());
        }
        unreachable!("retry loop always returns")
    }
}

fn retry_after(value: &str) -> Option<Duration> {
    value
        .parse::<u64>()
        .map(Duration::from_secs)
        .ok()
        .or_else(|| {
            httpdate::parse_http_date(value).ok().map(|date| {
                date.duration_since(crate::runtime_time::system_time_now())
                    .unwrap_or_default()
            })
        })
}
#[derive(Deserialize)]
struct Response {
    answers: BTreeMap<String, serde_json::Value>,
    /// Request-level web sources, present only on a grounded dialect.
    #[serde(default)]
    citations: Vec<Citation>,
}
#[derive(Deserialize)]
struct Answer {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    noul: Option<f64>,
    #[serde(default)]
    score: Option<f64>,
    /// Calibrated per-option probabilities for a `choice` answer.
    #[serde(default)]
    probabilities: Option<BTreeMap<String, f64>>,
}

/// One validated answer: a `noul`/`score` probability or a `choice`'s per-option
/// scores.
enum Answered {
    Probability(f64),
    Choice(ChoiceAnswer),
}

/// Validate a provider answer against the question it answers: the wire type
/// must match, a probability must be finite in `0.0..=1.0`, and a choice must
/// carry exactly the option set with every score in range.
fn validate_answer(id: &str, question: &Question, answer: &Answer) -> Result<Answered, String> {
    if answer.kind != question.kind() {
        return Err(format!("invalid {} answer: {id}", question.kind()));
    }
    if let Some(options) = question.options() {
        let scores = answer
            .probabilities
            .as_ref()
            .ok_or_else(|| format!("invalid choice answer: {id}"))?;
        if scores.len() != options.len()
            || !options.iter().all(|option| {
                scores
                    .get(option)
                    .is_some_and(|value| value.is_finite() && (0.0..=1.0).contains(value))
            })
        {
            return Err(format!("invalid choice answer: {id}"));
        }
        return Ok(Answered::Choice(ChoiceAnswer {
            scores: scores.clone(),
        }));
    }
    let value = match question.kind() {
        "score" => answer.score,
        _ => answer.noul,
    };
    if !value.is_some_and(|value| value.is_finite() && (0.0..=1.0).contains(&value)) {
        return Err(format!("invalid {} answer: {id}", question.kind()));
    }
    Ok(Answered::Probability(value.unwrap_or_default()))
}

/// Whether a cached or replayed [`Grounded`] answers exactly the questions
/// asked: one probability per `noul`/`score` question, one full option-set of
/// calibrated scores per `choice` question, and nothing extra.
#[cfg(not(target_arch = "wasm32"))]
fn grounded_matches(questions: &BTreeMap<String, Question>, grounded: &Grounded) -> bool {
    let choices = questions
        .values()
        .filter(|question| question.options().is_some())
        .count();
    if grounded.choices.len() != choices || grounded.answers.len() != questions.len() - choices {
        return false;
    }
    questions
        .iter()
        .all(|(id, question)| match question.options() {
            Some(options) => grounded.choices.get(id).is_some_and(|answer| {
                answer.scores.len() == options.len()
                    && options.iter().all(|option| {
                        answer
                            .scores
                            .get(option)
                            .is_some_and(|value| value.is_finite() && (0.0..=1.0).contains(value))
                    })
            }),
            None => grounded
                .answers
                .get(id)
                .is_some_and(|value| value.is_finite() && (0.0..=1.0).contains(value)),
        })
}

fn contains_image(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Object(object) => {
            object.get("type").and_then(serde_json::Value::as_str) == Some("image_url")
                || object.values().any(contains_image)
        }
        serde_json::Value::Array(values) => values.iter().any(contains_image),
        _ => false,
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn trace_failure(original: Option<ExecutionError>, error: String) -> ExecutionError {
    let Some(mut failure) = original else {
        return error.into();
    };
    failure.message = format!("{} ({error})", failure.message);
    failure
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[allow(clippy::expect_used, reason = "test fixtures")]
mod provider_tests {
    use super::*;

    #[test]
    fn trace_failure_preserves_provider_error_and_origin() {
        let context = RequestContext::new("file", "rule");
        let original = ExecutionError::from_request("provider unavailable".into(), &context);
        let error = trace_failure(Some(original), "cannot write decision trace".into());
        assert_eq!(error.origin.as_deref(), Some(&context));
        assert!(error.message.contains("provider unavailable"));
        assert!(error.message.contains("cannot write decision trace"));
    }

    #[test]
    fn endpoint_and_model_identify_a_provider_but_its_key_does_not() {
        let provider = |key, endpoint, model: &str| {
            let settings = OpenRouterConfig {
                model: model.into(),
                ..OpenRouterConfig::default()
            };
            OpenRouter::with_endpoint(key, settings, endpoint)
                .expect("provider")
                .identity(false)
        };
        let first = provider("first", "https://one.example/api", "a");
        assert_ne!(first, provider("first", "https://two.example/api", "a"));
        assert_ne!(first, provider("first", "https://one.example/api", "b"));
        assert_eq!(first, provider("second", "https://one.example/api", "a"));
    }
}
