//! Definition and configuration for `omnicaliber/date-interval`.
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
            id: omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/date-interval"),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "A selected YYYY-MM-DD interval starts after its end, or on an exclusive end date.",
                rationale: "Calendar-valid dates can still describe a reversed or disallowed empty interval.",
                fix: "Correct the start and end dates or the inclusive boundary policy.",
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
        if options.bounds.numeric_strings {
            return Err("bounds.numeric_strings is not supported for dates".into());
        }
        options.compiled = Some(crate::evaluation::record::OrderedFields::new(
            options.bounds.clone(),
        )?);
        Ok(())
    }
    fn prepare(options: Self::Options) -> Result<Self::Prepared, String> {
        Ok(crate::evaluation::adapters::dates(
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
