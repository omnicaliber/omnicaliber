//! Definition and configuration for `omnicaliber/unique-values`.
use omnicaliber_core::execution::rule_executor::PreparedCollection;
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition};

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {
    pub unique: crate::evaluation::collection::Unique,
    #[serde(skip)]
    compiled: Option<crate::evaluation::collection::UniqueValues>,
}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    const GUIDANCE: Option<&'static str> = Some(
        "Choose a unique scalar key for each record. Compare string keys with their exact case and whitespace.",
    );
    type Options = Options;
    type Prepared = PreparedCollection;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/unique-values"),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "Find duplicate scalar keys across selected structured records.",
                rationale: "Duplicate business keys can make joins and lookups ambiguous.",
                fix: "Correct duplicate values. Configure unique.key independently of structured.record_id; missing and null default to errors, with explicit skip available.",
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
        options.compiled = Some(crate::evaluation::collection::UniqueValues::new(
            options.unique.clone(),
        )?);
        Ok(())
    }
    fn prepare(options: Self::Options) -> Result<Self::Prepared, String> {
        Ok(crate::evaluation::adapters::unique(
            options.compiled.ok_or("options were not validated")?,
        ))
    }
}

/// Build this rule from typed settings using its registered validator.
///
/// # Errors
/// Rejects invalid settings or an unavailable execution stage.
pub fn build(
    unique: crate::evaluation::collection::Unique,
) -> Result<omnicaliber_core::rules::Rule, String> {
    omnicaliber_core::rule_definition::configure_typed::<Definition>(Options {
        unique,
        compiled: None,
    })
}
