//! Pinned manifests, and the checks that configuration entries pass against them.
//! Loading reads manifests and never executes plugin code.
use super::{local_name, planning::validate_inputs};
use crate::config::{
    Config, RuleConfig,
    plugins::{self as config, FactInput, Manifest, Pin, Projections, Rule, Selection},
};
use crate::formats::Format;
use std::{
    collections::BTreeMap,
    ops::RangeInclusive,
    path::{Path, PathBuf},
    time::Duration,
};

/// The capability sets an adapter may declare, in manifest order.
const ADAPTER_CAPABILITIES: &[&[&str]] = &[
    &["prose"],
    &["prose", "omnicaliber/code-comments@1"],
    &["prose", "omnicaliber/declarations@1"],
    &[
        "prose",
        "omnicaliber/code-comments@1",
        "omnicaliber/declarations@1",
    ],
    &["omnicaliber/code-dependencies@1"],
    &["omnicaliber/code-diagnostics@1"],
];

/// Worker protocol versions this host speaks. The host negotiates against this
/// range when loading each manifest, and rejects any declaring a protocol
/// outside it (ADR 0015). A single version today; authoring a successor
/// protocol widens the range and opens a deprecation window rather than changing
/// this mechanism.
pub(crate) const SUPPORTED_PROTOCOLS: RangeInclusive<u32> = 2..=2;
/// Capabilities that a top-level `adapters` entry can supply.
const CONFIGURABLE_CAPABILITIES: [&str; 2] = [
    "omnicaliber/code-dependencies@1",
    "omnicaliber/code-diagnostics@1",
];

#[derive(Clone)]
pub(crate) struct Worker {
    pub(crate) manifest: Manifest,
    pub(super) directory: PathBuf,
    /// Bounds each call, including pipe transfer.
    pub(crate) timeout: Duration,
}

/// The plugins that one configuration pins, indexed by qualified export.
#[derive(Clone, Default)]
pub(crate) struct Plugins {
    pub(super) views: BTreeMap<String, BTreeMap<String, super::semantic_views::ResolvedView>>,
    pub(super) workers: BTreeMap<String, Worker>,
    rules: BTreeMap<String, String>,
    adapters: BTreeMap<String, String>,
    reporters: BTreeMap<String, String>,
    fetchers: BTreeMap<String, String>,
}

impl Plugins {
    /// Load the pinned manifests and validate the settings that select adapters,
    /// sources, and the reporter. Rule entries are validated with the others.
    pub(crate) fn load(config: &Config, root: &Path) -> Result<Self, String> {
        let mut plugins = Self::default();
        if let Some(manifest) = &config.component {
            plugins.register_exports(manifest)?;
            plugins.workers.insert(
                manifest.id.clone(),
                Worker {
                    manifest: manifest.clone(),
                    directory: root.into(),
                    timeout: Duration::from_secs(5),
                },
            );
        }
        for pin in &config.plugins {
            plugins.load_manifest(root, pin)?;
        }
        plugins.bind_views(config, root)?;
        crate::relationships::inventory::declarations(&config.relationship_declarations)?;
        validate_sources(config)?;
        for (extension, selection) in &config.formats {
            let name = |error| format!("formats.{extension}: {error}");
            config::identity(extension).map_err(name)?;
            if extension.bytes().any(|byte| byte.is_ascii_uppercase()) {
                return Err(name("write the extension in lowercase".into()));
            }
            // Source code has only a bundled comment grammar, which an adapter
            // can replace. TOML has no view of its own.
            if Format::from_extension(extension)
                .is_some_and(|format| !matches!(format, Format::Code(_) | Format::Toml))
            {
                return Err(name("this extension already has a built-in format".into()));
            }
            plugins.validate_adapter(selection).map_err(name)?;
            if !plugins
                .adapter(&selection.id)?
                .provides
                .iter()
                .any(|capability| capability == "prose")
            {
                return Err(name(format!("{} doesn't provide prose", selection.id)));
            }
        }
        for (capability, selection) in &config.adapters {
            let name = |error| format!("adapters.{capability}: {error}");
            if !CONFIGURABLE_CAPABILITIES.contains(&capability.as_str()) {
                return Err(name(format!(
                    "expected {}",
                    CONFIGURABLE_CAPABILITIES.join(" or ")
                )));
            }
            plugins.validate_adapter(selection).map_err(name)?;
            if plugins.adapter(&selection.id)?.provides != [capability.as_str()] {
                return Err(name(format!("{} doesn't provide it", selection.id)));
            }
        }
        if let Some(selection) = &config.reporter {
            let worker = plugins.reporter_worker(&selection.id)?;
            config::schema(
                &worker.manifest.reporters[local_name(&selection.id)?],
                &selection.options,
                &selection.id,
            )?;
        }
        Ok(plugins)
    }

