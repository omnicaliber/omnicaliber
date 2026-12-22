//! Definition and configuration for `omnicaliber/numeric-bound`.
use omnicaliber_core::execution::rule_executor::PreparedRecord;
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition};

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {
    pub bounds: crate::evaluation::record::Bounds,
    #[serde(skip)]
    compiled: Option<crate::evaluation::record::OrderedFields>,
}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    type Options = Options;
    type Prepared = PreparedRecord;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/numeric-bound"),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "A selected numeric lower bound exceeds its upper bound, or equals an exclusive upper bound.",
                rationale: "Individually valid numbers can form an invalid interval; exact comparison avoids rounding boundary values.",
                fix: "Correct the selected bounds. Enable numeric_strings explicitly for CSV or other numeric text.",
                limitations: &[],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::Structured,
            services: omnicaliber_core::rule_services::RuleServices::NONE,
            fix_safety: None,
            severity: omnicaliber_core::severity::Severity::Error,
            locality: omnicaliber_core::rules::Locality::Document,
            confidence_threshold: None,
            supports_confidence_threshold: false,
            available_in_browser: true,
            supports_comment_bodies: false,
            on_by_default: false,
            semantics: "1".into(),
        }
    }

    fn validate(options: &mut Self::Options) -> Result<(), String> {
        options.compiled = Some(crate::evaluation::record::OrderedFields::new(
            options.bounds.clone(),
        )?);
        Ok(())
    }
    fn prepare(options: Self::Options) -> Result<Self::Prepared, String> {
        Ok(crate::evaluation::adapters::numeric(
            options.compiled.ok_or("options were not validated")?,
        ))
    }
}

/// Build this rule from typed settings using its registered validator.
///
/// # Errors
/// Rejects invalid settings or an unavailable execution stage.
pub fn build(
    bounds: crate::evaluation::record::Bounds,
) -> Result<omnicaliber_core::rules::Rule, String> {
    omnicaliber_core::rule_definition::configure_typed::<Definition>(Options {
        bounds,
        compiled: None,
    })
}
