//! Definition and configuration for `omnicaliber/front-matter-schema`.
use omnicaliber_core::execution::rule_executor::PreparedMarkdown;
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition};

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {
    pub schema: crate::schema_document::SchemaDocument,
    #[serde(skip)]
    compiled: Option<crate::evaluation::front_matter::JsonSchema>,
}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    const GUIDANCE: Option<&'static str> =
        Some("Validate frontmatter against the configured schema.");
    type Options = Options;
    type Prepared = PreparedMarkdown;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/front-matter-schema"),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "A Markdown document's YAML frontmatter does not satisfy the configured JSON Schema.",
                rationale: "Frontmatter drives downstream tooling; schema drift produces silent breakage far from the file.",
                fix: "Correct the frontmatter to satisfy the schema, or update the schema.",
                limitations: &[],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::MarkdownMetadata,
            services: omnicaliber_core::rule_services::RuleServices::NONE,
            fix_safety: None,
            severity: omnicaliber_core::severity::Severity::Error,
            locality: omnicaliber_core::rules::Locality::Document,
            confidence_threshold: None,
            supports_confidence_threshold: false,
            available_in_browser: true,
            supports_comment_bodies: false,
            on_by_default: false,
            semantics: "2".into(),
        }
    }

    fn validate(options: &mut Self::Options) -> Result<(), String> {
        options.compiled = Some(
            crate::evaluation::front_matter::JsonSchema::new(&options.schema.value())
                .map_err(|error| format!("schema: {error}"))?,
        );
        Ok(())
    }
    fn prepare(options: Self::Options) -> Result<Self::Prepared, String> {
        Ok(crate::evaluation::adapters::front_matter(
            options.compiled.ok_or("options were not validated")?,
        ))
    }
}

/// Build this rule from typed settings using its registered validator.
///
/// # Errors
/// Rejects invalid settings or an unavailable execution stage.
pub fn build(schema: serde_json::Value) -> Result<omnicaliber_core::rules::Rule, String> {
    omnicaliber_core::rule_definition::configure_typed::<Definition>(Options {
        schema: serde_json::from_value(schema)
            .map_err(|error| format!("omnicaliber/front-matter-schema: options/schema: {error}"))?,
        compiled: None,
    })
}
