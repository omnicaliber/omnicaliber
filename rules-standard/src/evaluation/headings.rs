//! Heading-increment policy over complete, format-independent facts.
use std::collections::HashMap;

use omnicaliber_core::artifacts::headings::{
    Heading, HeadingArtifact, HeadingFacts, HeadingLocation,
};

/// A skipped increase with both original heading witnesses.
#[derive(Debug)]
pub struct HeadingIncrement<'a> {
    /// Previous heading within this scope, including a previously invalid heading.
    pub previous: &'a Heading,
    /// Heading whose level skips at least one rank.
    pub current: &'a Heading,
}

/// Compare consecutive headings within each scope. The first rank is unrestricted.
/// Same levels and decreases are allowed; every heading updates its scope's rank.
#[must_use]
pub fn evaluate(facts: &HeadingFacts) -> Vec<HeadingIncrement<'_>> {
    let mut previous: HashMap<&str, &Heading> = HashMap::new();
    let mut findings = Vec::new();
    for current in facts.headings() {
        if let Some(previous) = previous.insert(&current.scope, current)
            && current.level.get().saturating_sub(previous.level.get()) > 1
        {
            findings.push(HeadingIncrement { previous, current });
        }
    }
    findings
}

pub(crate) fn lint(
    artifact: &dyn HeadingArtifact,
    source: &dyn omnicaliber_core::artifacts::text::TextSource,
    suppressions: &omnicaliber_core::finding_management::suppressions::Suppressions,
) -> Result<Vec<omnicaliber_core::execution::Finding>, omnicaliber_core::artifacts::prose::ProseError>
{
    use omnicaliber_core::{artifacts::prose::ProseError, execution::Finding};
    let facts = artifact
        .heading_facts()
        .map_err(|_| ProseError("heading extraction is unsupported or incomplete".into()))?;
    let mut findings = Vec::new();
    for finding in evaluate(&facts) {
        let (HeadingLocation::Text(span), HeadingLocation::Text(related)) =
            (&finding.current.location, &finding.previous.location)
        else {
            return Err(ProseError(
                "text heading runner requires original text evidence".into(),
            ));
        };
        if !suppressions.suppressed(source, "omnicaliber/heading-increment", span.start) {
            findings.push(Finding {
                rule_id: omnicaliber_core::rule_id::RuleId::from_static(
                    "omnicaliber/heading-increment",
                ),
                finding_code: None,
                reference_type: None,
                structured: None,
                message: format!(
                    "Heading level increases from {} to {}; increase by at most one.",
                    finding.previous.level, finding.current.level
                ),
                span: span.clone(),
                related: vec![omnicaliber_core::execution::RelatedLocation::SameArtifact(
                    related.clone(),
                )],
                frequency: None,
                confidence: None,
                fix: None,
            });
        }
    }
    Ok(findings)
}
