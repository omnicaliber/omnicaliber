//! Literal placeholder detection over mapped prose.
use omnicaliber_core::{
    artifacts::text::ProseArtifact, execution::rule_executor::PreparedProse,
    finding_management::suppressions::Suppressions, rule_definition::ProseCheck,
    rules::CheckResult,
};
use std::sync::Arc;
struct Placeholder;
impl ProseCheck for Placeholder {
    fn evaluate(
        &self,
        document: &dyn ProseArtifact,
        prose: &omnicaliber_core::artifacts::prose::ProseView,
        _: &[omnicaliber_core::artifacts::prose::Occurrence],
        suppressions: &Suppressions,
    ) -> CheckResult {
        static PATTERN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(r"\{\{[^{}]+\}\}|\*\|[^|*]+\|\*|%[A-Za-z0-9_]+%")
                .unwrap_or_else(|error| panic!("invalid placeholder pattern: {error}"))
        });
        let mut result = CheckResult::default();
        for found in PATTERN.find_iter(prose.text()) {
            match prose.occurrence(found.range()) {
                Ok(occurrence) => {
                    let span = occurrence.spans[0].clone();
                    if !suppressions.suppressed(
                        document,
                        "omnicaliber/prose-placeholder",
                        span.start,
                    ) {
                        result.findings.push(omnicaliber_core::execution::Finding {
                            rule_id: omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/prose-placeholder"), finding_code: None, reference_type: None, structured: None,
                            message: "Unresolved placeholder token in prose; a templating or personalization step was skipped.".into(),
                            span, related: Vec::new(), frequency: None, confidence: None, fix: None,
                        });
                    }
                }
                Err(error) => result.errors.push(error.to_string().into()),
            }
        }
        result
    }
}

/// Prepare literal placeholder detection.
#[must_use]
pub fn placeholder() -> PreparedProse {
    PreparedProse(Arc::new(Placeholder))
}
