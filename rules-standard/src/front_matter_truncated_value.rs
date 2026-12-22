//! Definition and configuration for `omnicaliber/front-matter-truncated-value`.
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition};
use omnicaliber_core::{
    artifacts::markdown::{
        Document, FrontMatterNode, FrontMatterValue, ProseError, parse_front_matter,
    },
    execution::rule_executor::{PreparedMarkdown, mapped},
    rules::Finding,
};

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    const GUIDANCE: Option<&'static str> =
        Some("Quote frontmatter values that contain a space followed by a hash.");
    type Options = Options;
    type Prepared = PreparedMarkdown;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static(
                "omnicaliber/front-matter-truncated-value",
            ),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "YAML treats the end of an unquoted frontmatter value as a comment.",
                rationale: "A description can lose instructions even when the shortened text passes schema validation.",
                fix: "Quote the entire value to keep the text, or move an intentional comment to its own line.",
                limitations: &["Also reports intentional comments after short values."],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::MarkdownMetadata,
            services: omnicaliber_core::rule_services::RuleServices::NONE,
            fix_safety: None,
            severity: omnicaliber_core::severity::Severity::Warning,
            locality: omnicaliber_core::rules::Locality::Document,
            confidence_threshold: None,
            supports_confidence_threshold: false,
            available_in_browser: true,
            supports_comment_bodies: false,
            on_by_default: true,
            semantics: "1".into(),
        }
    }

    fn validate(_options: &mut Self::Options) -> Result<(), String> {
        Ok(())
    }
    fn prepare(_options: Self::Options) -> Result<Self::Prepared, String> {
        Ok(PreparedMarkdown(std::sync::Arc::new(|document, _| {
            mapped(check(document))
        })))
    }
}

/// Build this rule from typed settings using its registered validator.
///
/// # Errors
/// Rejects invalid settings or an unavailable execution stage.
pub fn build() -> Result<omnicaliber_core::rules::Rule, String> {
    omnicaliber_core::rule_definition::configure_typed::<Definition>(Options {})
}

fn check(document: &Document<'_>) -> Result<Vec<Finding>, ProseError> {
    let source = document.source();
    let parsed;
    let metadata = if let Some(metadata) = document.front_matter() {
        metadata
    } else {
        // Rust callers can pass a plain CommonMark snapshot.
        parsed = parse_front_matter(source).map_err(|error| ProseError(error.to_string()))?;
        let Some(metadata) = &parsed else {
            return Ok(Vec::new());
        };
        metadata
    };
    let mut findings = Vec::new();
    visit(&metadata.root, source, &mut findings);
    Ok(findings)
}

fn visit(node: &FrontMatterNode, source: &str, findings: &mut Vec<Finding>) {
    if source.as_bytes().get(node.span.start) == Some(&b'*') {
        return;
    }
    match &node.value {
        FrontMatterValue::Mapping(entries) => {
            for (_, value) in entries {
                visit(value, source, findings);
            }
        }
        FrontMatterValue::Sequence(items) => {
            for item in items {
                visit(item, source, findings);
            }
        }
        _ if node.is_plain_scalar(source) => {
            let tail = &source[node.span.end..];
            let comment = tail.trim_start_matches([' ', '\t']);
            if comment.len() == tail.len() || !comment.starts_with('#') {
                return;
            }
            let start = source.len() - comment.len();
            let text = &comment[..comment.find(['\r', '\n']).unwrap_or(comment.len())];
            findings.push(Finding {
                rule_id: Definition::metadata().id,
                finding_code: None,
                reference_type: None,
                structured: None,
                message: format!("YAML drops {text:?} from this value. Quote the entire value to keep it, or move the comment to its own line."),
                span: start..start + 1,
                related: Vec::new(),
                frequency: None,
                confidence: None,
                fix: None,
            });
        }
        _ => {}
    }
}