    fn load_manifest(&mut self, root: &Path, pin: &Pin) -> Result<(), String> {
        if !(1..=86_400).contains(&pin.timeout_seconds) {
            return Err(format!(
                "{}: timeout_seconds must be between 1 and 86400",
                pin.manifest.display()
            ));
        }
        config::version(&pin.version)?;
        let path = std::fs::canonicalize(root.join(&pin.manifest))
            .map_err(|e| format!("manifest {}: {e}", pin.manifest.display()))?;
        let manifest: Manifest = config::read(&path)?;
        config::identity(&manifest.id)?;
        if matches!(manifest.id.as_str(), "omnicaliber" | "builtin") {
            return Err(format!("plugin identity {} is reserved", manifest.id));
        }
        config::version(&manifest.version)?;
        // One configuration may host workers on different protocol versions during
        // a deprecation window (ADR 0015). `call` stamps each manifest's own.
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
                "{}: manifest version {} does not match configured pin {}",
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
        if manifest.browser_module.is_some() && manifest.encoding.is_some() {
            return Err(format!(
                "{}: encoding applies only to a command",
                manifest.id
            ));
        }
        if manifest.browser_module.is_some()
            && (!manifest.adapters.is_empty()
                || !manifest.reporters.is_empty()
                || !manifest.fetchers.is_empty())
        {
            return Err("browser modules only export rules".into());
        }
        self.register_exports(&manifest)?;
        let id = manifest.id.clone();
        if self
            .workers
            .insert(
                id.clone(),
                Worker {
                    manifest,
                    timeout: Duration::from_secs(pin.timeout_seconds),
                    directory: path.parent().ok_or("manifest has no directory")?.into(),
                },
            )
            .is_some()
        {
            return Err(format!("duplicate plugin identity {id}"));
        }
        Ok(())
    }

