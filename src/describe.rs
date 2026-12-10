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
use crate::rules::Rule;
use crate::severity::Severity;

/// Current `describe` JSON document version. A field rename or type change is
/// breaking and bumps this, governed like the findings document (ADR 0032, 0024).
pub const VERSION: u32 = 2;

/// The effective ruleset for one or more paths, as a versioned document.
#[derive(Debug, Serialize)]
pub struct Description {
    /// Document schema version; see [`VERSION`].
    pub version: u32,
    /// One entry per requested path, in request order.
    pub files: Vec<FileDescription>,
}

impl Description {
    /// Wrap per-path projections in the versioned envelope.
    #[must_use]
    pub fn new(files: Vec<FileDescription>) -> Self {
        Self {
            version: VERSION,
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
/// score gate, and which type activates which rule. This is the `--explain`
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

/// One rule as it would run against a path: identity, effective enforcement,
/// resolved parameters, and the documentation an agent reads to comply.
#[derive(Debug, Serialize)]
pub struct RuleDescription {
    /// Stable rule identifier used in configuration, findings, and `--rule`.
    pub id: String,
    /// Effective severity after any configuration override: "error",
    /// "warning", or "info".
    pub severity: String,
    /// Whether a reported finding from this rule fails the run. True exactly
    /// when the effective severity is "error"; a low-confidence finding (see
    /// `confidence_threshold`) never gates regardless.
    pub blocks: bool,
    /// Artifact analysis this rule needs, e.g. "prose", "html", "pdf".
    pub analysis: String,
    /// Whether the rule needs a remote model; such rules run only on surfaces
    /// started with a budget.
    pub requires_remote_model: bool,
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
    /// Resolved parameter values for the rules that take them; omitted fields
    /// are not configurable for this rule.
    pub options: serde_json::Value,
    /// What triggers a finding from this rule.
    pub summary: String,
    /// Why a finding from this rule matters.
    pub rationale: String,
    /// How to address a finding from this rule.
    pub fix: String,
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
            severity: severity.id().to_owned(),
            blocks: severity == Severity::Error,
            analysis: builtin.analysis().id().to_owned(),
            requires_remote_model: builtin.needs_decision_model(),
            confidence_threshold: policy.confidence_threshold(id),
            requires: None,
            options: rule.options().clone(),
            summary: docs.summary.to_owned(),
            rationale: docs.rationale.to_owned(),
            fix: docs.fix.to_owned(),
        }
    }
}
