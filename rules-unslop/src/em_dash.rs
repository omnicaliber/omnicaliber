//! Em-dash rules: a per-occurrence ban and a document-wide frequency limit.
use omnicaliber_core::artifacts::prose::{Occurrence, ProseError, ProseView};
use omnicaliber_core::artifacts::text::ProseArtifact;
use omnicaliber_core::execution::Finding;
use omnicaliber_core::finding_management::suppressions::Suppressions;
use omnicaliber_core::registry::OccurrencePolicy;
use omnicaliber_core::{
    execution::rule_executor::PreparedProse,
    rule_definition::{Metadata, ProseCheck, RuleDefinition},
    rules::CheckResult,
};
use regex::Regex;
use std::sync::Arc;
use std::sync::LazyLock;

static EM_DASH_POLICY: OccurrencePolicy = OccurrencePolicy::new(
    "omnicaliber/em-dash-occurrences-v1",
    "—",
    |document, occurrence| !numeric_range(document.source(), &occurrence.spans[0]),
    |document, occurrence| dependency(document.source(), &occurrence.spans[0]),
);

/// Report each eligible em dash in prose.
pub(crate) struct NoEmDash;

impl NoEmDash {
    fn check(
        document: &dyn ProseArtifact,
        _prose: &ProseView,
        occurrences: &[Occurrence],
        suppressions: &Suppressions,
    ) -> Vec<Finding> {
        occurrences
            .iter()
            .filter(|occurrence| {
                !suppressions.suppressed(
                    document,
                    "omnicaliber/no-em-dash",
                    occurrence.spans[0].start,
                )
            })
            .map(|occurrence| Finding {
                rule_id: omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/no-em-dash"),
                finding_code: None,
                reference_type: None,
                structured: None,
                message: "Avoid em dashes in prose; use a comma, colon, or parentheses.".into(),
                span: occurrence.spans[0].clone(),
                related: Vec::new(),
                frequency: None,
                confidence: None,
                fix: None,
            })
            .collect()
    }
}

/// Report a document whose eligible em-dash rate exceeds the configured policy.
pub(crate) struct EmDashFrequency;

impl CompiledEmDashFrequency {
    fn check(
        &self,
        document: &dyn ProseArtifact,
        prose: &ProseView,
        occurrences: &[Occurrence],
        suppressions: &Suppressions,
    ) -> Result<Vec<Finding>, ProseError> {
        let policy = &self.policy;
        let result = prose.frequency(
            occurrences
                .iter()
                .filter(|item| {
                    !suppressions.suppressed(
                        document,
                        "omnicaliber/em-dash-frequency",
                        item.spans[0].start,
                    )
                })
                .map(|item| item.text.clone()),
            *policy,
        )?;
        Ok(if result.exceeded {
            vec![Finding {
                rule_id: omnicaliber_core::rule_id::RuleId::from_static(
                    "omnicaliber/em-dash-frequency",
                ),
                finding_code: None,
                reference_type: None,
                structured: None,
                message: format!(
                    "Found {} em dashes in {} words: {} per {} words, above the configured limit of {}.",
                    result.occurrences.len(),
                    result.words,
                    result.rate,
                    policy.per(),
                    policy.maximum()
                ),
                span: result.occurrences[0].spans[0].clone(),
                related: Vec::new(),
                frequency: Some(result),
                confidence: None,
                fix: None,
            }]
        } else {
            Vec::new()
        })
    }
}

static DECIMAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\p{Decimal_Number}$")
        .unwrap_or_else(|error| panic!("invalid decimal digit pattern: {error}"))
});

fn horizontal_space(value: char) -> bool {
    matches!(
        value,
        '\t' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}'
    )
}

fn decimal(value: Option<char>) -> bool {
    value.is_some_and(|value| DECIMAL.is_match(value.encode_utf8(&mut [0; 4])))
}

fn numeric_range(source: &str, span: &std::ops::Range<usize>) -> bool {
    decimal(
        source[..span.start]
            .trim_end_matches(horizontal_space)
            .chars()
            .next_back(),
    ) && decimal(
        source[span.end..]
            .trim_start_matches(horizontal_space)
            .chars()
            .next(),
    )
}

// Include horizontal whitespace and the first other scalar on each side. The
// context has no fixed byte limit: a numeric range may contain arbitrary spaces.
fn dependency(source: &str, span: &std::ops::Range<usize>) -> std::ops::Range<usize> {
    let left = source[..span.start].trim_end_matches(horizontal_space);
    let start = left
        .char_indices()
        .next_back()
        .map_or(0, |(offset, _)| offset);
    let right = source[span.end..].trim_start_matches(horizontal_space);
    let end = source.len() - right.len() + right.chars().next().map_or(0, char::len_utf8);
    start..end
}

struct CompiledEmDashFrequency {
    policy: omnicaliber_core::artifacts::markdown::FrequencyPolicy,
}
#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct FrequencyOptions {
    #[schemars(range(min = 0))]
    max_per_1000_words: f64,
    #[serde(skip)]
    compiled: Option<omnicaliber_core::artifacts::markdown::FrequencyPolicy>,
}

