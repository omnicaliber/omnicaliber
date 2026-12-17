//! Effective-ruleset projection for agents: what runs against a path, resolved.
//!
//! `describe` is the read-only inverse of `check`. Where `check` resolves the
//! rules for a path and then evaluates them, `describe` resolves the same rules
//! through the same path (`ScopedConfig::describe` reuses `select` and
//! `finding_policy`) and reports them without reading artifacts, calling a
//! model, or spending budget. Because the projection runs the enforcement
//! resolver rather than a parallel description, agent guidance built from it
//! cannot drift from what is enforced (ADR 0024, internal/179).
//!
//! Every value is *effective*: severity is post-override, the confidence
//! threshold includes a rule's declared default, and parameters are pulled off
//! the compiled [`Rule`] the run would use. `blocks` is the
//! enforcement dimension an agent needs (whether a reported finding fails the
//! run), mirroring the Sentinel advisory/mandatory distinction from the survey.
use serde::Serialize;

use crate::finding_management::FindingPolicy;
use crate::rule_services::RuleService;
use crate::rules::Rule;
use crate::severity::Severity;

/// Current `describe` JSON document version. A field rename or type change is
/// breaking and bumps this, governed like the findings document (ADR 0032, 0024).
pub const VERSION: u32 = 4;

/// The effective ruleset for one or more paths, as a versioned document.
#[derive(Debug, Serialize)]
pub struct Description {
    /// Document schema version; see [`VERSION`].
    pub version: u32,
    /// Settings that apply to every file.
    pub settings: RunSettings,
    /// One entry per requested path, in request order.
    pub files: Vec<FileDescription>,
}

/// Settings that apply to every file of a run, and the pinned plugins.
#[derive(Debug, Serialize)]
pub struct RunSettings {
    /// The adapter that reads each custom extension.
    pub formats: serde_json::Value,
    /// The adapter that supplies each code capability.
    pub adapters: serde_json::Value,
    /// Named files that rules can read beside the checked one.
    pub sources: serde_json::Value,
    /// The plugin reporter that renders a run, or null.
    pub reporter: serde_json::Value,
    /// Memory limit for worker inputs, in MiB.
    pub source_memory_mib: u32,
    /// Each plugin's manifest and time limit.
    pub plugins: Vec<serde_json::Value>,
}

impl Description {
    /// Wrap per-path projections in the versioned envelope.
    #[must_use]
    pub fn new(settings: RunSettings, files: Vec<FileDescription>) -> Self {
        Self {
            version: VERSION,
            settings,
            files,
        }
    }
}

/// The rules that would run against one path, resolved after overrides.
#[derive(Debug, Serialize)]
pub struct FileDescription {
    /// The requested path as given, or `null` for the repository default set
    /// (no path supplied), which resolves the base rules without overrides.
    pub path: Option<String>,
    /// Effective rules for this path, in selection order.
    pub rules: Vec<RuleDescription>,
    /// Conceptual-type classification plan for this path (ADR 0026): which
    /// namespaces would be classified, how, and which type activates which
    /// rule. Empty when no selected rule targets a conceptual type.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub facets: Vec<FacetDescription>,
}

/// One conceptual-type namespace's routing, as `describe` reports it: the
/// derived candidate set, the deterministic signals that win over the model, the
/// score gate, and which type activates which rule. This is the `rule explain`
/// trace for facet routing: a front-matter `type:` or path rule visibly wins
/// over a model guess (ADR 0026).
#[derive(Debug, Serialize)]
pub struct FacetDescription {
    /// The facet namespace, e.g. `genre` or `chart`.
    pub namespace: String,
    /// Vocabulary version pinned for this namespace.
    pub version: u32,
    /// Whether the model classifies the remainder (a `Choice` is configured), or
    /// the namespace is deterministic-only.
    pub model_classified: bool,
    /// Calibrated-score gate below which an artifact routes to `unknown`.
    pub threshold: f64,
    /// Candidate values the classifier picks among, derived from the active
    /// rules' targets and signal types, including the reserved `other`.
    pub options: Vec<String>,
    /// Deterministic signals that set a type for free and override the model.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub signals: Vec<FacetSignalDescription>,
    /// Which conceptual type activates which rules, in type then rule order.
    pub activates: Vec<FacetActivation>,
}

/// A deterministic classification signal as reported by `describe`.
#[derive(Debug, Serialize)]
pub struct FacetSignalDescription {
    /// The conceptual type a match sets.
    #[serde(rename = "type")]
    pub conceptual_type: String,
    /// Front-matter `type:` values that set it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub front_matter: Vec<String>,
    /// Path globs that set it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    /// Filenames that set it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub filenames: Vec<String>,
}

/// Which rules a conceptual type activates, for the `describe` facet trace.
#[derive(Debug, Serialize)]
pub struct FacetActivation {
    /// The conceptual type.
    #[serde(rename = "type")]
    pub conceptual_type: String,
    /// Rule ids that run when an artifact carries this type.
    pub rules: Vec<String>,
}

/// The plugin that supplies a worker rule.
#[derive(Debug, Serialize)]
pub struct PluginDescription {
    /// Plugin identifier, the scope of its rule IDs.
    pub id: String,
    /// Version that the configuration pins.
    pub version: String,
}

/// How a selected rule became active for this path.
#[derive(Debug, Serialize)]
pub struct RuleOrigin {
    /// The default set or the configuration entry that last enabled the rule.
    pub origin: String,
    /// Every explicit entry for the rule in application order.
    pub configured_by: Vec<String>,
    /// JSON Pointer to the last complete options assignment in the configuration.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options_pointer: Option<String>,
}

