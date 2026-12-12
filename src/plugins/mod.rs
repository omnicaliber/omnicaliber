//! Repository-local workers for mapped prose and declared structural facts.
//! Workers are trusted executables, not a security sandbox.
use crate::formats::Format;
mod adapters;
#[cfg(not(target_arch = "wasm32"))]
mod admission;
mod browser;
mod code_dependencies;
pub(crate) mod comments;
pub(crate) mod declarations;
mod dependencies;
#[cfg(not(target_arch = "wasm32"))]
mod describe;
mod digests;
pub(crate) mod facts;
#[cfg(not(target_arch = "wasm32"))]
mod formats;
mod manifests;
mod mapped;
mod sources;
#[cfg(not(target_arch = "wasm32"))]
pub use admission::Admission;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use formats::AdaptedView;
pub(crate) use manifests::{Plugins, Worker};
pub use sources::read_stable;
pub(crate) use sources::{CapturedSource, SourceCache};
pub(crate) mod planning;
pub(crate) use facts::{FactCache, FactDiagnostic};
// Generated from schemas/worker-protocol by cargo-typify; see ADR 0009. The host
// uses only the response payloads, so the unused request/response envelope types
// are expected dead code.
#[allow(
    dead_code,
    missing_docs,
    clippy::implicit_hasher,
    reason = "generated protocol bindings"
)]
pub mod protocol;
mod requests;
use crate::config::{Config, ScopedConfig, plugins::Selection};
use crate::extractors::ConfiguredPrograms;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

pub use crate::cancellation::Cancellation;

/// Concurrent files when the caller doesn't choose a limit.
const DEFAULT_JOBS: usize = 4;

/// Runs the rules that one configuration enables, including plugin workers.
/// Loading never executes plugin code.
pub struct Host {
    pub(crate) registry: crate::rule_definition::Registry,
    digests: digests::Digests,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) urls: Option<Arc<crate::url_fetch::UrlRetrieval>>,
    pub(crate) models: Option<crate::execution::model_calls::ModelService>,
    config: ScopedConfig,
    plugins: Arc<Plugins>,
    pub(crate) extractors: crate::extractors::Extractors,
    programs: ConfiguredPrograms,
    root: PathBuf,
    pub(crate) jobs: usize,
    /// The format that the caller named for every checked file.
    named_format: Option<String>,
    #[cfg(not(target_arch = "wasm32"))]
    inputs: admission::Inputs,
}
impl Host {
    /// Supply URL retrieval for built-in Markdown and comment checks.
    #[must_use]
    #[cfg(not(target_arch = "wasm32"))]
    pub fn with_url_retrieval(mut self, urls: Arc<crate::url_fetch::UrlRetrieval>) -> Self {
        self.urls = Some(urls);
        self
    }

    /// Read a configuration and the manifests it pins, and validate all options.
    ///
    /// # Errors
    /// Rejects an invalid configuration, and incompatible protocols, versions,
    /// identities, and schemas in a manifest.
    pub fn load(registry: &crate::rule_definition::Registry, path: &Path) -> Result<Self, String> {
        let path = std::path::absolute(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let root = path
            .parent()
            .ok_or("configuration must have a parent directory")?;
        let config = Config::read(&path)?
            .compile(registry, root)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        Self::new(config, ConfiguredPrograms::Allowed)
    }

    /// Host the plugins that a compiled configuration pins. `programs` says
    /// whether this host runs programs the configuration names. A host that
    /// blocks them starts no plugin, and each check that needs one fails.
    ///
    /// # Errors
    /// Rejects an invalid `extractors` entry.
    pub fn new(config: ScopedConfig, programs: ConfiguredPrograms) -> Result<Self, String> {
        Ok(Self {
            registry: config.registry().clone(),
            digests: digests::Digests::default(),
            models: None,
            #[cfg(not(target_arch = "wasm32"))]
            urls: None,
            plugins: Arc::clone(config.plugins()),
            extractors: config.extractors(programs)?,
            programs,
            root: config.root().to_path_buf(),
            config,
            jobs: DEFAULT_JOBS,
            named_format: None,
            #[cfg(not(target_arch = "wasm32"))]
            inputs: admission::Inputs::default(),
        })
    }

    /// Read every checked file as `named`, a format name or a `formats`
    /// extension. Named `sources` keep the format of their own extension.
    #[must_use]
    pub fn with_format(mut self, named: Option<&str>) -> Self {
        self.named_format = named.map(|named| {
            let named = named.to_ascii_lowercase();
            if self.settings().formats.contains_key(&named) {
                return named;
            }
            Format::from_name(&named)
                .and_then(|format| format.extensions().first())
                .map_or(named, |extension| (*extension).to_owned())
        });
        self
    }

    /// Limit how many files run at once.
    #[must_use]
    pub const fn with_jobs(mut self, jobs: usize) -> Self {
        self.jobs = jobs;
        self
    }

    /// Whether this host runs programs that the configuration names.
    #[cfg(not(target_arch = "wasm32"))]
    #[must_use]
    pub const fn programs(&self) -> ConfiguredPrograms {
        self.programs
    }

    /// The configuration for a path that its host selected rules for, or the
    /// base configuration without one.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn file_settings(&self, path: Option<&Path>) -> Result<Config, String> {
        let absolute = path
            .map(std::path::absolute)
            .transpose()
            .map_err(|error| error.to_string())?;
        self.config.effective(absolute.as_deref())
    }

