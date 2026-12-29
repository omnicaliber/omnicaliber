//! JSON/JSON5 rule configuration and path-scoped selection.
#[cfg_attr(target_arch = "wasm32", allow(dead_code, reason = "no plugin runs"))]
mod file_sets;
mod option_source;
pub(crate) mod plugins;
mod unmatched;
pub(crate) use file_sets::CompiledSet;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use file_sets::SetPattern;
pub use file_sets::VERSION_CONTROL;
pub use unmatched::{UnmatchedOverride, UnmatchedPattern};

/// Decode native policy data without losing repeated fields.
///
/// # Errors
/// Rejects invalid JSON and duplicate keys at any nesting depth.
#[cfg(not(target_arch = "wasm32"))]
pub fn parse_unique_json(bytes: &[u8]) -> serde_json::Result<serde_json::Value> {
    serde_json::from_slice(bytes).map(|crate::adapter_process::UniqueValue(value)| value)
}

use std::{
    collections::BTreeMap,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

use globset::{Glob, GlobBuilder, GlobSet, GlobSetBuilder};

use serde::{Deserialize, Serialize};

use crate::{
    plugins::Plugins,
    rule_definition::Registry,
    rule_id::RuleId,
    rules::{Rule, catalog::Analysis},
};
use plugins::{FileSets, Pin, Projections, Selection, unique_map};

/// Common policy and rule-owned options. Omitted `enabled` means true.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RuleConfig {
    /// Whether this rule participates in a run.
    #[serde(default = "enabled")]
    pub enabled: bool,
    /// Rule-owned settings, validated by its registered typed factory.
    #[serde(
        default,
        deserialize_with = "supplied_options",
        skip_serializing_if = "Option::is_none"
    )]
    pub options: Option<serde_json::Value>,
    /// Whether source comments may hide this rule's findings.
    #[serde(default = "enabled")]
    pub allow_inline_suppression: bool,
    /// Override the rule's default severity.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub severity: Option<crate::severity::Severity>,
    /// Override a supported reporting confidence threshold.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confidence_threshold: Option<f64>,
    /// Conceptual type required before evaluation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires: Option<crate::facet::ConceptualType>,
    /// Derivations the rule runs over (ADR 0056). When set, the rule runs on
    /// every route that uses only these derivations; omitted, it runs on its
    /// analysis's default route.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub derivations: Option<Vec<String>>,
    /// Selectors for a worker rule's configurable inputs. Each named input
    /// takes a complete selector map.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) projections: Option<Projections>,
    /// The files in each set of a worker rule that compares files (ADR 0064).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) sets: Option<FileSets>,
    /// Whether the entry is a default that no part of the configuration names.
    #[serde(skip)]
    unrequested: bool,
}

fn empty_options() -> serde_json::Value {
    serde_json::json!({})
}

fn supplied_options<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<serde_json::Value>, D::Error> {
    serde_json::Value::deserialize(d).map(Some)
}

impl RuleConfig {
    pub(crate) fn effective_options(&self) -> &serde_json::Value {
        static EMPTY: std::sync::LazyLock<serde_json::Value> =
            std::sync::LazyLock::new(empty_options);
        self.options.as_ref().unwrap_or(&EMPTY)
    }

    pub(crate) fn needs_option_validation(&self) -> bool {
        self.enabled || self.options.is_some()
    }
}

impl Default for RuleConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            options: None,
            allow_inline_suppression: true,
            severity: None,
            confidence_threshold: None,
            requires: None,
            derivations: None,
            projections: None,
            sets: None,
            unrequested: false,
        }
    }
}

const fn enabled() -> bool {
    true
}

/// One conceptual-type namespace the classifier can fill (ADR 0026). The option
/// set is *derived* from the types active rules target, never configured here;
/// this carries only how to classify the genuine remainder: the `Choice`
/// wording and version, the calibrated-score gate, and any deterministic signals
/// that win over the model.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FacetConfig {
    /// Instructions for the bounded `Choice` the model answers when no
    /// deterministic signal classifies an artifact. A blank question makes the
    /// namespace deterministic-only (signals classify; the model never runs).
    #[serde(default)]
    pub question: String,
    /// Question wording version, folded into the decision cache key.
    #[serde(default = "version_one")]
    pub version: u32,
    /// Minimum calibrated score to accept the model's pick; below it the artifact
    /// routes to `unknown` rather than a guess.
    #[serde(default = "default_facet_threshold")]
    pub threshold: f64,
    /// Deterministic signals that classify an artifact for free and override the
    /// model: front-matter `type:` values, path globs, and filenames.
    #[serde(default)]
    pub signals: Vec<FacetSignal>,
}

/// A deterministic classification signal: the owner's declared intent, which
/// wins over any model guess (ADR 0026). A match on any arm sets the type.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FacetSignal {
    /// The conceptual type this signal sets.
    #[serde(rename = "type")]
    pub conceptual_type: crate::facet::ConceptualType,
    /// Front-matter `type:` values (case-insensitive) that set this type.
    #[serde(default)]
    pub front_matter: Vec<String>,
    /// Path globs (relative to the config directory) that set this type.
    #[serde(default)]
    pub paths: Vec<String>,
    /// Filenames (without directory, case-insensitive) that set this type.
    #[serde(default)]
    pub filenames: Vec<String>,
}

const fn version_one() -> u32 {
    1
}

const fn default_facet_threshold() -> f64 {
    0.6
}

/// Where native checks persist reusable results.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CacheScope {
    /// Keep each working directory independent.
    #[default]
    Worktree,
    /// Share storage across linked Git worktrees.
    Repository,
}

/// Project cache policy. Only the host can grant storage to workers.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum CachePolicy {
    /// Select one local store.
    Local {
        /// Scope for local storage.
        #[serde(default)]
        scope: CacheScope,
    },
    /// Request a named cache from the host.
    Remote {
        /// An identifier the host must authorize.
        #[serde(deserialize_with = "remote_name")]
        remote: String,
    },
}

impl Default for CachePolicy {
    fn default() -> Self {
        Self::Local {
            scope: CacheScope::Worktree,
        }
    }
}

fn remote_name<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let name = String::deserialize(deserializer)?;
    if name
        .as_bytes()
        .first()
        .is_some_and(u8::is_ascii_alphanumeric)
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        Ok(name)
    } else {
        Err(serde::de::Error::custom("invalid remote cache name"))
    }
}

