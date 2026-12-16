//! Code-written record predicates and source-backed diagnostics.
use crate::rules::CheckResult;
use crate::{
    artifacts::structured::{Cell, Record},
    execution::{Finding, RelatedLocation},
};

/// Trusted native rule over one identified record. Compile selectors in the rule's constructor.
pub trait RecordCheck: Send + Sync {
    /// Stable rule identifier for failure attribution.
    fn id(&self) -> &'static str;
    /// Retain proven findings and evaluation failures in the same report.
    /// Authors choose independent boundaries with `CheckResult::evaluate` or explicit
    /// control flow. Failed prerequisites must stop dependent conclusions.
    fn check(&self, record: &Record<'_>) -> CheckResult;
}

/// Build a relational finding without losing either operand's field address.
/// All cells must come from the same input snapshot.
#[must_use]
pub fn finding(
    id: crate::rule_id::RuleId,
    message: impl Into<String>,
    primary: &Cell<'_>,
    related: &[&Cell<'_>],
) -> Finding {
    Finding {
        rule_id: id,
        finding_code: None,
        reference_type: None,
        structured: Some(primary.address().clone()),
        message: message.into(),
        span: primary.span(),
        related: related
            .iter()
            .map(|cell| RelatedLocation::Structured {
                span: cell.span(),
                address: cell.address().clone(),
            })
            .collect(),
        frequency: None,
        confidence: None,
        fix: None,
    }
}