    /// `path` relative to the configuration's directory, when it's below it.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn relative(&self, path: &Path) -> Option<PathBuf> {
        let absolute = std::path::absolute(path).ok()?;
        absolute.strip_prefix(&self.root).ok().map(PathBuf::from)
    }

    /// The configuration that selects this host's rules.
    #[must_use]
    pub const fn configuration(&self) -> &ScopedConfig {
        &self.config
    }

    /// Whether a worker rule asks this host to call models.
    ///
    /// # Errors
    /// Rejects a rule that no pinned plugin defines.
    pub fn calls_models(&self, rule: &crate::config::WorkerRule) -> Result<bool, String> {
        Ok(!self
            .rule_definition(rule.id().as_str())?
            .services
            .is_empty())
    }

    /// Why a rule's program can't run here.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn blocked_rule(&self, id: &str, hint: &str) -> Result<String, String> {
        Ok(blocked(&self.plugins.rule_worker(id)?.manifest.id, hint))
    }

    /// The decision-provider settings for rules that call models.
    #[must_use]
    pub const fn decisions(&self) -> &crate::decisions::ProviderConfig {
        &self.settings().decisions
    }

    /// Settings that path overrides can't change.
    pub(crate) const fn settings(&self) -> &Config {
        self.config.base()
    }

    pub(crate) fn rule_producer(
        &self,
        id: &str,
    ) -> Result<crate::execution::run_results::Producer, String> {
        let worker = self.plugins.rule_worker(id)?;
        Ok(crate::execution::run_results::Producer::Worker {
            name: worker.manifest.id.clone(),
            version: worker.manifest.version.clone(),
        })
    }

    /// The extension whose reader applies to `path`.
    pub(crate) fn extension(&self, path: &Path) -> String {
        let source = || {
            self.settings()
                .sources
                .values()
                .any(|source| self.root.join(source) == path)
        };
        match &self.named_format {
            Some(named) if !source() => named.clone(),
            // Like the built-in rules, read stdin as Markdown.
            _ if path.as_os_str() == "-" => "md".into(),
            _ => path
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase(),
        }
    }
    pub(crate) fn format(&self, path: &Path) -> Result<String, String> {
        let extension = self.extension(path);
        if Format::from_extension(&extension).is_some_and(Format::worker_supported)
            || self.settings().formats.contains_key(&extension)
            || crate::artifacts::declarations::ConfigFormat::from_extension(&extension).is_some()
        {
            Ok(extension)
        } else {
            Err(format!(
                "{}: no adapter for extension {extension:?}; configure formats before running rules",
                path.display()
            ))
        }
    }
    async fn call(
        &self,
        worker: &Worker,
        request: impl requests::HostRequest,
        cancellation: &Cancellation,
        artifact: Option<&str>,
    ) -> Result<Value, String> {
        // Every plugin process starts below, so this covers each kind of call.
        if let ConfiguredPrograms::Blocked { hint } = self.programs {
            return Err(blocked(&worker.manifest.id, hint));
        }
        if cancellation.cancelled() {
            return Err("cancelled".into());
        }
        // Stamp the negotiated protocol the host accepted for this worker, so the
        // version on the wire is the one load-time negotiation validated, not a
        // literal repeated at each call site.
        let request = requests::serialize(request, worker.manifest.protocol)?;
        let bounded = matches!(
            request["operation"].as_str(),
            Some(
                "plan-inputs@1"
                    | "check-inputs@1"
                    | "extract-comments@1"
                    | "extract-declarations@1"
            )
        ) || request.get("plan").is_some();
        let input = crate::adapter_process::serialize_request(&request)?;
        if bounded && input.len() > 8 * 1024 * 1024 {
            return Err("planned request exceeds 8 MiB".into());
        }
        let (executable, arguments) = worker.command()?;
        let semantic = request["operation"] == "check-inputs@1"
            && worker
                .manifest
                .rules
                .get(request["export"].as_str().unwrap_or_default())
                .is_some_and(|rule| !rule.services.is_empty());
        let output = if semantic {
            self.model_conversation(
                &executable,
                &arguments,
                worker,
                &request,
                cancellation,
                artifact.ok_or("semantic check missing target attribution")?,
            )
            .await?
        } else {
            tokio::select! {
                result = crate::adapter_process::run_async(&executable, &arguments, Some(&input), &worker.manifest.id, worker.timeout, bounded.then_some(8 * 1024 * 1024)) => result?,
                () = cancellation.wait() => return Err("cancelled".into()),
            }
        };
        let crate::adapter_process::UniqueValue(response) = serde_json::from_str(&output)
            .map_err(|e| format!("{}: invalid JSON response: {e}", worker.manifest.id))?;
        if response.get("protocol") != Some(&json!(worker.manifest.protocol))
            || response.get("id") != Some(&json!(worker.manifest.id))
            || response.get("version") != Some(&json!(worker.manifest.version))
        {
            return Err(format!(
                "{}: response protocol/identity/version mismatch; expected protocol {}, version {}",
                worker.manifest.id, worker.manifest.protocol, worker.manifest.version
            ));
        }
        if let Some(error) = response.get("error") {
            return Err(format!("{}: {error}", worker.manifest.id));
        }
        response
            .get("result")
            .cloned()
            .ok_or_else(|| format!("{}: missing result", worker.manifest.id))
    }
    /// Render a serialized display projection with the configured reporter worker.
    ///
    /// # Errors
    /// Reports worker and protocol failures; the host must return exit status 2.
    pub async fn render(&self, report: &serde_json::Value) -> Result<Option<String>, String> {
        let Some(Selection { id, options }) = &self.settings().reporter else {
            return Ok(None);
        };
        let worker = self.plugins.reporter_worker(id)?;
        let result = self
            .call(
                worker,
                protocol::ReportRequest {
                    operation: protocol::ReportRequestOperation::Report,
                    protocol: worker.manifest.protocol.into(),
                    export: local_name(id)?.into(),
                    options: requests::object(options)?,
                    report: requests::object(report)?,
                },
                &Cancellation::default(),
                None,
            )
            .await?;
        let text = result
            .get("text")
            .and_then(Value::as_str)
            .ok_or("reporter result must contain text")?;
        Ok(Some(text.into()))
    }
}
fn local_name(id: &str) -> Result<&str, String> {
    id.split_once('/')
        .map(|(_, name)| name)
        .ok_or_else(|| format!("invalid qualified identity {id}"))
}

fn blocked(plugin: &str, hint: &str) -> String {
    format!("plugin {plugin} names a program, which isn't run here; {hint}")
}

pub(crate) fn resolved_path(path: &Path) -> Result<PathBuf, String> {
    let absolute = std::path::absolute(path).map_err(|e| e.to_string())?;
    let mut ancestor = absolute.as_path();
    let mut tail = Vec::new();
    loop {
        if let Ok(base) = std::fs::canonicalize(ancestor) {
            return Ok(tail.iter().rev().fold(base, |base, part| base.join(part)));
        }
        tail.push(
            ancestor
                .file_name()
                .ok_or("cannot resolve input path")?
                .to_os_string(),
        );
        ancestor = ancestor.parent().ok_or("cannot resolve input parent")?;
    }
}