/// A rule configuration. The [default rules][`Metadata::on_by_default`] that it omits
/// stay on, and other omitted rules are off.
///
/// [`Metadata::on_by_default`]: crate::rule_definition::Metadata::on_by_default
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(skip)]
    source: Option<Arc<option_source::Source>>,
    /// Where an editor finds the JSON Schema for this file. Nothing here reads it.
    #[serde(default, rename = "$schema")]
    pub schema: String,
    /// Storage scope for reusable results.
    #[serde(default)]
    pub cache: CachePolicy,
    /// Field and record selection for structured inputs.
    #[serde(default)]
    pub structured: crate::artifacts::structured::Selection,
    /// Globs for files and directories that directory and glob discovery skips.
    /// A file named directly is still checked.
    #[serde(default)]
    pub exclude: Vec<String>,
    /// Ordered path-scoped patches to the base rules.
    #[serde(default)]
    pub overrides: Vec<OverrideConfig>,
    /// Settings keyed by stable rule ID.
    #[serde(default, deserialize_with = "unique_map")]
    pub rules: BTreeMap<String, RuleConfig>,
    /// Shared decision-provider settings. Credentials come from the CLI environment.
    #[serde(default)]
    pub decisions: crate::decisions::ProviderConfig,
    /// Web-grounded verifier (Parallel Decisions) settings, used only when a
    /// omnicaliber/fact-check rule selects `verifier: parallel`. Credentials come from
    /// `PARALLEL_API_KEY` in the CLI environment.
    #[serde(default = "parallel_defaults")]
    pub parallel: crate::decisions::OpenRouterConfig,
    /// Conceptual-type facet namespaces the classifier can fill, keyed by
    /// namespace (ADR 0026). A namespace is classified only when an enabled rule
    /// targets a type in it; this supplies the `Choice` wording, score gate, and
    /// deterministic signals for the remainder.
    #[serde(default)]
    pub facets: BTreeMap<String, FacetConfig>,
    /// Project inputs for project-relationship rules, relative to this file
    /// (ADR 0050). The CLI's `--project` replaces it.
    #[serde(default)]
    pub project: Option<PathBuf>,
    /// Backends for each derivation, keyed by derivation name (ADR 0056).
    /// Executables resolve against this file's directory.
    #[serde(default)]
    pub extractors: crate::extractors::ExtractorConfig,
    /// Plugin manifests with exact version pins, relative to this file. A
    /// pinned plugin enables no rule.
    #[serde(default)]
    pub(crate) plugins: Vec<Pin>,
    #[serde(skip)]
    pub(crate) component: Option<plugins::Manifest>,
    #[serde(
        default,
        deserialize_with = "unique_map",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub(crate) semantic_views: BTreeMap<String, plugins::ViewBinding>,
    /// Adapter exports that read other file extensions, keyed by extension.
    #[serde(default, deserialize_with = "unique_map")]
    pub(crate) formats: BTreeMap<String, Selection>,
    /// Adapter exports that supply code facts, keyed by capability.
    #[serde(default, deserialize_with = "unique_map")]
    pub(crate) adapters: BTreeMap<String, Selection>,
    /// Named files that worker rules read beside the checked file, relative to
    /// this file.
    #[serde(default, deserialize_with = "unique_map")]
    pub(crate) sources: BTreeMap<String, PathBuf>,
    /// Relationship kinds that worker rules can request.
    #[serde(default)]
    pub(crate) relationship_declarations: Vec<crate::relationships::inventory::Declaration>,
    /// Reporter export that renders a run.
    #[serde(default)]
    pub(crate) reporter: Option<Selection>,
    /// Limit on the bytes retained for worker inputs.
    #[serde(default = "plugins::source_memory_mib")]
    pub(crate) source_memory_mib: u32,
}

/// Default settings for the Parallel verifier: the shared decision defaults with
/// a Parallel model identifier rather than the local Jev alias.
fn parallel_defaults() -> crate::decisions::OpenRouterConfig {
    crate::decisions::OpenRouterConfig {
        model: "parallel/base".into(),
        ..crate::decisions::OpenRouterConfig::default()
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            source: None,
            schema: String::new(),
            cache: CachePolicy::default(),
            structured: crate::artifacts::structured::Selection::default(),
            exclude: Vec::new(),
            overrides: Vec::new(),
            decisions: crate::decisions::ProviderConfig::default(),
            parallel: parallel_defaults(),
            facets: BTreeMap::new(),
            project: None,
            extractors: crate::extractors::ExtractorConfig::default(),
            plugins: Vec::new(),
            component: None,
            formats: BTreeMap::new(),
            semantic_views: BTreeMap::new(),
            adapters: BTreeMap::new(),
            sources: BTreeMap::new(),
            relationship_declarations: Vec::new(),
            reporter: None,
            source_memory_mib: plugins::source_memory_mib(),
            rules: BTreeMap::new(),
        }
    }
}

impl Config {
    /// Turn on each of the registry's default rules that this configuration omits.
    /// [`Self::compile`] does this itself. A host that calls [`Self::select`]
    /// does it first.
    #[must_use]
    pub fn with_defaults(mut self, registry: &Registry) -> Self {
        for descriptor in registry.definitions() {
            let metadata = descriptor.metadata();
            if metadata.on_by_default {
                self.rules
                    .entry(metadata.id().to_owned())
                    .or_insert_with(|| RuleConfig {
                        unrequested: true,
                        ..RuleConfig::default()
                    });
            }
        }
        self
    }

    /// Resolve effective reporting policy from the same assembled definitions as execution.
    #[must_use]
    pub fn finding_policy(&self, registry: &Registry) -> crate::finding_management::FindingPolicy {
        let mut severities = BTreeMap::new();
        let mut thresholds = BTreeMap::new();
        for (id, settings) in &self.rules {
            let Some(descriptor) = registry.get(id) else {
                // A worker finding keeps its own severity unless configured.
                if let Some(severity) = settings.severity {
                    severities.insert(id.clone(), severity);
                }
                continue;
            };
            let metadata = descriptor.metadata();
            severities.insert(id.clone(), settings.severity.unwrap_or(metadata.severity));
            if let Some(threshold) = settings
                .confidence_threshold
                .or(metadata.confidence_threshold)
            {
                thresholds.insert(id.clone(), threshold);
            }
        }
        crate::finding_management::FindingPolicy::new(severities, thresholds)
    }

    /// Validate every entry. `plugins` is absent on hosts that have only the
    /// configuration text; worker rules stay unchecked there and can't run.
    fn validate(
        &self,
        registry: &Registry,
        plugins: Option<&Plugins>,
        override_index: Option<usize>,
    ) -> Result<(), String> {
        self.structured.compile()?;
        self.extractors.resolve(
            Path::new("/"),
            crate::extractors::ConfiguredPrograms::Allowed,
        )?;
        for (id, settings) in &self.rules {
            let locate = |path: &str, message: String| {
                self.source
                    .as_ref()
                    .and_then(|source| {
                        source.diagnostic(
                            override_index,
                            id,
                            settings.effective_options(),
                            path,
                            &message,
                        )
                    })
                    .unwrap_or(message)
            };
            let Some(descriptor) = registry.get(id) else {
                if id.starts_with("omnicaliber/") {
                    return Err(format!("unknown rule: {id}"));
                }
                if let Some(plugins) = plugins {
                    plugins.validate_rule(id, settings, locate)?;
                }
                continue;
            };
            if settings.needs_option_validation() {
                registry.validate_with_location(
                    id,
                    settings.effective_options().clone(),
                    locate,
                )?;
            }
            if settings.projections.is_some() {
                return Err(format!(
                    "{id}: projections are for worker rules; set this rule's selectors in options"
                ));
            }
            if settings.sets.is_some() {
                return Err(format!(
                    "{id}: sets are for worker rules that compare files"
                ));
            }
            if let Some(names) = &settings.derivations {
                crate::extractors::validate_names(names)
                    .map_err(|error| format!("{id}: derivations: {error}"))?;
            }
            if let Some(threshold) = settings.confidence_threshold {
                if !descriptor.metadata().supports_confidence_threshold {
                    return Err(format!("{id}: confidence_threshold is not supported"));
                }
                if !(0.0..=1.0).contains(&threshold) {
                    return Err(format!(
                        "{id}: confidence_threshold must be between 0.0 and 1.0"
                    ));
                }
            }
        }
        self.validate_facets()
    }

    /// Validate all entries before preparing selected, enabled rules, for hosts
    /// that have only the configuration text and can't run plugins.
    ///
    /// # Errors
    /// Rejects invalid options, unavailable execution, unknown or disabled
    /// selections, and enabled worker rules.
    pub fn select(&self, registry: &Registry, selected: &[String]) -> Result<Vec<Rule>, String> {
        let selected = self.prepare(registry, None, selected, None)?;
        match selected.workers.first() {
            Some(rule) => Err(format!(
                "{}: not a built-in rule, and this host doesn't run worker plugins",
                rule.id()
            )),
            None => Ok(selected.builtin),
        }
    }