    /// Index a manifest's exports by qualified ID, and validate each declaration.
    fn register_exports(&mut self, manifest: &Manifest) -> Result<(), String> {
        super::semantic_views::validate_contracts(manifest)?;
        let mut exports = std::collections::BTreeSet::new();
        for name in manifest
            .rules
            .keys()
            .chain(manifest.adapters.keys())
            .chain(manifest.reporters.keys())
            .chain(&manifest.fetchers)
        {
            if !exports.insert(name) {
                return Err(format!(
                    "duplicate extension identity {}/{name}",
                    manifest.id
                ));
            }
        }
        for (name, rule) in &manifest.rules {
            register(&mut self.rules, manifest, name)?;
            if !rule.implementation_files.is_empty()
                && (manifest.command.is_empty()
                    || manifest.component_digest.is_some()
                    || rule.implementation_files.iter().any(|file| {
                        file.is_empty() || file.contains('\0') || !Path::new(file).is_relative()
                    }))
            {
                return Err(format!(
                    "{name}: implementation_files requires a command worker and nonempty relative paths"
                ));
            }
            if manifest.browser_module.is_some() {
                if rule.requires != ["omnicaliber/live-page@1"]
                    || !rule.inputs.is_empty()
                    || !rule.services.is_empty()
                    || !rule.configurable_inputs.is_empty()
                    || rule.compares_files()
                {
                    return Err(format!(
                        "{name}: browser modules require live-page@1 without worker inputs or services"
                    ));
                }
            } else {
                super::Host::validate_fact_requirements(rule, name)?;
            }
            jsonschema::validator_for(&rule.options_schema).map_err(|e| format!("{name}: {e}"))?;
        }
        for (name, adapter) in &manifest.adapters {
            register(&mut self.adapters, manifest, name)?;
            if !ADAPTER_CAPABILITIES
                .iter()
                .any(|allowed| *allowed == adapter.provides.as_slice())
            {
                return Err(format!("{name}: unsupported adapter capabilities"));
            }
            jsonschema::validator_for(&adapter.options_schema)
                .map_err(|e| format!("{name}: {e}"))?;
        }
        let mut enabled = std::collections::BTreeSet::new();
        for name in &manifest.enumerators {
            if !manifest.fetchers.contains(name) || !enabled.insert(name) {
                return Err(format!(
                    "{name}: enumerators must list distinct declared fetchers"
                ));
            }
        }
        for name in &manifest.fetchers {
            register(&mut self.fetchers, manifest, name)?;
        }
        for (name, schema) in &manifest.reporters {
            register(&mut self.reporters, manifest, name)?;
            jsonschema::validator_for(schema).map_err(|e| format!("{name}: {e}"))?;
        }
        Ok(())
    }

