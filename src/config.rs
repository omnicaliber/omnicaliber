//! JSON/JSON5 rule configuration and path-scoped selection.
pub(crate) mod plugins;

use std::{
    collections::BTreeMap,
    path::{Component, Path, PathBuf},
};

use globset::{Glob, GlobBuilder, GlobSet, GlobSetBuilder};

use serde::Deserialize;

use crate::{rule_definition::Registry, rules::Rule};

/// Common policy and rule-owned options. Omitted `enabled` means true.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleConfig {
    /// Whether this rule participates in a run.
    #[serde(default = "enabled")]
    pub enabled: bool,
    /// Rule-owned settings, validated by its registered typed factory.
    #[serde(default = "empty_options")]
    pub options: serde_json::Value,
    /// Override the rule's default severity.
    pub severity: Option<crate::severity::Severity>,
    /// Override a supported reporting confidence threshold.
    pub confidence_threshold: Option<f64>,
    /// Conceptual type required before evaluation.
    #[serde(default)]
    pub requires: Option<crate::facet::ConceptualType>,
}

fn empty_options() -> serde_json::Value {
    serde_json::json!({})
}

impl Default for RuleConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            options: empty_options(),
            severity: None,
            confidence_threshold: None,
            requires: None,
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

/// A complete rule configuration; omitted rules are disabled.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Field and record selection for structured inputs.
    #[serde(default)]
    pub structured: crate::artifacts::structured::Selection,
    /// Ordered path-scoped patches to the base rules.
    #[serde(default)]
    pub overrides: Vec<OverrideConfig>,
    /// Settings keyed by stable rule ID.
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
            structured: crate::artifacts::structured::Selection::default(),
            overrides: Vec::new(),
            decisions: crate::decisions::ProviderConfig::default(),
            parallel: parallel_defaults(),
            facets: BTreeMap::new(),
            rules: BTreeMap::from([
                ("omnicaliber/no-em-dash".into(), RuleConfig::default()),
                (
                    "omnicaliber/unused-suppression".into(),
                    RuleConfig::default(),
                ),
            ]),
        }
    }
}

