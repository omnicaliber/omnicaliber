//! Engine-owned suppression finalization definition.
mod generated_registry;
mod unused_suppression;

/// Definitions whose lifecycle belongs to engine finalization.
#[must_use]
pub fn suite() -> Vec<crate::rule_definition::Descriptor> {
    generated_registry::suite()
}

/// Build the engine-owned suppression finalizer.
///
/// # Errors
/// Rejects an unavailable execution stage.
pub fn unused_suppression() -> Result<crate::rules::Rule, String> {
    crate::rule_definition::configure_typed::<unused_suppression::Definition>(
        unused_suppression::Options {},
    )
}