    fn owner<'a>(
        &'a self,
        exports: &BTreeMap<String, String>,
        id: &str,
    ) -> Result<&'a Worker, String> {
        let owner = exports
            .get(id)
            .ok_or_else(|| format!("unknown extension {id}; use plugin-id/export-name"))?;
        self.workers
            .get(owner)
            .ok_or_else(|| format!("missing plugin {owner}"))
    }

    pub(crate) fn rule_worker(&self, id: &str) -> Result<&Worker, String> {
        self.owner(&self.rules, id)
    }

    pub(crate) fn adapter_worker(&self, id: &str) -> Result<&Worker, String> {
        self.owner(&self.adapters, id)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn fetcher(&self, id: &str) -> Result<&Worker, String> {
        self.owner(&self.fetchers, id)
    }

    pub(crate) fn reporter_worker(&self, id: &str) -> Result<&Worker, String> {
        self.owner(&self.reporters, id)
    }

    pub(crate) fn rule(&self, id: &str) -> Result<&Rule, String> {
        Ok(&self.rule_worker(id)?.manifest.rules[local_name(id)?])
    }

    /// Whether a plugin rule compares sets of files.
    pub(crate) fn compares_files(&self, id: &str) -> bool {
        self.rule(id).is_ok_and(Rule::compares_files)
    }

    /// The ID of every rule that a pinned plugin declares.
    pub(crate) fn rule_ids(&self) -> std::collections::BTreeSet<String> {
        self.rules
            .keys()
            .filter(|id| self.rule(id).is_ok_and(|rule| rule.provides.is_none()))
            .cloned()
            .collect()
    }

    pub(crate) fn adapter(&self, id: &str) -> Result<&config::Adapter, String> {
        Ok(&self.adapter_worker(id)?.manifest.adapters[local_name(id)?])
    }

    fn validate_adapter(&self, selection: &Selection) -> Result<(), String> {
        config::schema(
            &self.adapter(&selection.id)?.options_schema,
            &selection.options,
            &selection.id,
        )
    }

    /// Validate one worker rule entry, whether or not it's enabled.
    pub(crate) fn validate_rule(
        &self,
        id: &str,
        settings: &RuleConfig,
        locate: impl FnOnce(&str, String) -> String,
    ) -> Result<(), String> {
        if !self.rules.contains_key(id) {
            return Err(format!("unknown rule: {id}"));
        }
        if self.rule(id)?.provides.is_some() {
            return Err(format!("{id}: select a provider through semantic_views"));
        }
        if settings.needs_option_validation() {
            config::schema_with_location(
                &self.rule(id)?.options_schema,
                settings.effective_options(),
                id,
                locate,
            )?;
        }
        if settings.confidence_threshold.is_some() {
            return Err(format!(
                "{id}: confidence_threshold is not supported; worker findings carry no confidence"
            ));
        }
        if settings.derivations.is_some() {
            return Err(format!(
                "{id}: derivations are not supported; worker rules read native views or named inputs"
            ));
        }
        self.validate_sets(id, settings)?;
        if settings.projections.is_some() {
            self.resolve_inputs(id, settings.projections.as_ref())?;
        }
        Ok(())
    }

    /// Check that an entry gives files for exactly the sets that its rule declares.
    fn validate_sets(&self, id: &str, settings: &RuleConfig) -> Result<(), String> {
        let rule = self.rule(id)?;
        if !rule.compares_files() {
            return match settings.sets {
                Some(_) => Err(format!("{id}: the rule's manifest declares no sets")),
                None => Ok(()),
            };
        }
        if settings.projections.is_some() || settings.requires.is_some() {
            return Err(format!(
                "{id}: projections and requires are not supported for a rule that compares files"
            ));
        }
        let configured = settings.sets.as_ref().map(|sets| &sets.0);
        for name in rule.sets.keys() {
            if configured.is_none_or(|sets| !sets.contains_key(name)) {
                return Err(format!(
                    "{id}: sets.{name}: the rule needs the files of this set"
                ));
            }
        }
        for (name, set) in configured.into_iter().flatten() {
            if let Some(input) = rule.sets.get(name) {
                self.validate_binding(id, name, input, set)?;
            }
            if !rule.sets.contains_key(name) {
                return Err(format!(
                    "{id}: sets.{name}: the rule's manifest declares no such set"
                ));
            }
        }
        Ok(())
    }

    /// A rule's named inputs, with configured selectors in place of its defaults.
    pub(crate) fn resolve_inputs(
        &self,
        id: &str,
        overrides: Option<&Projections>,
    ) -> Result<BTreeMap<String, FactInput>, String> {
        let rule = self.rule(id)?;
        let mut inputs = rule.inputs.clone();
        if let Some(overrides) = overrides {
            if rule.requires != ["omnicaliber/fact-inputs@1"] {
                return Err(format!("{id}: projections require fixed fact inputs"));
            }
            for (name, fields) in &overrides.0 {
                if !rule.configurable_inputs.contains(name) {
                    return Err(format!(
                        "{id}/{name}: input does not allow selector overrides"
                    ));
                }
                let input = inputs.get_mut(name).ok_or("unknown input override")?;
                if !input.fields.keys().eq(fields.0.keys()) {
                    return Err(format!(
                        "{id}/{name}: selector aliases must match manifest defaults"
                    ));
                }
                input.fields.clone_from(&fields.0);
            }
        }
        if !inputs.is_empty() {
            validate_inputs(&inputs)?;
        }
        Ok(inputs)
    }
}

pub(super) const MAX_SOURCES: usize = 1024;

fn validate_sources(config: &Config) -> Result<(), String> {
    if config.sources.len() > MAX_SOURCES {
        return Err(format!(
            "at most {MAX_SOURCES} auxiliary sources are allowed"
        ));
    }
    for name in config.sources.keys() {
        config::identity(name)?;
        if name == "primary" || name.len() > 64 {
            return Err("source names must be at most 64 bytes; primary is reserved".into());
        }
    }
    if config.source_memory_mib == 0
        || usize::try_from(u64::from(config.source_memory_mib) * 1_048_576).is_err()
    {
        return Err(
            "source_memory_mib must be positive and fit this platform's address space".into(),
        );
    }
    Ok(())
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
