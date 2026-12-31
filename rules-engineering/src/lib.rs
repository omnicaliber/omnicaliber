//! Software engineering rules for decisions, tasks and synchronized source.
pub mod evaluation;
mod generated_registry;
mod member_names;
mod name_sets;
mod stale_adr_reference;
mod sync;
mod sync_consistency;
mod todo_date;
mod todo_issue;
mod todo_world_claim;
mod valid_adr_replacement;
mod version_pins;
mod workflow_pins;
pub use name_sets::{ComparisonPlan, comparison_paths};
pub use stale_adr_reference::build as stale_adr_reference;
pub use sync::build as sync;
pub use sync_consistency::build as sync_consistency;
pub use todo_date::build as todo_date;
pub use todo_issue::build as todo_issue;
pub use todo_world_claim::build as todo_world_claim;
pub use valid_adr_replacement::build as valid_adr_replacement;

/// Compose this package's target-neutral definitions.
#[must_use]
pub fn suite() -> Vec<omnicaliber_core::rule_definition::Descriptor> {
    generated_registry::suite()
}