    fn prepare(
        &self,
        registry: &Registry,
        plugins: Option<&Plugins>,
        selected: &[String],
        mut disabled: Option<&mut Vec<RuleId>>,
    ) -> Result<Selected, String> {
        self.validate(registry, plugins, None)?;
        let compares_files = |id: &str| plugins.is_some_and(|plugins| plugins.compares_files(id));
        for id in selected {
            // An override turns off a file-set rule only for findings in this file, so
            // the run can still name the rule. `ScopedConfig::select` checks the base.
            if compares_files(id) || self.enables(id) {
                continue;
            }
            let Some(skipped) = &mut disabled else {
                return Err(unselectable(id));
            };
            skipped.push(RuleId::new(id)?);
        }
        let mut rules = Selected::default();
        let known = Arc::new(registry.known_rules(plugins));
        for (id, settings) in &self.rules {
            if !settings.enabled || !(selected.is_empty() || selected.contains(id)) {
                continue;
            }
            if registry.get(id).is_none() {
                let rule = WorkerRule {
                    id: RuleId::new(id)?,
                };
                if compares_files(id) {
                    rules.file_sets.push(rule);
                } else {
                    rules.workers.push(rule);
                }
                continue;
            }
            let rule = registry
                .configure(id, settings.effective_options().clone())?
                .with_inline_suppression(settings.allow_inline_suppression)
                .with_known_rules(&known)
                .with_unrequested(settings.unrequested && !selected.contains(id));
            rules.builtin.push(match &settings.derivations {
                Some(names) => rule.with_derivations(
                    crate::extractors::validate_names(names)
                        .map_err(|error| format!("{id}: derivations: {error}"))?,
                ),
                None => rule,
            });
        }
        Ok(rules)
    }

    /// Whether a rule is configured and enabled.
    pub(crate) fn enables(&self, id: &str) -> bool {
        self.rules.get(id).is_some_and(|settings| settings.enabled)
    }

    /// This configuration with only the rules that `keep` accepts.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn with_rules(&self, keep: impl Fn(&str) -> bool) -> Self {
        let mut config = self.clone();
        config.rules.retain(|id, _| keep(id));
        config
    }
}

fn unselectable(id: &str) -> String {
    format!("selected rule is unknown, disabled, or unconfigured: {id}")
}

/// Effective selection shared by paths that match the same overrides.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone)]
pub(crate) struct PathSelection {
    pub rules: Selected,
    pub fields: bool,
    pub disabled: Vec<RuleId>,
}

/// The enabled rules for one input. Each kind of rule has its own list, so a host
/// can't overlook the rules it doesn't run.
#[derive(Clone, Debug, Default)]
pub struct Selected {
    /// Prepared built-in rules.
    pub builtin: Vec<Rule>,
    /// Rules that plugin workers supply and that check one file.
    pub workers: Vec<WorkerRule>,
    /// Rules that plugin workers supply and that compare sets of files. They run once
    /// for the whole run, and the input may not be in their sets.
    pub file_sets: Vec<WorkerRule>,
    /// Rules that apply to the input but that this host won't run. A bare
    /// directive may hide one of their findings, so it can't be judged unused.
    pub left_out: Vec<RuleId>,
    /// Whether the host reports that it skipped a rule because of the input's format
    /// or type. If no other rule reads the input's parsed view, that report is why
    /// malformed input can pass.
    pub unread_is_reported: bool,
}

impl Selected {
    /// The ID of every rule to run.
    #[must_use]
    pub fn ids(&self) -> Vec<String> {
        let builtin = self.builtin.iter().map(|rule| rule.id().to_owned());
        let workers = self.plugin_rules().map(|rule| rule.id().to_string());
        builtin.chain(workers).collect()
    }

    /// Note that the host won't run `rule`, though it applies to the input. If it
    /// reads the input's parsed view, the skips no longer explain why nothing did,
    /// so malformed input has to fail.
    pub fn still_needs_view_of(&mut self, rule: &Rule) {
        self.unread_is_reported &= matches!(
            rule.metadata().analysis(),
            Analysis::LinkedSource | Analysis::SourceText
        );
    }

    /// Whether every rule was skipped for the input, and the host reports that.
    #[must_use]
    pub fn all_skipped(&self) -> bool {
        self.unread_is_reported && self.ids().is_empty()
    }

    /// Every rule that a plugin worker supplies.
    pub fn plugin_rules(&self) -> impl Iterator<Item = &WorkerRule> {
        self.workers.iter().chain(&self.file_sets)
    }
}

/// An enabled rule that a pinned plugin supplies.
#[derive(Clone, Debug)]
pub struct WorkerRule {
    id: RuleId,
}

impl WorkerRule {
    /// The qualified `plugin-id/rule-name`.
    #[must_use]
    pub const fn id(&self) -> &RuleId {
        &self.id
    }
}

/// Rule options supplied by a path override. Omitted fields retain base values.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleOverride {
    /// Change whether the rule participates.
    pub enabled: Option<bool>,
    /// Replace the entire options object; omitted or null inherits the base.
    pub options: Option<serde_json::Value>,
    /// Override inline suppression for matching paths.
    pub allow_inline_suppression: Option<bool>,
    /// Replace effective severity.
    pub severity: Option<crate::severity::Severity>,
    /// Replace effective confidence filtering.
    pub confidence_threshold: Option<f64>,
    /// Replace the conceptual-type requirement; omitted or null inherits it.
    pub requires: Option<crate::facet::ConceptualType>,
    /// Replace the derivations the rule runs over; omitted or null inherits them.
    pub derivations: Option<Vec<String>>,
    /// Replace a worker rule's selectors; omitted or null inherits them.
    pub(crate) projections: Option<Projections>,
}

impl RuleOverride {
    /// Whether the patch changes only the findings of the files that it matches. A
    /// file-set rule runs once, so nothing else can differ between files.
    const fn suits_file_sets(&self) -> bool {
        !matches!(self.enabled, Some(true))
            && self.options.is_none()
            && self.confidence_threshold.is_none()
            && self.requires.is_none()
            && self.derivations.is_none()
            && self.projections.is_none()
    }
}

/// One ordered override selected relative to the configuration directory.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OverrideConfig {
    /// Replace all structured selection settings for matching files.
    pub structured: Option<crate::artifacts::structured::Selection>,
    /// Nonempty list of include globs.
    pub files: Vec<String>,
    /// Globs for files and directories that this override does not apply to.
    #[serde(default)]
    pub exclude: Vec<String>,
    /// Option patches keyed by rule ID.
    #[serde(deserialize_with = "unique_map")]
    pub rules: BTreeMap<String, RuleOverride>,
}

#[derive(Clone)]
struct CompiledOverride {
    files: Vec<String>,
    structured: Option<crate::artifacts::structured::Selection>,
    include: GlobSet,
    exclude: Exclusions,
    rules: BTreeMap<String, RuleOverride>,
}

#[derive(PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
enum OverrideMatch {
    Unmatched,
    Excluded,
    Applied,
}

impl CompiledOverride {
    fn status(&self, path: &Path, relative: &Path) -> OverrideMatch {
        if !self.include.is_match(relative) {
            OverrideMatch::Unmatched
        } else if self.exclude.excludes_file(path) {
            OverrideMatch::Excluded
        } else {
            OverrideMatch::Applied
        }
    }
}

/// A compiled deterministic signal: the type it sets and the matchers for it.
pub struct CompiledSignal {
    /// The conceptual type a match on any arm sets.
    pub conceptual_type: crate::facet::ConceptualType,
    /// Lowercased front-matter `type:` values that set the type.
    pub front_matter: Vec<String>,
    /// Compiled path globs (relative to the config directory) that set the type.
    pub paths: GlobSet,
    /// Lowercased filenames (without directory) that set the type.
    pub filenames: Vec<String>,
}

/// The classifier plan for one conceptual-type namespace: its derived candidate
/// option set and how to resolve the genuine remainder.
pub struct NamespacePlan {
    /// `Choice` instructions; empty means deterministic-only (no model call).
    pub question: String,
    /// Question version, folded into the decision cache key.
    pub version: u32,
    /// Calibrated-score gate below which an artifact routes to `unknown`.
    pub threshold: f64,
    /// Candidate values the model picks among, derived from active rules' targets
    /// and signal types, including the reserved `other`. Sorted and deduplicated.
    pub options: Vec<crate::facet::ConceptualType>,
    /// Deterministic signals, which win over the model.
    pub signals: Vec<CompiledSignal>,
}

