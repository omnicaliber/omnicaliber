//! Definition and configuration for `omnicaliber/sync-consistency`.
use std::sync::Arc;

use omnicaliber_core::execution::rule_executor::PreparedAsyncLinkedSource;
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition};

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    const GUIDANCE: Option<&'static str> = Some(
        "Check both linked passages after editing either one. Keep conditions, exceptions and numbers consistent.",
    );
    type Options = Options;
    type Prepared = PreparedAsyncLinkedSource;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/sync-consistency"),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "A decision model judges that a block between `omnicaliber-sync-begin` and `omnicaliber-sync-end` disagrees with the target region it links.",
                rationale: "Linked blocks with no single literal to compare, such as an enum and the documentation that lists its values, drift when one side is updated alone.",
                fix: "Update whichever side is out of date so both regions agree.",
                limitations: &[
                    "Opt-in and model-backed. It judges the current block and target region, so it needs no base revision. `omnicaliber/sync` checks that the target exists and, with `--base`, that both sides changed together.",
                    "A finding needs a violation score of at least 0.9 and an evidence sufficiency of at least 0.9. A violation score above 0.1 but below 0.9, or insufficient evidence, leaves the check incomplete for that block, as the `consistent-with-code` comment rule does.",
                    "A block whose target can't be found, an unpaired or malformed block comment, or a region larger than 8 KiB isn't judged; the check is incomplete for it. Region text is untrusted evidence and never instructions.",
                ],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::LinkedSource,
            services: omnicaliber_core::rule_services::RuleServices::of(&[
                omnicaliber_core::rule_services::RuleService::DecisionModel,
            ]),
            fix_safety: None,
            severity: omnicaliber_core::severity::Severity::Warning,
            locality: omnicaliber_core::rules::Locality::Project,
            confidence_threshold: Some(crate::evaluation::sync_consistency::THRESHOLD),
            supports_confidence_threshold: false,
            available_in_browser: true,
            supports_comment_bodies: false,
            on_by_default: false,
            semantics: "1".into(),
        }
    }

    fn validate(_options: &mut Self::Options) -> Result<(), String> {
        Ok(())
    }
    fn prepare(_options: Self::Options) -> Result<Self::Prepared, String> {
        Ok(PreparedAsyncLinkedSource(Arc::new(
            |file, files, services, _cancel, suppressions| {
                Box::pin(crate::evaluation::sync_consistency::check(
                    file,
                    files,
                    services.provider,
                    suppressions,
                ))
            },
        )))
    }
}

/// Build this rule from typed settings using its registered validator.
///
/// # Errors
/// Rejects invalid settings or an unavailable execution stage.
pub fn build() -> Result<omnicaliber_core::rules::Rule, String> {
    omnicaliber_core::rule_definition::configure_typed::<Definition>(Options {})
}
