//! Definition and evaluation for `omnicaliber/max-lines`.
use std::sync::Arc;

use omnicaliber_core::artifacts::text::{TextSource, line_starts};
use omnicaliber_core::execution::Finding;
use omnicaliber_core::execution::rule_executor::PreparedSourceText;
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition};
use omnicaliber_core::rule_id::RuleId;
use omnicaliber_core::rules::CheckResult;

const RULE: &str = "omnicaliber/max-lines";

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {
    /// Most lines the file may have.
    pub max: usize,
}

/// Report the first line past the limit, with the file's total.
fn check(max: usize, file: &dyn TextSource) -> CheckResult {
    let source = file.source();
    let mut starts = line_starts(source);
    // Nothing follows the last line ending, so it doesn't begin another line.
    if starts.last() == Some(&source.len()) {
        starts.pop();
    }
    let Some(&start) = starts.get(max) else {
        return CheckResult::default();
    };
    // Baselines match on the reported text, so continue past blank lines to some.
    let text = source.len() - source[start..].trim_start().len();
    let end = source[text..]
        .find(['\r', '\n'])
        .map_or(source.len(), |offset| text + offset);
    CheckResult {
        findings: vec![Finding {
            rule_id: RuleId::from_static(RULE),
            finding_code: None,
            reference_type: None,
            structured: None,
            message: format!(
                "The file's line count is {}, above the configured limit of {max}.",
                starts.len()
            ),
            span: start..end,
            related: Vec::new(),
            frequency: None,
            confidence: None,
            fix: None,
        }],
        ..CheckResult::default()
    }
}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    const GUIDANCE: Option<&'static str> = Some("Use at most {number:max} lines.");
    type Options = Options;
    type Prepared = PreparedSourceText;
    fn metadata() -> Metadata {
        Metadata {
            id: RuleId::from_static(RULE),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "A text file has more lines than the configured max. Every line counts, including blank lines, comments, and frontmatter.",
                rationale: "A long file is hard to read and review. An agent also loads a whole instruction or skill file into its context, which leaves less room for the task.",
                fix: "Remove what readers don't need, or split the file. Raise max if the length is intended.",
                limitations: &[
                    "Counts lines, not words or tokens, so a file with a few very long lines passes.",
                    "Reads only text files, and skips PDF, DOCX, images, audio, and website captures.",
                    "A baseline that accepts the finding doesn't limit later growth. To limit a file that is already too long, give its path a higher max.",
                ],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::SourceText,
            services: omnicaliber_core::rule_services::RuleServices::NONE,
            fix_safety: None,
            severity: omnicaliber_core::severity::Severity::Warning,
            locality: omnicaliber_core::rules::Locality::Document,
            confidence_threshold: None,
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
    fn prepare(options: Self::Options) -> Result<Self::Prepared, String> {
        Ok(PreparedSourceText(Arc::new(move |file| {
            check(options.max, file)
        })))
    }
}

/// Build this rule from typed settings using its registered validator.
///
/// # Errors
/// Rejects invalid settings or an unavailable execution stage.
pub fn build(max: usize) -> Result<omnicaliber_core::rules::Rule, String> {
    omnicaliber_core::rule_definition::configure_typed::<Definition>(Options { max })
}