/// One rule as it would run against a path: identity, effective enforcement,
/// resolved parameters, and the documentation an agent reads to comply. Worker
/// rules name their plugin, and have no analysis or documentation.
#[derive(Debug, Serialize)]
pub struct RuleDescription {
    /// Stable rule identifier used in configuration, findings, and `--rule`.
    pub id: String,
    /// Available when projected from a scoped configuration.
    #[serde(flatten)]
    pub source: Option<RuleOrigin>,
    /// Effective severity after any configuration override: "error",
    /// "warning", or "info".
    pub severity: String,
    /// Whether a reported finding from this rule fails the run. True exactly
    /// when the effective severity is "error"; a low-confidence finding (see
    /// `confidence_threshold`) never gates regardless.
    pub blocks: bool,
    /// Whether comments may suppress findings from this rule.
    pub allow_inline_suppression: bool,
    /// Artifact analysis a built-in rule needs, e.g. "prose", "html", "pdf".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub analysis: Option<String>,
    /// Which file contents can change the rule's result: "occurrence" (one
    /// match and its surrounding text), "document" (the checked file), or
    /// "project" (other files too). Worker rules are always "project", because
    /// a worker can open any file.
    pub locality: String,
    /// Every host service the rule uses, such as `decision-model`. A host that
    /// lacks one of them can't run the rule.
    pub services: Vec<RuleService>,
    /// Effective minimum confidence below which a finding is hidden and never
    /// gates. Present only for rules that carry one (the visual checks, whose
    /// declared default is 0.8), resolved after any override.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confidence_threshold: Option<f64>,
    /// Conceptual type this rule targets, when it is type-constrained (ADR 0026).
    /// Present only when the rule runs solely on artifacts the classifier labels
    /// with a matching type; the facet trace shows how that type is set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requires: Option<String>,
    /// Derivations the rule is restricted to, when configured; the rule then
    /// runs on every route built from them instead of its default route.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub derivations: Option<Vec<String>>,
    /// Resolved parameter values for the rules that take them; omitted fields
    /// are not configurable for this rule.
    pub options: serde_json::Value,
    /// The plugin that supplies a worker rule; absent for built-in rules.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plugin: Option<PluginDescription>,
    /// Configured selectors for a worker rule's inputs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub projections: Option<serde_json::Value>,
    /// The configured files of each set, for a worker rule that compares files.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sets: Option<serde_json::Value>,
    /// Why the host can't run this rule. The rule fails if it's selected.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unavailable: Option<String>,
    /// Whether the author supplied a template, even if expansion failed.
    #[serde(skip)]
    pub has_guidance_template: bool,
    /// Author instruction expanded against the effective settings.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guidance: Option<String>,
    /// What triggers a finding from this rule.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// Why a finding from this rule matters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rationale: Option<String>,
    /// How to address a finding from this rule.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
    /// Deliberate omissions and input assumptions; omitted when the rule
    /// declares none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub limitations: Vec<String>,
}

impl RuleDescription {
    /// Project one effective rule against the resolved finding policy for its
    /// path. Severity and the confidence threshold come from the same policy
    /// `check` gates on, so the description matches enforcement exactly.
    #[must_use]
    pub fn new(rule: &Rule, policy: &FindingPolicy) -> Self {
        let builtin = rule.metadata();
        let id = builtin.id();
        let severity = policy.severity(id);
        let docs = builtin.docs();
        Self {
            id: id.to_owned(),
            source: None,
            severity: severity.id().to_owned(),
            blocks: severity == Severity::Error,
            allow_inline_suppression: rule.allow_inline_suppression,
            analysis: Some(builtin.analysis().id().to_owned()),
            locality: builtin.locality().id().to_owned(),
            services: builtin.services().iter().collect(),
            confidence_threshold: policy.confidence_threshold(id),
            requires: None,
            derivations: rule
                .derivations()
                .map(|names| names.iter().map(|&name| name.to_owned()).collect()),
            options: rule.options().clone(),
            plugin: None,
            projections: None,
            sets: None,
            unavailable: None,
            has_guidance_template: rule.descriptor().guidance.is_some(),
            guidance: guidance(rule.descriptor().guidance, rule.options()),
            summary: Some(docs.summary.to_owned()),
            rationale: Some(docs.rationale.to_owned()),
            fix: Some(docs.fix.to_owned()),
            limitations: docs
                .limitations
                .iter()
                .map(|&text| text.to_owned())
                .collect(),
        }
    }
}

/// Fail closed on missing or mistyped slots. Never stringify arbitrary JSON.
pub(crate) fn guidance(template: Option<&str>, options: &serde_json::Value) -> Option<String> {
    let mut rest = template?.trim();
    if rest.is_empty()
        || rest
            .chars()
            .any(|c| c.is_control() || matches!(c, '[' | ']' | '<' | '>' | '\u{2028}' | '\u{2029}'))
    {
        return None;
    }
    let mut text = String::new();
    while let Some((prefix, tail)) = rest.split_once('{') {
        if prefix.contains('}') {
            return None;
        }
        text.push_str(prefix);
        let (slot, suffix) = tail.split_once('}')?;
        if slot.contains('{') {
            return None;
        }
        let (kind, key) = slot.split_once(':')?;
        let value = options.get(key)?;
        match kind {
            "number" => text.push_str(&value.as_number()?.to_string()),
            "bool" => text.push_str(if value.as_bool()? { "true" } else { "false" }),
            _ => return None,
        }
        rest = suffix;
    }
    text.push_str(rest);
    (!rest.contains('}')).then_some(text)
}
