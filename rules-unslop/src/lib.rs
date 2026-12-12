//! First-party prose definitions, options, documentation, and prepared evaluators.
mod em_dash;
mod generated_registry;
mod preferred_terms;
mod repeated_sentence;
mod unslop;

pub use em_dash::{em_dash_frequency, no_em_dash};
pub use preferred_terms::PreferredTermsOptions;
pub use repeated_sentence::repeated_sentence;
pub use unslop::build as unslop_jev;

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct EmptyOptions {}

/// Compose this package's definitions without process-global installation.
#[must_use]
pub fn suite() -> Vec<omnicaliber_core::rule_definition::Descriptor> {
    generated_registry::suite()
}

fn result(
    result: Result<
        Vec<omnicaliber_core::execution::Finding>,
        omnicaliber_core::artifacts::markdown::ProseError,
    >,
) -> omnicaliber_core::rules::CheckResult {
    match result {
        Ok(findings) => omnicaliber_core::rules::CheckResult {
            findings,
            ..Default::default()
        },
        Err(error) => omnicaliber_core::rules::CheckResult {
            errors: vec![error.to_string().into()],
            ..Default::default()
        },
    }
}