/// The effective classification plan for a path: which namespaces to classify
/// (only those an enabled rule needs), and which type each enabled rule targets.
pub struct FacetPlan {
    namespaces: BTreeMap<String, NamespacePlan>,
    requires: BTreeMap<String, crate::facet::ConceptualType>,
}

impl FacetPlan {
    /// Restrict classification to namespaces required by the selected rules.
    #[must_use]
    pub fn for_rules(mut self, ids: &[&str]) -> Self {
        self.requires.retain(|id, _| ids.contains(&id.as_str()));
        self.namespaces.retain(|namespace, _| {
            self.requires
                .values()
                .any(|required| required.namespace() == namespace)
        });
        self
    }

    /// Classifier plans keyed by namespace, in namespace order.
    #[must_use]
    pub fn namespaces(&self) -> &BTreeMap<String, NamespacePlan> {
        &self.namespaces
    }

    /// The type each enabled, type-constrained rule targets, keyed by rule id.
    #[must_use]
    pub fn requires(&self) -> &BTreeMap<String, crate::facet::ConceptualType> {
        &self.requires
    }

    /// Whether any enabled rule constrains a type, so classification is needed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.requires.is_empty()
    }
}

/// The paths that an `exclude` array covers, for discovery or for one override. A
/// pattern that matches a directory covers everything below it, so a walker can
/// skip the directory without reading it. Paths are normalized lexically, and only paths
/// below the configuration directory are ever excluded.
#[derive(Clone, Debug)]
pub struct Exclusions {
    root: PathBuf,
    files: GlobSet,
    /// `files`, plus `dir` for each `dir/` and `dir/**`, which do not match `dir`.
    directories: GlobSet,
}

impl Exclusions {
    fn new(exclude: &[String], root: &Path) -> Result<Self, String> {
        Self::compile(exclude, root).map_err(|error| format!("exclude: {error}"))
    }

    fn compile(exclude: &[String], root: &Path) -> Result<Self, String> {
        let mut files = Vec::new();
        let mut directories = Vec::new();
        for pattern in exclude {
            // `globset` would match a literal `!`, so a negation written for
            // another tool would otherwise do nothing.
            if pattern.starts_with('!') {
                return Err(format!("negated patterns are not supported: {pattern:?}"));
            }
            compile_pattern(pattern)?;
            // These can't match a path, so they would also do nothing.
            if ["//", "/,", "/}"].iter().any(|part| pattern.contains(part)) {
                return Err(format!("invalid directory pattern: {pattern:?}"));
            }
            if let Some(directory) = pattern.strip_suffix('/') {
                let directory = directory.strip_suffix("/**").unwrap_or(directory);
                directories.push(directory.to_owned());
                continue;
            }
            directories.extend(pattern.strip_suffix("/**").map(str::to_owned));
            directories.push(pattern.clone());
            files.push(pattern.clone());
        }
        Ok(Self {
            root: normalized(root)?,
            files: patterns(&files)?,
            directories: patterns(&directories)?,
        })
    }

    fn relative(&self, path: &Path) -> Option<PathBuf> {
        if self.directories.is_empty() {
            return None;
        }
        relative(&self.root, path)
    }

    fn covers(&self, directory: &Path) -> bool {
        directory
            .ancestors()
            .filter(|ancestor| !ancestor.as_os_str().is_empty())
            .any(|ancestor| self.directories.is_match(ancestor))
    }

    /// Whether the patterns cover this absolute file path.
    #[must_use]
    pub fn excludes_file(&self, path: &Path) -> bool {
        self.relative(path).is_some_and(|path| {
            self.files.is_match(&path) || path.parent().is_some_and(|parent| self.covers(parent))
        })
    }

    /// Whether the patterns cover everything below this absolute directory path.
    #[must_use]
    pub fn excludes_directory(&self, path: &Path) -> bool {
        self.relative(path).is_some_and(|path| self.covers(&path))
    }
}

/// Validated configuration with compiled path patterns.
#[derive(Clone)]
pub struct ScopedConfig {
    base: Config,
    root: PathBuf,
    exclusions: Exclusions,
    overrides: Vec<CompiledOverride>,
    registry: Registry,
    plugins: Arc<Plugins>,
    /// The compiled sets of each file-set rule, including disabled rules.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code, reason = "no plugin runs"))]
    file_sets: BTreeMap<String, BTreeMap<String, CompiledSet>>,
}

/// Compile one relative glob with the matcher semantics shared by path-scoped
/// overrides and CLI input discovery: `globset` with literal `/` separators and
/// no backslash escaping, so `*`/`?` do not cross `/` and `**` is required for
/// descendant matching. Empty patterns, a leading `/`, backslashes, and `.` or
/// `..` components are rejected so a pattern cannot depend on or escape the
/// directory it is resolved against. Sharing one compiler keeps discovery globs
/// from drifting from the `overrides` glob syntax users already know.
///
/// # Errors
/// Returns an error for a pattern that violates those rules or that `globset`
/// cannot compile.
pub fn compile_pattern(pattern: &str) -> Result<Glob, String> {
    if pattern.is_empty()
        || pattern.starts_with('/')
        || pattern.contains('\\')
        || pattern.split('/').any(|part| part == ".." || part == ".")
    {
        return Err(format!("invalid relative glob: {pattern:?}"));
    }
    GlobBuilder::new(pattern)
        .literal_separator(true)
        .backslash_escape(false)
        .build()
        .map_err(|error| error.to_string())
}

pub(crate) fn patterns(patterns: &[String]) -> Result<GlobSet, String> {
    let mut builder = GlobSetBuilder::new();
    for pattern in patterns {
        builder.add(compile_pattern(pattern)?);
    }
    builder.build().map_err(|error| error.to_string())
}

fn apply(rules: &mut BTreeMap<String, RuleConfig>, patches: &BTreeMap<String, RuleOverride>) {
    for (id, patch) in patches {
        let rule = rules.entry(id.clone()).or_default();
        rule.unrequested = false;
        if let Some(enabled) = patch.enabled {
            rule.enabled = enabled;
        }
        if let Some(options) = &patch.options {
            rule.options = Some(options.clone());
        }
        if let Some(allow) = patch.allow_inline_suppression {
            rule.allow_inline_suppression = allow;
        }
        if let Some(severity) = patch.severity {
            rule.severity = Some(severity);
        }
        if let Some(threshold) = patch.confidence_threshold {
            rule.confidence_threshold = Some(threshold);
        }
        if let Some(required) = &patch.requires {
            rule.requires = Some(required.clone());
        }
        if let Some(derivations) = &patch.derivations {
            rule.derivations = Some(derivations.clone());
        }
        if let Some(projections) = &patch.projections {
            rule.projections = Some(projections.clone());
        }
    }
}

/// The absolute `path` relative to the normalized `root`, when it's below it. A
/// path that is below it as written keeps that spelling. Any other path can
/// reach the same directory through a symlink. The part after the outermost
/// ancestor that is really the root then keeps its spelling, so that links inside
/// the root match where they stand. Otherwise only the parent directory is
/// resolved, for the same reason.
fn relative(root: &Path, path: &Path) -> Option<PathBuf> {
    let path = normalized(path).ok()?;
    if let Ok(relative) = path.strip_prefix(root) {
        return Some(relative.to_path_buf());
    }
    let root = root.canonicalize().ok()?;
    let is_root = |directory: &&Path| directory.canonicalize().is_ok_and(|real| real == root);
    if let Some(directory) = path.ancestors().skip(1).filter(is_root).last() {
        return path.strip_prefix(directory).ok().map(Path::to_path_buf);
    }
    let directory = path.parent()?.canonicalize().ok()?;
    let file = directory.join(path.file_name()?);
    file.strip_prefix(root).ok().map(Path::to_path_buf)
}

