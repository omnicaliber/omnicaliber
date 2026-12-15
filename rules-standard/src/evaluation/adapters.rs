//! Typed adapters for deterministic content rules.
use omnicaliber_core::{
    execution::rule_executor::{
        PreparedCollection, PreparedEmail, PreparedEmailAddresses, PreparedHeadings, PreparedHtml,
        PreparedMarkdown, PreparedPdf, PreparedRecord, PreparedSvg, mapped,
    },
    rules::CheckResult,
};
use std::sync::Arc;
/// Prepare the heading evaluator independently of a rule identity switch.
#[must_use]
pub fn headings() -> PreparedHeadings {
    PreparedHeadings(Arc::new(|artifact, source, suppressions| {
        mapped(super::headings::lint(artifact, source, suppressions))
    }))
}

/// Prepare the email address policy.
pub(crate) fn email_addresses(
    policy: super::email_address_policy::Policy,
) -> PreparedEmailAddresses {
    PreparedEmailAddresses(Arc::new(move |facts, source, suppressions| CheckResult {
        findings: policy.check(facts, source, suppressions),
        ..CheckResult::default()
    }))
}

/// Prepare a Markdown metadata schema evaluator.
#[must_use]
pub fn front_matter(schema: super::front_matter::JsonSchema) -> PreparedMarkdown {
    PreparedMarkdown(Arc::new(move |document, suppressions| {
        mapped(schema.check(document, suppressions))
    }))
}

/// Prepare a structured schema evaluator.
#[must_use]
pub fn schema(schema: super::front_matter::JsonSchema) -> PreparedRecord {
    PreparedRecord(Arc::new(move |record| {
        let mut findings = schema.validate(record);
        for finding in &mut findings {
            let field = finding
                .structured
                .as_ref()
                .map_or_else(String::new, |value| value.field_pointer.clone());
            finding.structured = Some(record.address(field, false));
        }
        CheckResult {
            findings,
            ..CheckResult::default()
        }
    }))
}

/// Prepare a numeric bound comparison.
#[must_use]
pub fn numeric(fields: super::record::OrderedFields) -> PreparedRecord {
    PreparedRecord(Arc::new(move |record| fields.numeric(record)))
}

/// Prepare a date interval comparison.
#[must_use]
pub fn dates(fields: super::record::OrderedFields) -> PreparedRecord {
    PreparedRecord(Arc::new(move |record| fields.dates(record)))
}

/// Prepare a population-wide uniqueness check.
#[must_use]
pub fn unique(check: super::collection::UniqueValues) -> PreparedCollection {
    use omnicaliber_core::rules::collection::CollectionCheck;
    PreparedCollection(Arc::new(move |records| check.check(records)))
}

/// Prepare one HTML policy.
#[must_use]
pub fn html(policy: super::html::HtmlRule) -> PreparedHtml {
    PreparedHtml(Arc::new(move |document, suppressions| {
        policy.check(document, suppressions)
    }))
}

/// Prepare one email policy.
#[must_use]
pub fn email(policy: super::email::EmailRule) -> PreparedEmail {
    PreparedEmail(Arc::new(move |document, suppressions| {
        policy.check(document, suppressions)
    }))
}

/// Prepare one PDF policy and its prerequisite analysis.
#[must_use]
pub fn pdf(policy: super::pdf::PdfRule) -> PreparedPdf {
    PreparedPdf {
        capability: policy.capability(),
        check: Arc::new(move |document| policy.check(document)),
    }
}

/// Prepare an SVG view-box check.
#[must_use]
pub fn svg_viewbox() -> PreparedSvg {
    PreparedSvg(Arc::new(super::svg::viewbox))
}

/// Prepare an SVG aspect-ratio check.
#[must_use]
pub fn svg_aspect_ratio() -> PreparedSvg {
    PreparedSvg(Arc::new(super::svg::aspect_ratio))
}

/// Prepare an SVG identity-uniqueness check.
#[must_use]
pub fn svg_unique_ids() -> PreparedSvg {
    PreparedSvg(Arc::new(super::svg::unique_ids))
}