impl ProseCheck for NoEmDash {
    fn occurrence_policy(&self) -> Option<&'static OccurrencePolicy> {
        Some(&EM_DASH_POLICY)
    }
    fn evaluate(
        &self,
        document: &dyn ProseArtifact,
        prose: &ProseView,
        occurrences: &[Occurrence],
        suppressions: &Suppressions,
    ) -> CheckResult {
        CheckResult {
            findings: Self::check(document, prose, occurrences, suppressions),
            ..Default::default()
        }
    }
}

impl ProseCheck for CompiledEmDashFrequency {
    fn occurrence_policy(&self) -> Option<&'static OccurrencePolicy> {
        Some(&EM_DASH_POLICY)
    }
    fn evaluate(
        &self,
        document: &dyn ProseArtifact,
        prose: &ProseView,
        occurrences: &[Occurrence],
        suppressions: &Suppressions,
    ) -> CheckResult {
        crate::result(self.check(document, prose, occurrences, suppressions))
    }
}

omnicaliber_core::rule_definition!(NoEmDash);
impl RuleDefinition for NoEmDash {
    const STABLE: bool = true;
    const GUIDANCE: Option<&'static str> = Some("Avoid em dashes in prose.");
    type Options = crate::EmptyOptions;
    type Prepared = PreparedProse;
    fn occurrence_policy() -> Option<&'static OccurrencePolicy> {
        Some(&EM_DASH_POLICY)
    }
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/no-em-dash"),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "An em dash appears in prose. Numeric ranges such as '10-20' are exempt.",
                rationale: "The em dash is a common AI-writing tell and a house-style choice many teams ban; the rule name alone does not convey that intent.",
                fix: "Replace the em dash with a hyphen, comma, parentheses, or a reworded sentence.",
                limitations: &[omnicaliber_core::rules::catalog::MARKDOWN_PROSE_LIMITATION],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::Prose,
            services: omnicaliber_core::rule_services::RuleServices::NONE,
            fix_safety: None,
            severity: omnicaliber_core::severity::Severity::Warning,
            locality: omnicaliber_core::rules::Locality::Occurrence,
            confidence_threshold: None,
            supports_confidence_threshold: false,
            available_in_browser: true,
            supports_comment_bodies: true,
            on_by_default: false,
            semantics: "1".into(),
        }
    }
    fn validate(_options: &mut Self::Options) -> Result<(), String> {
        Ok(())
    }
    fn prepare(_options: Self::Options) -> Result<Self::Prepared, String> {
        Ok(PreparedProse(Arc::new(Self)))
    }
}

omnicaliber_core::rule_definition!(EmDashFrequency);
impl RuleDefinition for EmDashFrequency {
    const STABLE: bool = true;
    const GUIDANCE: Option<&'static str> =
        Some("Use at most {number:max_per_1000_words} em dashes per 1,000 prose words.");
    type Options = FrequencyOptions;
    type Prepared = PreparedProse;
    fn occurrence_policy() -> Option<&'static OccurrencePolicy> {
        Some(&EM_DASH_POLICY)
    }
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/em-dash-frequency"),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "Em dashes exceed the configured rate per 1,000 prose words. One finding per document.",
                rationale: "An occasional em dash may be fine while a high density signals machine-generated or over-punctuated prose.",
                fix: "Reduce em-dash usage below the configured rate, or raise the limit if the density is intended.",
                limitations: &[omnicaliber_core::rules::catalog::MARKDOWN_PROSE_LIMITATION],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::Prose,
            services: omnicaliber_core::rule_services::RuleServices::NONE,
            fix_safety: None,
            severity: omnicaliber_core::severity::Severity::Info,
            locality: omnicaliber_core::rules::Locality::Document,
            confidence_threshold: None,
            supports_confidence_threshold: false,
            available_in_browser: true,
            supports_comment_bodies: true,
            on_by_default: false,
            semantics: "1".into(),
        }
    }
    fn validate(options: &mut Self::Options) -> Result<(), String> {
        options.compiled = Some(
            omnicaliber_core::artifacts::markdown::FrequencyPolicy::new(
                1000.0,
                options.max_per_1000_words,
            )
            .map_err(|error| format!("max_per_1000_words: {error}"))?,
        );
        Ok(())
    }
    fn prepare(options: Self::Options) -> Result<Self::Prepared, String> {
        Ok(PreparedProse(Arc::new(CompiledEmDashFrequency {
            policy: options
                .compiled
                .ok_or("frequency options were not validated")?,
        })))
    }
}

/// Build the occurrence-level em-dash rule.
///
/// # Errors
/// Rejects an unavailable execution stage.
pub fn no_em_dash() -> Result<omnicaliber_core::rules::Rule, String> {
    omnicaliber_core::rule_definition::configure_typed::<NoEmDash>(crate::EmptyOptions {})
}

/// Build an em-dash frequency policy per 1,000 eligible words.
///
/// # Errors
/// Rejects non-finite or negative limits.
pub fn em_dash_frequency(maximum: f64) -> Result<omnicaliber_core::rules::Rule, String> {
    omnicaliber_core::rule_definition::configure_typed::<EmDashFrequency>(FrequencyOptions {
        max_per_1000_words: maximum,
        compiled: None,
    })
}