fn normalized(path: &Path) -> Result<PathBuf, String> {
    if !path.is_absolute() {
        return Err("configuration resolution requires absolute paths".into());
    }
    let mut result = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                result.pop();
            }
            other => result.push(other.as_os_str()),
        }
    }
    Ok(result)
}

impl Config {
    /// Read a JSON or, with a `.json5` extension, JSON5 configuration file.
    ///
    /// # Errors
    /// Names the file that can't be read or parsed.
    pub fn read(path: &Path) -> Result<Self, String> {
        let name = |error: String| format!("{}: {error}", path.display());
        let text = std::fs::read_to_string(path).map_err(|error| name(error.to_string()))?;
        let mut config: Self = if path
            .extension()
            .is_some_and(|extension| extension == "json5")
        {
            json5::from_str(&text).map_err(|error| name(error.to_string()))
        } else {
            serde_json::from_str(&text).map_err(|error| name(error.to_string()))
        }?;
        config.source = Some(Arc::new(option_source::Source {
            path: path.to_owned(),
            text,
        }));
        Ok(config)
    }

    /// Extensions that `formats` maps to adapters, for hosts that expand their
    /// inputs before compiling the configuration.
    pub fn format_extensions(&self) -> impl Iterator<Item = &str> {
        self.formats.keys().map(String::as_str)
    }

    /// The manifest of each pinned plugin, below the configuration's `root`.
    pub fn plugin_manifests(&self, root: &Path) -> impl Iterator<Item = PathBuf> {
        self.plugins.iter().map(move |pin| root.join(&pin.manifest))
    }

    /// Whether a `sources` entry, relative to the configuration's `root`, names
    /// `path`.
    #[must_use]
    pub fn names_source(&self, root: &Path, path: &Path) -> bool {
        let Ok(path) = crate::plugins::resolved_path(path) else {
            return false;
        };
        self.sources
            .values()
            .any(|source| crate::plugins::resolved_path(&root.join(source)).as_ref() == Ok(&path))
    }

    /// Compile the discovery exclusions without validating the rules, for hosts
    /// that expand their inputs before selecting rules.
    ///
    /// # Errors
    /// Rejects invalid patterns or a relative configuration directory.
    pub fn exclusions(&self, root: &Path) -> Result<Exclusions, String> {
        Exclusions::new(&self.exclude, root)
    }

    /// Validate every override, even if no input matches, and compile its globs.
    /// Each override must be valid when applied to the base rules alone.
    ///
    /// Pinned manifests are read from `root`; no plugin code runs.
    ///
    /// # Errors
    /// Rejects invalid rules, patterns, or plugins, or a relative configuration
    /// directory.
    pub fn compile(self, registry: &Registry, root: &Path) -> Result<ScopedConfig, String> {
        let config = self.with_defaults(registry);
        config.compile_complete(registry, root)
    }

    fn compile_complete(
        mut self,
        registry: &Registry,
        root: &Path,
    ) -> Result<ScopedConfig, String> {
        let plugins = Plugins::load(&self, root)?;
        self.validate(registry, Some(&plugins), None)?;
        let mut file_sets = BTreeMap::new();
        for (id, settings) in &self.rules {
            let Some(FileSets(sets)) = &settings.sets else {
                continue;
            };
            let sets = sets
                .iter()
                .map(|(name, set)| {
                    CompiledSet::new(plugins.inventory(name, set)?, root)
                        .map(|set| (name.clone(), set))
                        .map_err(|error| format!("{id}: sets.{name}: {error}"))
                })
                .collect::<Result<BTreeMap<_, _>, _>>()?;
            file_sets.insert(id.clone(), sets);
        }
        let mut overrides = Vec::new();
        // Keep patches in the compiled matchers so each effective config copies only the base.
        for (index, entry) in std::mem::take(&mut self.overrides).into_iter().enumerate() {
            let compile = || -> Result<CompiledOverride, String> {
                if entry.files.is_empty() {
                    return Err("files must not be empty".into());
                }
                for (id, patch) in &entry.rules {
                    if plugins.compares_files(id) && !patch.suits_file_sets() {
                        return Err(format!(
                            "{id}: an override of a rule that compares files may set only severity, allow_inline_suppression and \"enabled\": false"
                        ));
                    }
                }
                let mut config = self.clone();
                apply(&mut config.rules, &entry.rules);
                if let Some(selection) = &entry.structured {
                    config.structured = selection.clone();
                }
                config.validate(registry, Some(&plugins), Some(index))?;
                Ok(CompiledOverride {
                    structured: entry.structured,
                    include: patterns(&entry.files)?,
                    exclude: Exclusions::new(&entry.exclude, root)?,
                    files: entry.files,
                    rules: entry.rules,
                })
            };
            overrides.push(compile().map_err(|error| format!("overrides[{index}]: {error}"))?);
        }
        self.source = None;
        Ok(ScopedConfig {
            root: normalized(root)?,
            exclusions: self.exclusions(root)?,
            base: self,
            overrides,
            registry: registry.clone(),
            plugins: Arc::new(plugins),
            file_sets,
        })
    }
}

impl Config {
    /// Derive the classification plan from the enabled, type-constrained rules
    /// (ADR 0026). A namespace is planned only when an enabled rule targets a
    /// type in it (gate on need); its candidate option set is exactly the
    /// concrete types those rules target plus any signal types, plus the reserved
    /// `other`. The option set is never configured directly and never the whole
    /// vocabulary.
    ///
    /// # Errors
    /// Rejects reserved or version-mismatched targets, a signal filed under the
    /// wrong namespace, an out-of-range threshold, or an uncompilable path glob.
    pub fn facet_plan(&self) -> Result<FacetPlan, String> {
        use crate::facet::ConceptualType;
        let mut requires: BTreeMap<String, ConceptualType> = BTreeMap::new();
        for (id, settings) in &self.rules {
            if !settings.enabled {
                continue;
            }
            if let Some(conceptual_type) = &settings.requires {
                if conceptual_type.is_reserved() {
                    return Err(format!(
                        "{id}: requires must not target the reserved type {conceptual_type}"
                    ));
                }
                requires.insert(id.clone(), conceptual_type.clone());
            }
        }
        let mut namespaces: BTreeMap<String, NamespacePlan> = BTreeMap::new();
        for conceptual_type in requires.values() {
            let namespace = conceptual_type.namespace();
            if namespaces.contains_key(namespace) {
                continue;
            }
            let targets: Vec<&ConceptualType> = requires
                .values()
                .filter(|target| target.namespace() == namespace)
                .collect();
            namespaces.insert(
                namespace.to_owned(),
                self.namespace_plan(namespace, &targets)?,
            );
        }
        Ok(FacetPlan {
            namespaces,
            requires,
        })
    }

    /// The deterministic classifier for one declared type, for hosts that assign
    /// project membership by type rather than gating a rule on it (ADR 0050).
    ///
    /// # Errors
    /// Rejects a reserved or wildcard type, an invalid namespace configuration,
    /// and a type no deterministic signal assigns: membership that nothing can
    /// establish would make every check over it pass vacuously.
    pub fn type_classifier(
        &self,
        conceptual_type: &crate::facet::ConceptualType,
    ) -> Result<NamespacePlan, String> {
        if conceptual_type.is_reserved() || conceptual_type.is_wildcard() {
            return Err(format!(
                "{conceptual_type}: a declared record type must be a concrete, unreserved type"
            ));
        }
        let namespace = conceptual_type.namespace();
        let plan = self.namespace_plan(namespace, &[conceptual_type])?;
        if !plan
            .signals
            .iter()
            .any(|signal| &signal.conceptual_type == conceptual_type)
        {
            return Err(format!(
                "facets.{namespace}: no deterministic signal assigns {conceptual_type}"
            ));
        }
        Ok(plan)
    }

