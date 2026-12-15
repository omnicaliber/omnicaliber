//! Definitions of the engine's own rules, which check its suppression directives.
mod generated_registry;
mod suppression_reason;
mod unused_suppression;

/// Definitions of the rules that belong to the engine.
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
