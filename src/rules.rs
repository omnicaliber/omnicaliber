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

/// Which file contents can change a rule's result (ADR 0059).
///
/// Locality covers files only. A model, a URL, an issue tracker, or the clock
/// can also change a result, so locality alone never permits reuse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Locality {
    /// An occurrence and its declared source context, after parsing eligibility.
    Occurrence,
    /// Any change to the checked file can affect the result. No other file can.
    Document,
    /// A change to another file can affect the result, even when the checked
    /// file is unchanged.
    Project,
}

impl Locality {
    /// Stable machine-readable token used by introspection surfaces.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Occurrence => "occurrence",
            Self::Document => "document",
            Self::Project => "project",
        }
    }
}

/// Canonical identities of the configured selection.
#[must_use]
pub fn rule_ids(rules: &[Rule]) -> Vec<&str> {
    rules.iter().map(Rule::id).collect()
}
