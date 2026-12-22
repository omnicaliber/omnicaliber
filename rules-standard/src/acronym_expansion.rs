//! Definition and evaluation for `omnicaliber/acronym-expansion`.
//!
//! An acronym's expansion ("Static Analysis Results Interchange Format
//! (SARIF)") must precede its first bare use and appear at most once. The
//! document's eligible prose is one complete trace, so both are Dwyer ordering
//! patterns from [`omnicaliber_core::ordering`].
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::{Arc, LazyLock};

use omnicaliber_core::artifacts::prose::{Occurrence, ProseView};
use omnicaliber_core::artifacts::text::ProseArtifact;
use omnicaliber_core::execution::rule_executor::PreparedProse;
use omnicaliber_core::execution::{Finding, RelatedLocation};
use omnicaliber_core::finding_management::suppressions::Suppressions;
use omnicaliber_core::ordering::{Check, Observation, Proposition, Subject, Trace, Violation};
use omnicaliber_core::rule_definition::{Metadata, ProseCheck, RuleDefinition};
use omnicaliber_core::rule_id::RuleId;
use omnicaliber_core::rules::CheckResult;

const RULE: &str = "omnicaliber/acronym-expansion";

/// Up to six words, then the acronym in parentheses, optionally plural.
static EXPANSION: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"(?:\b[\w-]+ ){1,6}(\(([A-Z]{2,})s?\))")
        .unwrap_or_else(|error| panic!("invalid expansion pattern: {error}"))
});
/// The reverse form: the acronym, then a long form of two to six words in
/// parentheses, as in "SARIF (Static Analysis Results Interchange Format)".
static REVERSE: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"\b(([A-Z]{2,})s?) \(([A-Za-z])[\w-]*(?: [\w-]+){1,5}\)")
        .unwrap_or_else(|error| panic!("invalid reverse expansion pattern: {error}"))
});
/// Two or more capitals as a whole word, optionally plural.
static ACRONYM: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"\b([A-Z]{2,})s?\b")
        .unwrap_or_else(|error| panic!("invalid acronym pattern: {error}"))
});

/// Acronyms that need no expansion in this scope.
#[derive(Clone, Default, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {
    /// Acronyms readers know without an expansion, such as `API` or `URL`.
    /// Each entry is two or more ASCII capital letters. Their bare uses are not
    /// checked; a repeated expansion still is.
    #[serde(default)]
    #[schemars(inner(regex(pattern = r"^[A-Z]{2,}$")))]
    pub known: Vec<String>,
}

struct AcronymExpansion {
    known: BTreeSet<String>,
}

impl AcronymExpansion {
    /// Classify acronym occurrences in prose order. Spans are prose-view ranges.
    /// An expansion is anchored at its acronym, not the long form, so only that
    /// acronym is exempt from the bare-use check; capitals elsewhere in the long
    /// form are still checked.
    fn observe(&self, text: &str) -> Vec<Observation> {
        let expansion = Proposition::new("acronym.expansion");
        let bare = Proposition::new("acronym.bare-use");
        let mut observations = Vec::new();
        let mut covered = BTreeSet::new();
        for found in EXPANSION.captures_iter(text) {
            if let (Some(parenthesized), Some(short)) = (found.get(1), found.get(2)) {
                covered.insert(short.start());
                observations.push(Observation::subject(
                    expansion.clone(),
                    Subject::new(short.as_str()),
                    parenthesized.range(),
                ));
            }
        }
        for found in REVERSE.captures_iter(text) {
            // The long form must start with the acronym's first letter, so a
            // remark such as "API (see below)" is not an expansion.
            if let (Some(word), Some(short), Some(initial)) =
                (found.get(1), found.get(2), found.get(3))
                && short.as_str().get(..1) == Some(initial.as_str().to_ascii_uppercase().as_str())
                && !covered.contains(&word.start())
            {
                covered.insert(word.start());
                observations.push(Observation::subject(
                    expansion.clone(),
                    Subject::new(short.as_str()),
                    word.range(),
                ));
            }
        }
        for found in ACRONYM.captures_iter(text) {
            if let (Some(whole), Some(short)) = (found.get(0), found.get(1))
                && !self.known.contains(short.as_str())
                && !covered.contains(&whole.start())
                // GitHub alert markers such as `[!WARNING]` are not acronyms.
                && !text[..whole.start()].ends_with("[!")
            {
                observations.push(Observation::subject(
                    bare.clone(),
                    Subject::new(short.as_str()),
                    whole.range(),
                ));
            }
        }
        observations.sort_by_key(|observation| observation.span.start);
        observations
    }

