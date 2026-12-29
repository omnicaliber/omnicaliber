//! Exact sentence repetition, with both passages retained as evidence.
use std::{collections::HashMap, sync::LazyLock};

use omnicaliber_core::artifacts::prose::{Occurrence, ProseError, ProseView};
use omnicaliber_core::artifacts::text::ProseArtifact;
use omnicaliber_core::execution::{
    Finding, RelatedLocation,
    fix::{Edit, Fix, FixSafety},
};
use omnicaliber_core::finding_management::suppressions::Suppressions;
use omnicaliber_core::{
    execution::rule_executor::PreparedProse,
    rule_definition::{Metadata, ProseCheck, RuleDefinition},
    rules::CheckResult,
};
use std::sync::Arc;

/// Report a sentence of at least eight words that repeats an earlier one verbatim.
pub(crate) struct RepeatedSentence;

impl RepeatedSentence {
    fn check(
        document: &dyn ProseArtifact,
        prose: &ProseView,
        _occurrences: &[Occurrence],
        suppressions: &Suppressions,
    ) -> Result<Vec<Finding>, ProseError> {
        static SENTENCES: LazyLock<regex::Regex> = LazyLock::new(|| {
            regex::Regex::new(r"[^.!?]+[.!?]")
                .unwrap_or_else(|error| panic!("invalid sentence pattern: {error}"))
        });
        let mut seen: HashMap<String, Vec<std::ops::Range<usize>>> = HashMap::new();
        let mut findings = Vec::new();
        let sentences = prose.blocks().flat_map(|block| {
            let offset = block.start;
            SENTENCES
                .find_iter(&prose.text()[block])
                .map(move |sentence| (offset, sentence))
        });
        for (offset, sentence) in sentences {
            let text = sentence.as_str().trim();
            if text.split_whitespace().count() < 8 {
                continue;
            }
            let start = offset + sentence.start() + sentence.as_str().len()
                - sentence.as_str().trim_start().len();
            let occurrence = prose.occurrence(start..start + text.len())?;
            if suppressions.suppressed(
                document,
                "omnicaliber/repeated-sentence",
                occurrence.spans[0].start,
            ) {
                continue;
            }
            let key = text
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase();
            if let Some(first) = seen.get(&key) {
                // Deleting the later copy removes a verbatim duplicate, so no
                // information is lost. But automatically deleting prose is the
                // surprising bulk change Ruff and RuboCop had to walk back
                // (research/automatic-fixes-and-remediation.md), so the fix is
                // `unsafe`: applied only on explicit opt-in, never by default.
                //
                // Emit a fix only when the copy is a single span whose source bytes
                // are exactly the matched sentence. That excludes a copy split across
                // markup (several spans) and a coarse segment, such as a YAML
                // block scalar or CSV cell whose one span covers the whole field, not
                // the match, and must never be auto-edited (structured/csv.rs). For
                // those the finding still reports, just without a fix.
                let fix = match occurrence.spans.as_slice() {
                    [span] if document.source().get(span.clone()) == Some(text) => Some(Fix {
                        safety: FixSafety::Unsafe,
                        edits: vec![Edit {
                            span: span.clone(),
                            replacement: String::new(),
                        }],
                    }),
                    _ => None,
                };
                let mut related = occurrence.spans[1..].to_vec();
                related.extend_from_slice(first);
                findings.push(Finding {
                    rule_id: omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/repeated-sentence"),
                    finding_code: None,
                    reference_type: None,
                    structured: None,
                    message: "This sentence repeats an earlier sentence. Review whether the repetition is needed.".into(),
                    span: occurrence.spans[0].clone(),
                    related: related.into_iter().map(RelatedLocation::SameArtifact).collect(),
                    frequency: None,
                    confidence: None,
                    fix,
                });
            } else {
                seen.insert(key, occurrence.spans);
            }
        }
        Ok(findings)
    }
}

impl ProseCheck for RepeatedSentence {
    fn evaluate(
        &self,
        document: &dyn ProseArtifact,
        prose: &ProseView,
        occurrences: &[Occurrence],
        suppressions: &Suppressions,
    ) -> CheckResult {
        crate::result(Self::check(document, prose, occurrences, suppressions))
    }
}

omnicaliber_core::rule_definition!(RepeatedSentence);
impl RuleDefinition for RepeatedSentence {
    const STABLE: bool = true;
    const GUIDANCE: Option<&'static str> =
        Some("Avoid repeating a sentence of eight or more words verbatim.");
    type Options = crate::EmptyOptions;
    type Prepared = PreparedProse;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/repeated-sentence"),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "A sentence of at least eight words repeats an earlier sentence verbatim.",
                rationale: "Verbatim repetition is usually an editing or generation artifact that wastes the reader's time.",
                fix: "Remove or reword the duplicate sentence.",
                limitations: &[omnicaliber_core::rules::catalog::MARKDOWN_PROSE_LIMITATION],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::Prose,
            services: omnicaliber_core::rule_services::RuleServices::NONE,
            fix_safety: Some(omnicaliber_core::execution::fix::FixSafety::Unsafe),
            severity: omnicaliber_core::severity::Severity::Warning,
            locality: omnicaliber_core::rules::Locality::Document,
            confidence_threshold: None,
            supports_confidence_threshold: false,
            available_in_browser: true,
            supports_comment_bodies: true,
            on_by_default: false,
            semantics: "2".into(),
        }
    }
    fn validate(_options: &mut Self::Options) -> Result<(), String> {
        Ok(())
    }
    fn prepare(_options: Self::Options) -> Result<Self::Prepared, String> {
        Ok(PreparedProse(Arc::new(Self)))
    }
}

/// Build the exact repeated-sentence rule.
///
/// # Errors
/// Rejects an unavailable execution stage.
pub fn repeated_sentence() -> Result<omnicaliber_core::rules::Rule, String> {
    omnicaliber_core::rule_definition::configure_typed::<RepeatedSentence>(crate::EmptyOptions {})
}
