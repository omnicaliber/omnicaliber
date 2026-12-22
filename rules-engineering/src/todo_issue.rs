//! Definition and configuration for `omnicaliber/todo-issue`.
use std::sync::Arc;

use omnicaliber_core::execution::rule_executor::PreparedAsyncSourceFile;
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition, SourceRequirements};

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    const SOURCE_REQUIREMENTS: SourceRequirements = SourceRequirements::Comments;
    const GUIDANCE: Option<&'static str> = Some(
        "Link deferred work to its open blocker. Revisit the task when the issue closes or the pull request merges.",
    );
    type Options = Options;
    type Prepared = PreparedAsyncSourceFile;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/todo-issue"),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "A TODO, FIXME, or HACK comment names a GitHub issue or pull request that was closed as completed, merged, closed as not planned, closed as a duplicate, or moved, or its reference is malformed.",
                rationale: "A TODO that waits on an upstream fix is forgotten once the fix lands. A blocker closed as not planned means the TODO needs a new plan, not more waiting.",
                fix: "Do the TODO and delete the comment, rethink it when its blocker won't be fixed, or point it at the issue that replaced its blocker.",
                limitations: &[
                    "A reference is `TODO(owner/repo#123)`, or a `https://github.com/owner/repo/issues/123` or `.../pull/123` URL anywhere in the TODO's text. Same-repository references such as `TODO(#N)` are not checked.",
                    "Only comments are read: code comments in Rust, JavaScript, TypeScript, TSX, and Python, `#` comments in YAML and TOML, HTML comments in Markdown, and, in MDX, the comments in expressions and in import and export blocks. In MDX, comments in component props aren't read. A marker must be uppercase and start its comment line. Standalone comment lines directly below a TODO continue it.",
                    "A closed issue isn't a shipped release; the rule reports that the blocker closed, not that a fix is available to you.",
                    "Lookups go to the GitHub REST API, authenticated with `GITHUB_TOKEN` when it is set, and are cached for 24 hours. A lookup GitHub doesn't answer, including a 404 for an issue that is deleted or private to the token, leaves that TODO not checked and the run incomplete. The browser playground looks issues up without credentials.",
                ],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::LinkedSource,
            services: omnicaliber_core::rule_services::RuleServices::of(&[
                omnicaliber_core::rule_services::RuleService::IssueStates,
            ]),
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
    fn prepare(_options: Self::Options) -> Result<Self::Prepared, String> {
        Ok(PreparedAsyncSourceFile(Arc::new(
            |file, services, cancel, suppressions| {
                Box::pin(crate::evaluation::todo_issue::check(
                    file,
                    services,
                    cancel,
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