    fn check(
        &self,
        document: &dyn ProseArtifact,
        prose: &ProseView,
        suppressions: &Suppressions,
    ) -> CheckResult {
        let observations = self.observe(prose.text());
        // The prose view holds all of the document's eligible prose, so a missing
        // expansion is definite rather than possibly out of scope. Comment bodies
        // are separate documents, so the rule does not support them.
        let trace = Trace::ordered(observations).complete(true);
        let expanded: BTreeSet<_> = trace
            .observations()
            .iter()
            .filter(|observation| observation.proposition.as_str() == "acronym.expansion")
            .filter_map(|observation| observation.subject.as_ref().map(Subject::as_str))
            .collect();
        let before = Check::precedence(
            Proposition::new("acronym.expansion"),
            Proposition::new("acronym.bare-use"),
        )
        .evaluate(&trace);
        let once =
            Check::bounded_existence(Proposition::new("acronym.expansion"), 1).evaluate(&trace);

        let mut result = CheckResult::default();
        if !before.inconclusive.is_empty() || !once.inconclusive.is_empty() {
            result
                .errors
                .push("acronym ordering was inconclusive over a complete prose trace".into());
        }
        for (subject, spans) in group(&before.violations) {
            let message = if expanded.contains(subject.as_str()) {
                format!(
                    "{subject} is used before its expansion. Spell it out at the first use, as in \"Long Form ({subject})\"."
                )
            } else {
                format!(
                    "{subject} is never expanded. Spell it out at the first use, as in \"Long Form ({subject})\", or list it in the known option."
                )
            };
            push(
                &mut result,
                document,
                prose,
                suppressions,
                ("expand-before-use", message),
                &spans,
            );
        }
        for (subject, spans) in group(&once.violations) {
            push(
                &mut result,
                document,
                prose,
                suppressions,
                (
                    "expand-once",
                    format!(
                        "{subject} is expanded again. Use the acronym alone after its first expansion."
                    ),
                ),
                &spans,
            );
        }
        result
    }
}

/// Group violations by acronym, keeping prose order within each group.
fn group(violations: &[Violation]) -> BTreeMap<String, Vec<Range<usize>>> {
    let mut groups: BTreeMap<String, Vec<Range<usize>>> = BTreeMap::new();
    for violation in violations {
        if let (Some(subject), Some(span)) = (&violation.subject, &violation.span) {
            groups
                .entry(subject.as_str().to_owned())
                .or_default()
                .push(span.clone());
        }
    }
    for spans in groups.values_mut() {
        spans.sort_by_key(|span| span.start);
    }
    groups
}

/// Report one finding per acronym at its first unsuppressed occurrence. The
/// other occurrences, and any further source fragments of the first, become
/// related locations so they stay visible. A span that cannot be mapped is an
/// error that leaves the other findings intact.
fn push(
    result: &mut CheckResult,
    document: &dyn ProseArtifact,
    prose: &ProseView,
    suppressions: &Suppressions,
    (finding_code, message): (&'static str, String),
    spans: &[Range<usize>],
) {
    let mut sources = Vec::new();
    for span in spans {
        match prose.occurrence(span.clone()) {
            Ok(occurrence) => {
                if !suppressions.suppressed(document, RULE, occurrence.spans[0].start) {
                    sources.push(occurrence.spans);
                }
            }
            Err(error) => result.errors.push(error.to_string().into()),
        }
    }
    let Some((first, rest)) = sources.split_first() else {
        return;
    };
    let related = first[1..]
        .iter()
        .chain(rest.iter().flatten())
        .cloned()
        .map(RelatedLocation::SameArtifact)
        .collect();
    result.findings.push(Finding {
        rule_id: RuleId::from_static(RULE),
        finding_code: Some(finding_code.into()),
        reference_type: None,
        structured: None,
        message,
        span: first[0].clone(),
        related,
        frequency: None,
        confidence: None,
        fix: None,
    });
}

impl ProseCheck for AcronymExpansion {
    fn evaluate(
        &self,
        document: &dyn ProseArtifact,
        prose: &ProseView,
        _occurrences: &[Occurrence],
        suppressions: &Suppressions,
    ) -> CheckResult {
        self.check(document, prose, suppressions)
    }
}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    const GUIDANCE: Option<&'static str> = Some(
        "On first use, write the full term followed by the acronym in parentheses unless it is listed in known. Expand each acronym at most once.",
    );
    type Options = Options;
    type Prepared = PreparedProse;
    fn metadata() -> Metadata {
        Metadata {
            id: RuleId::from_static(RULE),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "An acronym is used before its expansion, is never expanded, or is expanded more than once.",
                rationale: "A reader who meets an unexplained acronym must guess or search for its meaning. A second expansion suggests the first was missed or the passage was copied.",
                fix: "Write the long form followed by the acronym in parentheses at its first use, and use the acronym alone afterward. List acronyms that need no expansion in the known option.",
                limitations: &[omnicaliber_core::rules::catalog::MARKDOWN_PROSE_LIMITATION],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::Prose,
            services: omnicaliber_core::rule_services::RuleServices::NONE,
            fix_safety: None,
            severity: omnicaliber_core::severity::Severity::Warning,
            locality: omnicaliber_core::rules::Locality::Document,
            confidence_threshold: None,
            supports_confidence_threshold: false,
            available_in_browser: true,
            supports_comment_bodies: false,
            on_by_default: false,
            semantics: "1".into(),
        }
    }

    fn validate(options: &mut Self::Options) -> Result<(), String> {
        if let Some(invalid) = options
            .known
            .iter()
            .find(|known| known.len() < 2 || !known.bytes().all(|byte| byte.is_ascii_uppercase()))
        {
            return Err(format!(
                "known acronym {invalid:?} must be two or more ASCII capital letters"
            ));
        }
        Ok(())
    }
    fn prepare(options: Self::Options) -> Result<Self::Prepared, String> {
        Ok(PreparedProse(Arc::new(AcronymExpansion {
            known: options.known.into_iter().collect(),
        })))
    }
}

/// Build this rule from typed settings using its registered validator.
///
/// # Errors
/// Rejects invalid settings or an unavailable execution stage.
pub fn build() -> Result<omnicaliber_core::rules::Rule, String> {
    omnicaliber_core::rule_definition::configure_typed::<Definition>(Options::default())
}
