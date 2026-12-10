//! Built-in rule definitions and their data contracts. Runners live in `execution`.
pub mod catalog;
mod check_result;
pub mod citation_integrity;
pub mod collection;
pub use check_result::CheckResult;

pub mod record;
pub mod references;

mod definitions;
pub use crate::execution::Finding;
pub use crate::rule_definition::ConfiguredRule as Rule;
pub use definitions::{suite, unused_suppression};

/// Smallest independent judgment supported by the incremental runner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Locality {
    /// An occurrence and its declared source context, after parsing eligibility.
    Occurrence,
    /// Any document change can affect the result.
    #[default]
    Document,
}

/// Canonical identities of the configured selection.
#[must_use]
pub fn rule_ids(rules: &[Rule]) -> Vec<&str> {
    rules.iter().map(Rule::id).collect()
}
