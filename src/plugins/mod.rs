//! Repository-local workers for mapped prose and declared structural facts.
//! Workers are trusted executables, not a security sandbox.
use crate::formats::Format;
mod adapters;
mod browser;
mod code_dependencies;
pub(crate) mod comments;
mod dependencies;
mod digests;
pub(crate) mod facts;
mod mapped;
mod sources;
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
use crate::config::plugins::{self as config, Manifest, Policy, Selection};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    ops::RangeInclusive,
    path::{Path, PathBuf},
    time::Duration,
};

pub use crate::cancellation::Cancellation;

/// Worker protocol versions this host speaks. The host negotiates against this
/// range when loading a policy and its manifests, and rejects any declaring a
/// protocol outside it (ADR 0015). A single version today; authoring a successor
/// protocol widens the range and opens a deprecation window rather than changing
/// this mechanism.
pub(crate) const SUPPORTED_PROTOCOLS: RangeInclusive<u32> = 1..=1;
#[derive(Clone)]
pub(crate) struct Worker {
    pub(crate) manifest: Manifest,
    directory: PathBuf,
}
/// Validated manifests and explicit policy. Loading never executes plugin code.
pub struct Host {
    pub(crate) registry: crate::rule_definition::Registry,
    digests: digests::Digests,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) urls: Option<std::sync::Arc<crate::url_fetch::UrlRetrieval>>,
    pub(crate) models: Option<crate::execution::model_calls::ModelService>,
    policy: Policy,
    root: PathBuf,
    workers: BTreeMap<String, Worker>,
    rules: BTreeMap<String, String>,
    adapters: BTreeMap<String, String>,
    reporters: BTreeMap<String, String>,
}
impl Host {
    /// Supply URL retrieval for built-in Markdown and comment checks.
    #[must_use]
    #[cfg(not(target_arch = "wasm32"))]
    pub fn with_url_retrieval(
        mut self,
        urls: std::sync::Arc<crate::url_fetch::UrlRetrieval>,
    ) -> Self {
        self.urls = Some(urls);
        self
    }