impl Config {
    /// Resolve effective reporting policy from the same assembled definitions as execution.
    #[must_use]
    pub fn finding_policy(&self, registry: &Registry) -> crate::finding_management::FindingPolicy {
        let mut severities = BTreeMap::new();
        let mut thresholds = BTreeMap::new();
        for (id, settings) in &self.rules {
            let Some(descriptor) = registry.get(id) else {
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

    fn validate(&self, registry: &Registry) -> Result<(), String> {
        self.structured.compile()?;
        for (id, settings) in &self.rules {
            let descriptor = registry
                .get(id)
                .ok_or_else(|| format!("unknown rule: {id}"))?;
            registry.validate(id, settings.options.clone())?;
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

    /// Validate all entries before preparing selected, enabled rules.
    ///
    /// # Errors
    /// Rejects invalid options, unavailable execution, and unknown or disabled selections.
    pub fn select(&self, registry: &Registry, selected: &[String]) -> Result<Vec<Rule>, String> {
        self.validate(registry)?;
        for id in selected {
            if !self.rules.get(id).is_some_and(|settings| settings.enabled) {
                return Err(format!(
                    "selected rule is unknown, disabled, or unconfigured: {id}"
                ));
            }
        }
        self.rules
            .iter()
            .filter(|(id, settings)| {
                settings.enabled && (selected.is_empty() || selected.contains(id))
            })
            .map(|(id, settings)| registry.configure(id, settings.options.clone()))
            .collect()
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
    /// Replace effective severity.
    pub severity: Option<crate::severity::Severity>,
    /// Replace effective confidence filtering.
    pub confidence_threshold: Option<f64>,
    /// Replace the conceptual-type requirement; omitted or null inherits it.
    pub requires: Option<crate::facet::ConceptualType>,
}

/// One ordered override selected relative to the configuration directory.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OverrideConfig {
    /// Replace all structured selection settings for matching files.
    pub structured: Option<crate::artifacts::structured::Selection>,
    /// Nonempty list of include globs.
    pub files: Vec<String>,
    /// Globs that exclude files from this override only.
    #[serde(default)]
    pub excluded_files: Vec<String>,
    /// Option patches keyed by rule ID.
    pub rules: BTreeMap<String, RuleOverride>,
}

struct CompiledOverride {
    structured: Option<crate::artifacts::structured::Selection>,
    include: GlobSet,
    exclude: GlobSet,
    rules: BTreeMap<String, RuleOverride>,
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

/// Validated configuration with compiled path patterns.
pub struct ScopedConfig {
    base: Config,
    root: PathBuf,
    overrides: Vec<CompiledOverride>,
    registry: Registry,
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

fn patterns(patterns: &[String]) -> Result<GlobSet, String> {
    let mut builder = GlobSetBuilder::new();
    for pattern in patterns {
        builder.add(compile_pattern(pattern)?);
    }
    builder.build().map_err(|error| error.to_string())
}

fn apply(rules: &mut BTreeMap<String, RuleConfig>, patches: &BTreeMap<String, RuleOverride>) {
    for (id, patch) in patches {
        let rule = rules.entry(id.clone()).or_default();
        if let Some(enabled) = patch.enabled {
            rule.enabled = enabled;
        }
        if let Some(options) = &patch.options {
            rule.options.clone_from(options);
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
    }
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
    /// Validate every override, even if no input matches, and compile its globs.
    /// Each override must be valid when applied to the base rules alone.
    ///
    /// # Errors
    /// Rejects invalid rules, patterns, or a relative configuration directory.
    pub fn compile(self, registry: &Registry, root: &Path) -> Result<ScopedConfig, String> {
        self.validate(registry)?;
        let mut overrides = Vec::new();
        for (index, entry) in self.overrides.iter().enumerate() {
            let compile = || -> Result<CompiledOverride, String> {
                if entry.files.is_empty() {
                    return Err("files must not be empty".into());
                }
                let mut config = self.clone();
                apply(&mut config.rules, &entry.rules);
                if let Some(selection) = &entry.structured {
                    config.structured = selection.clone();
                }
                config.validate(registry)?;
                Ok(CompiledOverride {
                    structured: entry.structured.clone(),
                    include: patterns(&entry.files)?,
                    exclude: patterns(&entry.excluded_files)?,
                    rules: entry.rules.clone(),
                })
            };
            overrides.push(compile().map_err(|error| format!("overrides[{index}]: {error}"))?);
        }
        Ok(ScopedConfig {
            root: normalized(root)?,
            base: self,
            overrides,
            registry: registry.clone(),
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
        use crate::facet::{ConceptualType, OTHER};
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
            for target in requires.values().filter(|t| t.namespace() == namespace) {
                if target.version() != version {
                    return Err(format!(
                        "facets.{namespace}: target {target} does not match namespace version {version}"
                    ));
                }
                if !target.is_wildcard() {
                    options.insert(target.value_name().to_owned(), target.clone());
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
            namespaces.insert(
                namespace.to_owned(),
                NamespacePlan {
                    question: config
                        .map(|config| config.question.clone())
                        .unwrap_or_default(),
                    version,
                    threshold,
                    options: options.into_values().collect(),
                    signals,
                },
            );
        }
        Ok(FacetPlan {
            namespaces,
            requires,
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

    fn effective(&self, path: Option<&Path>) -> Result<Config, String> {
        let mut config = self.base.clone();
        if let Some(path) = path {
            let path = normalized(path)?;
            if let Ok(relative) = path.strip_prefix(&self.root) {
                for entry in &self.overrides {
                    if entry.include.is_match(relative) && !entry.exclude.is_match(relative) {
                        apply(&mut config.rules, &entry.rules);
                        if let Some(selection) = &entry.structured {
                            config.structured = selection.clone();
                        }
                    }
                }
            }
        }
        Ok(config)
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
    pub fn select(&self, path: Option<&Path>, selected: &[String]) -> Result<Vec<Rule>, String> {
        let config = self.effective(path)?;
        config.select(&self.registry, selected)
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
        let rules = self.select(path, selected)?;
        let policy = self.finding_policy(path)?;
        let plan = self.facet_plan(path)?;
        Ok(rules
            .iter()
            .map(|rule| {
                let mut description = crate::describe::RuleDescription::new(rule, &policy);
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
