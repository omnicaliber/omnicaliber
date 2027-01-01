//! Repository-local workers for mapped prose and declared structural facts.
//! Command workers are trusted executables. A host can also supply a sandboxed transport.
use crate::formats::Format;
mod adapters;
#[cfg(not(target_arch = "wasm32"))]
mod admission;
mod browser;
#[cfg(not(target_arch = "wasm32"))]
mod cache;
#[cfg(not(target_arch = "wasm32"))]
pub use cache::CacheLimits;
#[cfg(not(target_arch = "wasm32"))]
mod calls;
#[cfg(not(target_arch = "wasm32"))]
mod component;
#[cfg(not(target_arch = "wasm32"))]
pub use component::Component;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use component::ComponentOcr;
#[cfg(target_arch = "wasm32")]
#[path = "browser_calls.rs"]
mod calls;
mod code_dependencies;
pub(crate) mod comments;
pub(crate) mod declarations;
mod dependencies;
pub use dependencies::WorkerDependencies;
#[cfg(not(target_arch = "wasm32"))]
mod describe;
mod digests;
pub(crate) mod facts;
#[cfg(not(target_arch = "wasm32"))]
mod fetch;
#[cfg(not(target_arch = "wasm32"))]
mod file_sets;
#[cfg(not(target_arch = "wasm32"))]
mod formats;
mod manifests;
mod mapped;
#[cfg(not(target_arch = "wasm32"))]
mod set_calls;
mod sources;
pub(crate) use adapters::{WorkerResult, front_matter};
#[cfg(not(target_arch = "wasm32"))]
pub use admission::Admission;
#[cfg(not(target_arch = "wasm32"))]
#[cfg(not(target_arch = "wasm32"))]
pub use file_sets::{FileSetRule, Requested, own_path};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use formats::AdaptedView;
pub(crate) use manifests::{Plugins, Worker};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use set_calls::{CollectInput, Comparison};
pub use sources::read_stable;
pub(crate) use sources::{CapturedSource, SourceCache};
pub(crate) mod planning;
#[cfg(not(target_arch = "wasm32"))]
mod pool;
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
pub(crate) mod semantic_views;
use crate::config::{Config, ScopedConfig, plugins::Selection};
use crate::extractors::ConfiguredPrograms;
use crate::rule_services::{RuleService, RuleServices};
use serde_json::Value;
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
    commands: Option<dependencies::CommandFiles>,
    digests: digests::Digests,
    pub(crate) models: Option<crate::execution::model_calls::ModelService>,
    config: ScopedConfig,
    plugins: Arc<Plugins>,
    pub(crate) extractors: crate::extractors::Extractors,
    programs: ConfiguredPrograms,
    root: PathBuf,
    pub(crate) jobs: usize,
    /// The format that the caller named for every checked file.
    pub(crate) named_format: Option<String>,
    #[cfg(not(target_arch = "wasm32"))]
    inputs: admission::Inputs,
    #[cfg(not(target_arch = "wasm32"))]
    pool: Arc<pool::Pool>,
    #[cfg(not(target_arch = "wasm32"))]
    cache: Option<cache::Store>,
    #[cfg(not(target_arch = "wasm32"))]
    component: Option<Arc<dyn Component>>,
}

pub(crate) fn validate_finding_code(code: &str) -> Result<(), String> {
    if code.starts_with(|c: char| c.is_ascii_alphabetic())
        && code
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    {
        Ok(())
    } else {
        Err("invalid finding code, expected [A-Za-z][A-Za-z0-9_-]*".into())
    }
}

impl Host {
    /// Record route selection and view reuse for this check.
    #[cfg(not(target_arch = "wasm32"))]
    #[must_use]
    pub fn with_cache_diagnostics(
        mut self,
        diagnostics: crate::cache_diagnostics::Diagnostics,
    ) -> Self {
        if let Some(cache) = &mut self.extractors.views {
            cache.diagnostics = Some(diagnostics.clone());
        }
        self.extractors.diagnostics = Some(diagnostics);
        self
    }

    /// Enable persistence of complete derived views for this host.
    #[cfg(not(target_arch = "wasm32"))]
    #[must_use]
    pub fn with_view_cache(mut self, cache: crate::view_cache::ViewCache) -> Self {
        let mut cache = cache;
        cache.diagnostics.clone_from(&self.extractors.diagnostics);
        self.extractors.views = Some(cache);
        self
    }

    /// Return this host's optional extraction cache.
    #[cfg(not(target_arch = "wasm32"))]
    #[must_use]
    pub fn view_cache(&self) -> Option<&crate::view_cache::ViewCache> {
        self.extractors.views.as_ref()
    }

    /// Every rule ID that the host or a pinned plugin defines.
    pub(crate) fn known_rules(&self) -> crate::rule_id::KnownRules {
        self.registry.known_rules(Some(&self.plugins))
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
            commands: None,
            digests: digests::Digests::default(),
            models: None,
            plugins: Arc::clone(config.plugins()),
            extractors: config.extractors(programs)?,
            programs,
            root: config.root().to_path_buf(),
            config,
            jobs: DEFAULT_JOBS,
            named_format: None,
            #[cfg(not(target_arch = "wasm32"))]
            inputs: admission::Inputs::default(),
            #[cfg(not(target_arch = "wasm32"))]
            pool: Arc::default(),
            #[cfg(not(target_arch = "wasm32"))]
            cache: None,
            #[cfg(not(target_arch = "wasm32"))]
            component: None,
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

    /// The configuration that selects this host's rules.
    #[must_use]
    pub const fn configuration(&self) -> &ScopedConfig {
        &self.config
    }

    /// The configured extractors, without those whose program this host blocks.
    #[must_use]
    pub const fn extractors(&self) -> &crate::extractors::Extractors {
        &self.extractors
    }

    /// The host services that a worker rule's manifest declares.
    ///
    /// # Errors
    /// Rejects a rule that no pinned plugin defines.
    pub fn services(&self, rule: &crate::config::WorkerRule) -> Result<RuleServices, String> {
        RuleServices::of_worker(&self.rule_definition(rule.id().as_str())?.services)
    }

    /// Whether a worker rule asks this host to call models.
    ///
    /// # Errors
    /// Rejects a rule that no pinned plugin defines.
    pub fn calls_models(&self, rule: &crate::config::WorkerRule) -> Result<bool, String> {
        Ok(self.services(rule)?.contains(RuleService::DecisionModel))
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
            _ if path == no_path() => "md".into(),
            _ => {
                let extension = path
                    .extension()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if self.settings().formats.contains_key(&extension) {
                    return extension;
                }
                match Format::from_path(path) {
                    Some(Format::Code(omnicaliber_syntax::Language::TypeScriptDefinition)) => {
                        format!("d.{extension}")
                    }
                    Some(format) if Format::from_extension(&extension) != Some(format) => format
                        .extensions()
                        .first()
                        .map_or(extension, |ext| (*ext).to_owned()),
                    _ => extension,
                }
            }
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
                    request: requests::UNNUMBERED,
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

/// Stands in for the path of standard input inside this crate. Hosts pass no path,
/// and a file's path is absolute, so a file named `-` never equals it.
pub(crate) fn no_path() -> &'static Path {
    Path::new("-")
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