    /// Resolve manifest paths relative to the policy and validate all options.
    /// Installed packages use explicit paths to the same manifest format.
    ///
    /// # Errors
    /// Rejects incompatible protocols, versions, identities, schemas, and options.
    pub fn load(registry: &crate::rule_definition::Registry, path: &Path) -> Result<Self, String> {
        let path = std::fs::canonicalize(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let root = PathBuf::from(path.parent().ok_or("policy has no parent directory")?);
        let policy: Policy = config::read(&path)?;
        crate::relationships::inventory::declarations(&policy.relationship_declarations)?;
        for (format, extractor) in &policy.prose_extractors {
            if !matches!(format.as_str(), "docx" | "pdf" | "audio")
                || extractor.command.as_os_str().is_empty()
                || (format != "audio" && extractor.language.is_some())
            {
                return Err("prose extractors require docx/pdf/audio, an executable path, and audio-only language".into());
            }
        }
        if !SUPPORTED_PROTOCOLS.contains(&policy.protocol) {
            return Err(format!(
                "policy declares protocol {}; host supports protocol {}..={}",
                policy.protocol,
                SUPPORTED_PROTOCOLS.start(),
                SUPPORTED_PROTOCOLS.end()
            ));
        }
        if !(1..=86_400_000).contains(&policy.timeout_ms) {
            return Err("policy requires timeout_ms between 1 and 86400000".into());
        }
        if policy.sources.len() > 512 {
            return Err("at most 512 auxiliary sources are allowed".into());
        }
        for name in policy.sources.keys() {
            config::identity(name)?;
            if name == "primary" || name.len() > 64 {
                return Err("source names must be at most 64 bytes; primary is reserved".into());
            }
        }
        if !(1..=16).contains(&policy.jobs) {
            return Err("policy jobs must be between 1 and 16".into());
        }
        if policy.source_memory_mib == 0
            || usize::try_from(u64::from(policy.source_memory_mib) * 1_048_576).is_err()
        {
            return Err(
                "source_memory_mib must be positive and fit this platform's address space".into(),
            );
        }
        let mut host = Self {
            registry: registry.clone(),
            digests: digests::Digests::default(),
            models: None,
            #[cfg(not(target_arch = "wasm32"))]
            urls: None,
            policy,
            root,
            workers: BTreeMap::new(),
            rules: BTreeMap::new(),
            adapters: BTreeMap::new(),
            reporters: BTreeMap::new(),
        };
        for pin in host.policy.plugins.clone() {
            host.load_worker(&pin)?;
        }
        host.validate_rules(&host.policy.rules)?;
        host.validate_projections(&host.policy.projections)?;
        for patch in &host.policy.overrides {
            globset::Glob::new(&patch.files).map_err(|e| format!("invalid override glob: {e}"))?;
            host.validate_rules(&patch.rules)?;
            host.validate_projections(&patch.projections)?;
        }
        for (extension, selection) in &host.policy.formats {
            config::identity(extension)?;
            let format = Format::from_extension(extension);
            if matches!(format, Some(Format::Markdown | Format::Html)) {
                return Err(format!("cannot replace built-in format {extension}"));
            }
            let worker = host.owner(&host.adapters, &selection.id)?;
            config::schema(
                &worker.manifest.adapters[local_name(&selection.id)?].options_schema,
                &selection.options,
                &selection.id,
            )?;
        }
        if let Some(selection) = &host.policy.code_extractor {
            let worker = host.owner(&host.adapters, &selection.id)?;
            let adapter = &worker.manifest.adapters[local_name(&selection.id)?];
            if adapter.provides != ["omnicaliber/code-dependencies@1"]
                && adapter.provides != ["omnicaliber/code-diagnostics@1"]
            {
                return Err(
                    "code extractor must provide code-dependencies@1 or code-diagnostics@1".into(),
                );
            }
            config::schema(&adapter.options_schema, &selection.options, &selection.id)?;
        }
        if let Some(selection) = &host.policy.reporter {
            let worker = host.owner(&host.reporters, &selection.id)?;
            config::schema(
                &worker.manifest.reporters[local_name(&selection.id)?],
                &selection.options,
                &selection.id,
            )?;
        }
        Ok(host)
    }
    fn load_worker(&mut self, pin: &config::Pin) -> Result<(), String> {
        config::version(&pin.version)?;
        let path = std::fs::canonicalize(self.root.join(&pin.manifest))
            .map_err(|e| format!("manifest {}: {e}", pin.manifest.display()))?;
        let manifest: Manifest = config::read(&path)?;
        config::identity(&manifest.id)?;
        if matches!(manifest.id.as_str(), "omnicaliber" | "builtin") {
            return Err(format!("plugin identity {} is reserved", manifest.id));
        }
        config::version(&manifest.version)?;
        // The manifest protocol is range-checked independently of the policy's,
        // not required to equal it: a single policy may host workers on different
        // protocol versions during a deprecation window (ADR 0015). Each worker's
        // own manifest protocol is authoritative on the wire; `call` stamps it.
        if !SUPPORTED_PROTOCOLS.contains(&manifest.protocol) {
            return Err(format!(
                "{}: manifest declares protocol {}; host supports protocol {}..={}",
                manifest.id,
                manifest.protocol,
                SUPPORTED_PROTOCOLS.start(),
                SUPPORTED_PROTOCOLS.end()
            ));
        }
        if manifest.version != pin.version {
            return Err(format!(
                "{}: manifest version {} does not match policy pin {}",
                manifest.id, manifest.version, pin.version
            ));
        }
        if manifest.command.is_empty() == manifest.browser_module.is_none()
            || manifest.command.iter().any(String::is_empty)
        {
            return Err(format!(
                "{}: declare exactly one of command (nonempty argv) or browser_module",
                manifest.id
            ));
        }
        if manifest.browser_module.is_some()
            && (!manifest.adapters.is_empty() || !manifest.reporters.is_empty())
        {
            return Err("browser modules only export rules".into());
        }
        let mut exports = std::collections::BTreeSet::new();
        for name in manifest
            .rules
            .keys()
            .chain(manifest.adapters.keys())
            .chain(manifest.reporters.keys())
        {
            if !exports.insert(name) {
                return Err(format!(
                    "duplicate extension identity {}/{name}",
                    manifest.id
                ));
            }
        }
        for (name, rule) in &manifest.rules {
            register(&mut self.rules, &manifest, name)?;
            if manifest.browser_module.is_some() {
                if rule.requires != ["omnicaliber/live-page@1"]
                    || !rule.inputs.is_empty()
                    || !rule.services.is_empty()
                    || !rule.configurable_inputs.is_empty()
                {
                    return Err(format!(
                        "{name}: browser modules require live-page@1 without worker inputs or services"
                    ));
                }
            } else {
                Self::validate_fact_requirements(rule, name)?;
            }
            jsonschema::validator_for(&rule.options_schema).map_err(|e| format!("{name}: {e}"))?;
        }
        for (name, adapter) in &manifest.adapters {
            register(&mut self.adapters, &manifest, name)?;
            if adapter.provides != ["prose"]
                && adapter.provides != ["prose", "omnicaliber/code-comments@1"]
                && adapter.provides != ["omnicaliber/code-dependencies@1"]
                && adapter.provides != ["omnicaliber/code-diagnostics@1"]
            {
                return Err(format!("{name}: unsupported adapter capabilities"));
            }
            jsonschema::validator_for(&adapter.options_schema)
                .map_err(|e| format!("{name}: {e}"))?;
        }
        for (name, schema) in &manifest.reporters {
            register(&mut self.reporters, &manifest, name)?;
            jsonschema::validator_for(schema).map_err(|e| format!("{name}: {e}"))?;
        }
        let id = manifest.id.clone();
        if self
            .workers
            .insert(
                id.clone(),
                Worker {
                    manifest,
                    directory: path.parent().ok_or("manifest has no directory")?.into(),
                },
            )
            .is_some()
        {
            return Err(format!("duplicate plugin identity {id}"));
        }
        Ok(())
    }
    pub(crate) fn rule_producer(
        &self,
        id: &str,
    ) -> Result<crate::execution::run_results::Producer, String> {
        let worker = self.owner(&self.rules, id)?;
        Ok(crate::execution::run_results::Producer::Worker {
            name: worker.manifest.id.clone(),
            version: worker.manifest.version.clone(),
        })
    }

    fn owner<'a>(
        &'a self,
        registry: &BTreeMap<String, String>,
        id: &str,
    ) -> Result<&'a Worker, String> {
        let owner = registry
            .get(id)
            .ok_or_else(|| format!("unknown extension {id}; use plugin-id/export-name"))?;
        self.workers
            .get(owner)
            .ok_or_else(|| format!("missing plugin {owner}"))
    }
    fn validate_rules(&self, rules: &BTreeMap<String, Value>) -> Result<(), String> {
        for (id, options) in rules {
            if id.starts_with("omnicaliber/") {
                if !options.is_null() {
                    self.builtin_config(id, options)?;
                } else if self.registry.get(id).is_none() {
                    return Err(format!("unknown built-in rule {id}"));
                }
                continue;
            }
            let worker = self.owner(&self.rules, id)?;
            if !options.is_null() {
                config::schema(
                    &worker.manifest.rules[local_name(id)?].options_schema,
                    options,
                    id,
                )?;
            }
        }
        Ok(())
    }
    pub(crate) fn builtin_config(
        &self,
        id: &str,
        options: &Value,
    ) -> Result<crate::config::Config, String> {
        if !id.starts_with("omnicaliber/") {
            return Err("expected canonical first-party identity".into());
        }
        let settings: crate::config::RuleConfig =
            serde_json::from_value(options.clone()).map_err(|error| format!("{id}: {error}"))?;
        if !settings.enabled || settings.requires.is_some() {
            return Err(format!(
                "{id}: use null to disable; conceptual-type requirements are not supported in mixed runs"
            ));
        }
        let config = crate::config::Config {
            rules: BTreeMap::from([(id.into(), settings)]),
            structured: if self.policy.structured.is_null() {
                crate::artifacts::structured::Selection::default()
            } else {
                serde_json::from_value(self.policy.structured.clone())
                    .map_err(|error| format!("structured: {error}"))?
            },
            ..Default::default()
        };
        config.select(&self.registry, &[])?;
        Ok(config)
    }

    /// Effective qualified rule identities after path overrides and CLI selection.
    ///
    /// # Errors
    /// Rejects invalid selections and paths.
    pub fn selected_rules(&self, path: &Path, selected: &[String]) -> Result<Vec<String>, String> {
        Ok(self.effective(path, selected)?.into_keys().collect())
    }

    pub(crate) fn effective(
        &self,
        path: &Path,
        selected: &[String],
    ) -> Result<BTreeMap<String, Value>, String> {
        // Resolve existing parent symlinks (for example /var -> /private/var)
        // without opening the artifact, including when the artifact is missing.
        let absolute = policy_path(path)?;
        let relative = absolute.strip_prefix(&self.root).unwrap_or(&absolute);
        let mut rules = self.policy.rules.clone();
        for patch in &self.policy.overrides {
            if globset::Glob::new(&patch.files)
                .map_err(|e| e.to_string())?
                .compile_matcher()
                .is_match(relative)
            {
                rules.extend(patch.rules.clone());
            }
        }
        rules.retain(|_, value| !value.is_null());
        for id in selected {
            if !rules.contains_key(id) {
                return Err(format!(
                    "{}: selected rule {id} is not enabled",
                    path.display()
                ));
            }
        }
        if !selected.is_empty() {
            rules.retain(|id, _| selected.contains(id));
        }
        Ok(rules)
    }
    pub(crate) fn format(&self, path: &Path) -> Result<String, String> {
        let extension = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if Format::from_extension(&extension).is_some_and(Format::worker_supported)
            || self.policy.formats.contains_key(&extension)
        {
            Ok(extension)
        } else {
            Err(format!(
                "{}: no adapter for extension {extension:?}; configure formats before running rules",
                path.display()
            ))
        }
    }
    /// Inspect resolved versions, options, and applicability without running code.
    ///
    /// # Errors
    /// Rejects unsupported files or selections before reading artifact contents.
    pub fn inspect(&self, paths: &[PathBuf], selected: &[String]) -> Result<Value, String> {
        let mut artifacts = Vec::new();
        for path in paths {
            let format = self.format(path)?;
            let capabilities = if self.policy.formats.contains_key(&format) {
                if self.comment_adapter(path)? {
                    vec!["prose", "omnicaliber/code-comments@1"]
                } else {
                    vec!["prose"]
                }
            } else {
                Format::from_extension(&format)
                    .map_or_else(Vec::new, |format| format.capabilities().to_vec())
            };
            let rules = self.effective(path, selected)?;
            for (id, options) in &rules {
                if id.starts_with("omnicaliber/") {
                    use crate::execution::applicability::Runner;
                    use crate::formats::InputKind;
                    let config = self.builtin_config(id, options)?;
                    if self.comment_adapter(path)? {
                        crate::execution::comments::validate_rules(
                            &config.select(&self.registry, &[])?,
                        )?;
                    }
                    let kind = match Format::from_extension(&format) {
                        Some(
                            format
                            @ (Format::Markdown | Format::Html | Format::Json | Format::Yaml),
                        ) => format.input_kind(),
                        _ if self.comment_adapter(path)? => InputKind::Markdown,
                        _ => {
                            return Err(format!(
                                "{id}: built-in checks do not support format {format}"
                            ));
                        }
                    };
                    Runner::asynchronous(kind)
                        .validate(
                            &config.select(&self.registry, &[])?,
                            false,
                            config.structured.compile()?.has_fields(),
                        )
                        .map_err(|error| format!("{id}: {error}"))?;
                    continue;
                }
                let rule = self.rule_definition(id)?;
                let requirements: Vec<&str> = if rule.requires == ["omnicaliber/plan-inputs@1"] {
                    vec![]
                } else if rule.inputs.is_empty() {
                    rule.requires.iter().map(String::as_str).collect()
                } else {
                    for input in rule.inputs.values() {
                        let source = self.source_path(path, &input.source)?;
                        if !self.supports_fact(&source, &input.capability)? {
                            return Err(format!(
                                "{id}: source {} lacks required capability {}",
                                input.source, input.capability
                            ));
                        }
                    }
                    vec![]
                };
                for required in requirements {
                    if !capabilities.contains(&required) {
                        return Err(format!(
                            "{id}: adapter for {format} lacks required capability {required}"
                        ));
                    }
                }
            }
            artifacts.push(json!({"path": path, "format": format, "rules": rules, "capabilities": capabilities, "projections": self.effective_projections(path)?}));
        }
        for id in selected {
            if id.starts_with("omnicaliber/") {
                if self.registry.get(id).is_none() {
                    return Err(format!("unknown built-in rule {id}"));
                }
            } else {
                self.owner(&self.rules, id)?;
            }
        }
        Ok(
            json!({"protocol": self.policy.protocol, "plugins": self.workers.values().map(|w| &w.manifest).collect::<Vec<_>>(), "artifacts": artifacts, "rules": self.policy.rules, "formats": self.policy.formats, "sources": self.policy.sources, "overrides": self.policy.overrides, "selected": selected, "reporter": self.policy.reporter, "timeout_ms": self.policy.timeout_ms, "jobs": self.policy.jobs, "source_memory_mib": self.policy.source_memory_mib}),
        )
    }
    pub(crate) fn timeout_ms(&self) -> u64 {
        self.policy.timeout_ms
    }

    pub(crate) fn evaluation_revision(
        &self,
        rules: &BTreeMap<String, Value>,
        implementation: &str,
    ) -> Result<String, String> {
        let mut normalized = rules.clone();
        let mut definitions = Vec::new();
        for (id, settings) in &mut normalized {
            if id.starts_with("omnicaliber/") {
                let descriptor = self
                    .registry
                    .get(id)
                    .ok_or_else(|| format!("unknown rule: {id}"))?;
                let config: crate::config::RuleConfig = serde_json::from_value(settings.clone())
                    .map_err(|error| format!("{id}: {error}"))?;
                let validated = self.registry.validate(id, config.options)?;
                settings["options"] = validated.options().clone();
                definitions.push((id.clone(), descriptor.metadata().semantics.clone()));
            }
        }
        let manifests: Vec<_> = self
            .workers
            .values()
            .map(|worker| &worker.manifest)
            .collect();
        let contract = format!(
            "worker-evaluation-v3:{normalized:?}:{definitions:?}:{manifests:?}:{:?}:{:?}:{:?}:{:?}:{:?}:{:?}:{:?}:{:?}:{:?}",
            self.policy.structured,
            self.policy.projections,
            self.policy.sources,
            self.policy.formats,
            self.policy.overrides,
            self.policy.prose_extractors,
            self.policy.relationship_declarations,
            implementation,
            self.models
                .as_ref()
                .map(|models| models.provider.evaluation_identity())
        );
        Ok(
            crate::artifacts::evidence::Snapshot::new(contract.as_bytes())
                .digest()
                .into(),
        )
    }

    pub(crate) fn jobs(&self) -> usize {
        // Mapped inputs can grow after primary admission. Serializing those runs
        // avoids competing reservations and hold-and-wait deadlocks.
        if self.workers.values().any(|worker| {
            worker.manifest.rules.values().any(|rule| {
                rule.requires == ["omnicaliber/plan-inputs@1"]
                    || rule
                        .inputs
                        .values()
                        .any(|input| input.capability == "omnicaliber/mapped-prose@1")
            })
        }) {
            1
        } else {
            self.policy.jobs
        }
    }
    async fn call(
        &self,
        worker: &Worker,
        request: impl requests::HostRequest,
        cancellation: &Cancellation,
        artifact: Option<&str>,
    ) -> Result<Value, String> {
        if cancellation.cancelled() {
            return Err("cancelled".into());
        }
        // Stamp the negotiated protocol the host accepted for this worker, so the
        // version on the wire is the one load-time negotiation validated, not a
        // literal repeated at each call site.
        let request = requests::serialize(request, worker.manifest.protocol)?;
        let bounded = matches!(
            request["operation"].as_str(),
            Some("plan-inputs@1" | "check-inputs@1" | "extract-comments@1")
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
                result = crate::adapter_process::run_async(&executable, &arguments, Some(&input), &worker.manifest.id, Duration::from_millis(self.policy.timeout_ms), bounded.then_some(8 * 1024 * 1024)) => result?,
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
        let Some(Selection { id, options }) = &self.policy.reporter else {
            return Ok(None);
        };
        let worker = self.owner(&self.reporters, id)?;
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
fn register(
    registry: &mut BTreeMap<String, String>,
    manifest: &Manifest,
    name: &str,
) -> Result<(), String> {
    config::identity(name)?;
    let id = format!("{}/{name}", manifest.id);
    if registry.insert(id.clone(), manifest.id.clone()).is_some() {
        return Err(format!("duplicate extension identity {id}"));
    }
    Ok(())
}
fn local_name(id: &str) -> Result<&str, String> {
    id.split_once('/')
        .map(|(_, name)| name)
        .ok_or_else(|| format!("invalid qualified identity {id}"))
}

fn policy_path(path: &Path) -> Result<PathBuf, String> {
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
