//! Specialized rules for project conventions.
mod documentation;
mod documentation_decision_model;
pub mod evaluation;
mod generated_registry;
pub use documentation::build as documentation;
pub use documentation_decision_model::build as documentation_decision_model;

/// Compose this package's target-neutral definitions.
#[must_use]
pub fn suite() -> Vec<omnicaliber_core::rule_definition::Descriptor> {
    generated_registry::suite()
}