    /// Build one namespace's plan whose candidate set includes `targets`.
    fn namespace_plan(
        &self,
        namespace: &str,
        targets: &[&crate::facet::ConceptualType],
    ) -> Result<NamespacePlan, String> {
        use crate::facet::{ConceptualType, OTHER};
        let config = self.facets.get(namespace);
        let version = config.map_or(1, |config| config.version);
        let threshold = config.map_or_else(default_facet_threshold, |config| config.threshold);
        if !(0.0..=1.0).contains(&threshold) {
            return Err(format!(
                "facets.{namespace}: threshold must be between 0.0 and 1.0"
            ));
        }
        // Candidate values, deduplicated by value name and pinned to the
        // namespace version so a stale target cannot widen the option set.
        let mut options: BTreeMap<String, ConceptualType> = BTreeMap::new();
        for target in targets {
            if target.version() != version {
                return Err(format!(
                    "facets.{namespace}: target {target} does not match namespace version {version}"
                ));
            }
            if !target.is_wildcard() {
                options.insert(target.value_name().to_owned(), (*target).clone());
            }
        }
        let mut signals = Vec::new();
        if let Some(config) = config {
            for signal in &config.signals {
                let conceptual_type = &signal.conceptual_type;
                if conceptual_type.namespace() != namespace {
                    return Err(format!(
                        "facets.{namespace}: signal type {conceptual_type} is not in this namespace"
                    ));
                }
                if conceptual_type.version() != version {
                    return Err(format!(
                        "facets.{namespace}: signal type {conceptual_type} does not match namespace version {version}"
                    ));
                }
                options.insert(
                    conceptual_type.value_name().to_owned(),
                    conceptual_type.clone(),
                );
                signals.push(CompiledSignal {
                    conceptual_type: conceptual_type.clone(),
                    front_matter: lowercased(&signal.front_matter),
                    paths: patterns(&signal.paths)?,
                    filenames: lowercased(&signal.filenames),
                });
            }
        }
        options.insert(
            OTHER.to_owned(),
            ConceptualType::value(namespace, OTHER, version),
        );
        Ok(NamespacePlan {
            question: config
                .map(|config| config.question.clone())
                .unwrap_or_default(),
            version,
            threshold,
            options: options.into_values().collect(),
            signals,
        })
    }

    /// Reject a type-constrained rule whose required type no deterministic signal
    /// and no enabled classifier can emit (ADR 0026): a ruleset that can never run
    /// is a skipped capability, reported loud, never a silent pass (internal/183).
    fn validate_facets(&self) -> Result<(), String> {
        let plan = self.facet_plan()?;
        for (id, required) in plan.requires() {
            let emittable = plan
                .namespaces()
                .get(required.namespace())
                .is_some_and(|plan| {
                    plan.signals
                        .iter()
                        .any(|signal| required.satisfied_by(&signal.conceptual_type))
                        || (!plan.question.trim().is_empty()
                            && plan
                                .options
                                .iter()
                                .any(|value| required.satisfied_by(value)))
                });
            if !emittable {
                return Err(format!(
                    "{id}: requires {required}, but no deterministic signal or classifier can emit it"
                ));
            }
        }
        Ok(())
    }
}

fn lowercased(values: &[String]) -> Vec<String> {
    values.iter().map(|value| value.to_lowercase()).collect()
}

impl ScopedConfig {
    /// The effective classification plan for an input path (ADR 0026): the
    /// namespaces to classify and the type each enabled rule targets, after path
    /// overrides. `None` resolves the base configuration.
    ///
    /// # Errors
    /// Rejects relative paths and an invalid facet configuration.
    pub fn facet_plan(&self, path: Option<&Path>) -> Result<FacetPlan, String> {
        self.effective(path)?.facet_plan()
    }

    /// The base configuration's deterministic classifier for one declared type.
    ///
    /// # Errors
    /// See [`Config::type_classifier`].
    pub fn type_classifier(
        &self,
        conceptual_type: &crate::facet::ConceptualType,
    ) -> Result<NamespacePlan, String> {
        self.base.type_classifier(conceptual_type)
    }

    /// The directory that relative path globs resolve against.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The files and directories that discovery skips.
    #[must_use]
    pub const fn exclusions(&self) -> &Exclusions {
        &self.exclusions
    }

    /// [`Config::format_extensions`] of the base configuration.
    pub fn format_extensions(&self) -> impl Iterator<Item = &str> {
        self.base.format_extensions()
    }

    /// The format `check` reads a file as: the named one, or the one its
    /// extension selects. A `formats` entry takes precedence over the bundled
    /// reader for its extension. Standard input has no `path`, and reads as
    /// Markdown.
    ///
    /// # Errors
    /// Reports a name that is neither a format nor a `formats` extension.
    pub fn format(
        &self,
        named: Option<&str>,
        path: Option<&Path>,
    ) -> Result<crate::formats::Format, String> {
        let extension = named
            .or_else(|| path?.extension()?.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        // A format's name selects the same reader as its extension.
        let alias = named
            .and_then(crate::formats::Format::from_name)
            .and_then(|format| format.extensions().first().copied());
        let Some((index, extension)) =
            std::iter::once(extension.as_str())
                .chain(alias)
                .find_map(|name| {
                    let index = self.base.formats.keys().position(|key| key == name)?;
                    Some((index, name))
                })
        else {
            return crate::formats::Format::select(named, path);
        };
        let adapter = self.plugins.adapter(&self.base.formats[extension].id)?;
        Ok(crate::formats::Format::Configured(
            crate::formats::FormatId {
                index,
                comments: adapter
                    .provides
                    .iter()
                    .any(|capability| capability == "omnicaliber/code-comments@1"),
            },
        ))
    }

    /// Whether `check` reads a file through a `formats` adapter.
    #[must_use]
    pub fn uses_format_adapter(&self, named: Option<&str>, path: Option<&Path>) -> bool {
        matches!(
            self.format(named, path),
            Ok(crate::formats::Format::Configured(_))
        )
    }

    /// The configured extractors, resolved against the configuration directory.
    /// `programs` says whether this host runs programs the configuration names.
    ///
    /// # Errors
    /// Rejects an invalid `extractors` entry.
    pub fn extractors(
        &self,
        programs: crate::extractors::ConfiguredPrograms,
    ) -> Result<crate::extractors::Extractors, String> {
        self.base.extractors.resolve(&self.root, programs)
    }

    /// The configured project inputs, resolved against the configuration
    /// directory.
    #[must_use]
    pub fn project_inputs(&self) -> Option<PathBuf> {
        self.base.project.as_ref().map(|path| self.root.join(path))
    }

    /// Settings that path overrides can't change.
    pub(crate) const fn base(&self) -> &Config {
        &self.base
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn has_overrides(&self) -> bool {
        !self.overrides.is_empty()
    }

    pub(crate) const fn registry(&self) -> &Registry {
        &self.registry
    }

    pub(crate) const fn plugins(&self) -> &Arc<Plugins> {
        &self.plugins
    }

    /// The enabled rules that compare files, with their sets. `selected` restricts
    /// them, unless it's empty.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn file_set_rules<'a>(
        &'a self,
        selected: &'a [String],
    ) -> impl Iterator<Item = (&'a str, &'a BTreeMap<String, CompiledSet>)> {
        self.file_sets.iter().filter_map(move |(id, sets)| {
            (self.base.enables(id) && (selected.is_empty() || selected.contains(id)))
                .then_some((id.as_str(), sets))
        })
    }

    /// `path` relative to the configuration's directory, when it's below it.
    /// Overrides, exclusions, and type signals all match this path.
    pub(crate) fn relative(&self, path: &Path) -> Option<PathBuf> {
        relative(&self.root, path)
    }

    /// `path` for a worker: relative to the configuration's directory with `/`
    /// separators, or absolute outside it. Symbolic links aren't resolved.
    ///
    /// # Errors
    /// Rejects a relative path, and one that isn't UTF-8.
    pub(crate) fn wire_path(&self, path: &Path) -> Result<String, String> {
        let path = normalized(path)?;
        let named = |path: &Path| {
            path.to_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("{}: workers need a UTF-8 path", path.display()))
        };
        match self.relative(&path) {
            Some(relative) => Ok(relative
                .iter()
                .map(|part| named(Path::new(part)))
                .collect::<Result<Vec<_>, _>>()?
                .join("/")),
            None => named(&path),
        }
    }

    pub(crate) fn effective(&self, path: Option<&Path>) -> Result<Config, String> {
        Ok(self.resolve(&self.matching_overrides(path)?, |_, _, _| {}))
    }

    fn matching_overrides(&self, path: Option<&Path>) -> Result<Vec<usize>, String> {
        let mut matches = Vec::new();
        if let Some(path) = path {
            let path = normalized(path)?;
            if let Some(relative) = self.relative(&path) {
                for (index, entry) in self.overrides.iter().enumerate() {
                    if entry.status(&path, &relative) == OverrideMatch::Applied {
                        matches.push(index);
                    }
                }
            }
        }
        Ok(matches)
    }

    fn resolve(
        &self,
        matches: &[usize],
        mut before_patch: impl FnMut(usize, &Config, &CompiledOverride),
    ) -> Config {
        let mut config = self.base.clone();
        for &index in matches {
            let entry = &self.overrides[index];
            before_patch(index, &config, entry);
            apply(&mut config.rules, &entry.rules);
            if let Some(selection) = &entry.structured {
                config.structured = selection.clone();
            }
        }
        config
    }

    /// Check one built-in rule across a scan. Paths matching the same ordered
    /// overrides share the result of preparing the full configuration, including
    /// any validation error. The returned function requires absolute paths.
    pub fn builtin_enabled<'a>(
        &'a self,
        id: &'a str,
    ) -> impl FnMut(&Path) -> Result<bool, String> + 'a {
        let mut results = BTreeMap::new();
        move |path| {
            let matches = self.matching_overrides(Some(path))?;
            results
                .entry(matches)
                .or_insert_with_key(|key| {
                    self.resolve(key, |_, _, _| {})
                        .prepare(&self.registry, Some(&self.plugins), &[], None)
                        .map(|rules| rules.builtin.iter().any(|rule| rule.id() == id))
                })
                .clone()
        }
    }

    /// Explicit rule options and the index of the override that supplies them.
    /// The base configuration has no index.
    pub fn rule_option_sources<'a>(
        &'a self,
        id: &'a str,
    ) -> impl Iterator<Item = (Option<usize>, &'a serde_json::Value)> {
        let base = self
            .base
            .rules
            .get(id)
            .and_then(|rule| rule.options.as_ref());
        base.map(|options| (None, options)).into_iter().chain(
            self.overrides
                .iter()
                .enumerate()
                .filter_map(move |(index, entry)| {
                    Some((Some(index), entry.rules.get(id)?.options.as_ref()?))
                }),
        )
    }

    /// Whether this source supplies the enabled rule's options for a path.
    ///
    /// # Errors
    /// Rejects relative paths.
    pub fn uses_rule_options(
        &self,
        path: &Path,
        id: &str,
        source: Option<usize>,
    ) -> Result<bool, String> {
        let mut enabled = self.base.rules.get(id).is_none_or(|rule| rule.enabled);
        let mut effective = None;
        for index in self.matching_overrides(Some(path))? {
            if let Some(patch) = self.overrides[index].rules.get(id) {
                enabled = patch.enabled.unwrap_or(enabled);
                if patch.options.is_some() {
                    effective = Some(index);
                }
            }
        }
        Ok(enabled && effective == source)
    }

    /// Explain one rule's configuration without selecting it for execution.
    ///
    /// # Errors
    /// Rejects unknown rules, relative paths and invalid merged settings.
    pub fn explain_rule(&self, path: &Path, id: &str) -> Result<serde_json::Value, String> {
        use serde_json::json;

        let descriptor = self.registry.get(id);
        if descriptor.is_none() && !self.plugins.rule_ids().contains(id) {
            return Err(format!("unknown rule: {id}"));
        }
        let path = normalized(path)?;
        let relative = self.relative(&path);
        let (config, sources) = self.describe_config(Some(&path))?;
        config.validate(&self.registry, Some(&self.plugins), None)?;
        let base = self.base.rules.get(id).filter(|rule| !rule.unrequested);
        let mut overrides = Vec::new();
        for (index, entry) in self.overrides.iter().enumerate() {
            let Some(change) = entry.rules.get(id) else {
                continue;
            };
            let status = relative
                .as_deref()
                .map_or(OverrideMatch::Unmatched, |p| entry.status(&path, p));
            overrides.push(json!({
                "index": index, "files": entry.files, "status": status,
                "enabled": change.enabled, "replaces_options": change.options.is_some()
            }));
        }
        let settings = config.rules.get(id);
        let options = match (descriptor, settings) {
            (_, Some(settings)) if !settings.needs_option_validation() => serde_json::Value::Null,
            (Some(rule), Some(settings)) => rule
                .validate(settings.effective_options().clone())?
                .options()
                .clone(),
            (None, Some(settings)) => settings.effective_options().clone(),
            (_, None) => serde_json::Value::Null,
        };
        let pointer = sources
            .get(id)
            .and_then(|source| source.options_pointer.as_deref());
        let mut option_sources = BTreeMap::new();
        if let (Some(values), Some(settings)) = (options.as_object(), settings) {
            for key in values.keys() {
                let source = pointer.filter(|_| settings.effective_options().get(key).is_some());
                option_sources.insert(key, source.unwrap_or("default"));
            }
        }
        Ok(json!({
            "default_enabled": descriptor.is_some_and(|rule| rule.metadata().on_by_default),
            "base_enabled": base.map(|rule| rule.enabled),
            "overrides": overrides,
            "enabled": config.enables(id),
            "configured": settings.is_some_and(|rule| !rule.unrequested),
            "excluded_from_discovery": self.exclusions.excludes_file(&path),
            "options": options, "option_sources": option_sources,
            "options_pointer": pointer,
        }))
    }

    pub(crate) fn describe_config(
        &self,
        path: Option<&Path>,
    ) -> Result<(Config, BTreeMap<String, crate::describe::RuleOrigin>), String> {
        use crate::describe::RuleOrigin;
        let pointer = |prefix: &str, id: &str| {
            let token = id.replace('~', "~0").replace('/', "~1");
            format!("{prefix}/rules/{token}/options")
        };
        let mut sources = BTreeMap::new();
        for (id, rule) in &self.base.rules {
            let default = self
                .registry
                .get(id)
                .is_some_and(|d| d.metadata().on_by_default);
            sources.insert(
                id.clone(),
                RuleOrigin {
                    origin: if default { "default" } else { "rules" }.into(),
                    options_pointer: (!rule.unrequested && rule.options.is_some())
                        .then(|| pointer("", id)),
                    configured_by: if rule.unrequested {
                        Vec::new()
                    } else {
                        vec!["rules".into()]
                    },
                },
            );
        }
        let config = self.resolve(&self.matching_overrides(path)?, |index, config, entry| {
            let label = format!("overrides[{index}]");
            for (id, patch) in &entry.rules {
                let source = sources.entry(id.clone()).or_insert_with(|| RuleOrigin {
                    origin: label.clone(),
                    configured_by: Vec::new(),
                    options_pointer: None,
                });
                if patch.options.is_some() {
                    source.options_pointer = Some(pointer(&format!("/overrides/{index}"), id));
                }
                if !config.enables(id) {
                    source.origin.clone_from(&label);
                }
                source.configured_by.push(label.clone());
            }
        });
        Ok((config, sources))
    }

    /// Resolve and compile structured selection after path overrides.
    ///
    /// # Errors
    /// Rejects relative paths or invalid selectors.
    pub fn structured(
        &self,
        path: Option<&Path>,
    ) -> Result<crate::artifacts::structured::CompiledSelection, String> {
        self.effective(path)?.structured.compile()
    }

    /// Select effective rules for an absolute input path, or base rules for stdin.
    /// Paths outside the configuration directory receive only base rules.
    /// Paths are normalized lexically; symlinks are not resolved.
    ///
    /// # Errors
    /// Rejects relative paths, invalid merged rules, and disabled or unknown selections.
    pub fn select(&self, path: Option<&Path>, selected: &[String]) -> Result<Selected, String> {
        self.check_file_sets(selected)?;
        self.effective(path)?
            .prepare(&self.registry, Some(&self.plugins), selected, None)
    }

    /// Validate identities even if no input reaches per-path selection.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn check_selected_ids(
        &self,
        selected: &[String],
        allow_disabled_sets: bool,
    ) -> Result<(), String> {
        if !allow_disabled_sets {
            self.check_file_sets(selected)?;
        }
        for id in selected {
            if self.registry.get(id).is_none() && self.plugins.rule(id).is_err() {
                return Err(unselectable(id));
            }
        }
        Ok(())
    }

    fn check_file_sets(&self, selected: &[String]) -> Result<(), String> {
        if let Some(id) = selected
            .iter()
            .find(|id| self.plugins.compares_files(id) && !self.base.enables(id))
        {
            return Err(unselectable(id));
        }
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn plan_selections<'a>(
        &'a self,
        selected: &'a [String],
        only_enabled: bool,
    ) -> impl FnMut(Option<&Path>) -> Result<PathSelection, String> + 'a {
        // Callers collecting disabled rules already validated IDs before planning paths.
        let valid = if only_enabled {
            Ok(())
        } else {
            self.check_file_sets(selected)
        };
        let mut prepared = BTreeMap::new();
        move |path| {
            valid.clone()?;
            let matches = self.matching_overrides(path)?;
            prepared
                .entry(matches)
                .or_insert_with_key(|key| {
                    let config = self.resolve(key, |_, _, _| {});
                    let mut disabled = Vec::new();
                    let rules = config.prepare(
                        &self.registry,
                        Some(&self.plugins),
                        selected,
                        only_enabled.then_some(&mut disabled),
                    )?;
                    if only_enabled {
                        for id in selected {
                            if self.plugins.compares_files(id) && !self.base.enables(id) {
                                disabled.push(RuleId::new(id)?);
                            }
                        }
                    }
                    Ok(PathSelection {
                        rules,
                        fields: config.structured.compile()?.has_fields(),
                        disabled,
                    })
                })
                .clone()
        }
    }

    /// Resolve the effective severity and confidence policy for an input path.
    /// Each configured rule resolves to its override severity or declared default,
    /// and to its override threshold or declared default threshold.
    ///
    /// # Errors
    /// Rejects relative paths.
    pub fn finding_policy(
        &self,
        path: Option<&Path>,
    ) -> Result<crate::finding_management::FindingPolicy, String> {
        Ok(self.effective(path)?.finding_policy(&self.registry))
    }

    /// Project the effective ruleset for an input path for read-only
    /// introspection (the `describe` surface, ADR 0024). Resolves the same
    /// rules [`Self::select`] would run and the same severity and
    /// confidence policy [`Self::finding_policy`] gates on, then
    /// reports them with parameters, documentation, and the blocks-vs-warns
    /// enforcement flag, without reading artifacts, calling a model, or
    /// spending budget. `None` resolves the base rules without overrides.
    ///
    /// # Errors
    /// Rejects relative paths, invalid merged rules, and disabled or unknown
    /// selections, exactly as `select` does.
    pub fn describe(
        &self,
        path: Option<&Path>,
        selected: &[String],
    ) -> Result<Vec<crate::describe::RuleDescription>, String> {
        let (config, mut sources) = self.describe_config(path)?;
        let policy = config.finding_policy(&self.registry);
        self.describe_builtins(path, selected, &policy, &mut sources)
    }

    pub(crate) fn describe_builtins(
        &self,
        path: Option<&Path>,
        selected: &[String],
        policy: &crate::finding_management::FindingPolicy,
        sources: &mut BTreeMap<String, crate::describe::RuleOrigin>,
    ) -> Result<Vec<crate::describe::RuleDescription>, String> {
        let rules = self.select(path, selected)?.builtin;
        let plan = self.facet_plan(path)?;
        Ok(rules
            .iter()
            .map(|rule| {
                let mut description = crate::describe::RuleDescription::new(rule, policy);
                description.source = sources.remove(rule.id());
                if let Some(required) = plan.requires().get(rule.id()) {
                    description.requires = Some(required.to_string());
                }
                description
            })
            .collect())
    }

    /// Project the conceptual-type classification plan for an input path as the
    /// `describe` facet trace (ADR 0026): which namespaces the selected rules
    /// make the classifier fill, the derived option set, the deterministic
    /// signals, and which type activates which rule. Read-only, like
    /// [`Self::describe`]; it reads no artifact and calls no model.
    ///
    /// # Errors
    /// Rejects relative paths, invalid merged rules, and unknown selections.
    pub fn describe_facets(
        &self,
        path: Option<&Path>,
        selected: &[String],
    ) -> Result<Vec<crate::describe::FacetDescription>, String> {
        use crate::describe::{FacetActivation, FacetDescription, FacetSignalDescription};
        let config = self.effective(path)?;
        let plan = config.facet_plan()?;
        // Restrict the trace to the rules the projection would report.
        let in_scope = |id: &str| selected.is_empty() || selected.iter().any(|item| item == id);
        let mut activations: BTreeMap<String, BTreeMap<String, Vec<String>>> = BTreeMap::new();
        for (id, required) in plan.requires() {
            if in_scope(id) {
                activations
                    .entry(required.namespace().to_owned())
                    .or_default()
                    .entry(required.to_string())
                    .or_default()
                    .push(id.clone());
            }
        }
        let mut facets = Vec::new();
        for (namespace, namespace_plan) in plan.namespaces() {
            let Some(by_type) = activations.get(namespace) else {
                continue; // No selected rule targets this namespace.
            };
            let signals = config
                .facets
                .get(namespace)
                .map_or_else(Vec::new, |config| {
                    config
                        .signals
                        .iter()
                        .map(|signal| FacetSignalDescription {
                            conceptual_type: signal.conceptual_type.to_string(),
                            front_matter: signal.front_matter.clone(),
                            paths: signal.paths.clone(),
                            filenames: signal.filenames.clone(),
                        })
                        .collect()
                });
            facets.push(FacetDescription {
                namespace: namespace.clone(),
                version: namespace_plan.version,
                model_classified: !namespace_plan.question.trim().is_empty(),
                threshold: namespace_plan.threshold,
                options: namespace_plan
                    .options
                    .iter()
                    .map(|option| option.value_name().to_owned())
                    .collect(),
                signals,
                activates: by_type
                    .iter()
                    .map(|(conceptual_type, rules)| FacetActivation {
                        conceptual_type: conceptual_type.clone(),
                        rules: rules.clone(),
                    })
                    .collect(),
            });
        }
        Ok(facets)
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn planned_selections_keep_overrides_and_per_file_changes_separate() -> Result<(), String> {
    let config: Config = serde_json::from_str(
        r#"{
        "rules": {"omnicaliber/suppression-reason": {}},
        "overrides": [
            {"files": ["docs/**"], "structured": {"fields": ["$.title"]}, "rules": {}},
            {"files": ["**/*.md"], "rules": {"omnicaliber/suppression-reason": {"enabled": false}}}
        ]
    }"#,
    )
    .map_err(|error| error.to_string())?;
    let root = std::env::current_dir().map_err(|error| error.to_string())?;
    let config = config.compile(crate::test_registry(), &root)?;
    let mut select = config.plan_selections(&[], false);
    for file in ["docs/a.json", "docs/a.md", "b.json", "docs/b.json"] {
        let path = root.join(file);
        let PathSelection {
            mut rules, fields, ..
        } = select(Some(&path))?;
        assert_eq!(rules.ids(), config.select(Some(&path), &[])?.ids());
        assert_eq!(fields, config.structured(Some(&path))?.has_fields());
        rules.builtin.clear();
    }
    Ok(())
}
