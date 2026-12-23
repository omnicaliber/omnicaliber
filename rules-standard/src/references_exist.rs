//! Definition and configuration for `omnicaliber/references-exist`.
use std::sync::Arc;

use omnicaliber_core::execution::rule_executor::PreparedProjectRelationships;
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition};

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {}

/// Rule ID shared by the definition and its evaluator.
pub(crate) const ID: &str = "omnicaliber/references-exist";

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    const GUIDANCE: Option<&'static str> =
        Some("Link to existing files and anchors and use unambiguous identifiers.");
    type Options = Options;
    type Prepared = PreparedProjectRelationships;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static(ID),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "A local link or configured reference names a file or identifier that the project inventory does not contain, or that several of its files define, or a link's fragment names nothing in its file.",
                rationale: "A reference to a missing or renamed file or record sends readers nowhere. An identifier that several files define leaves readers to guess which one was meant. A link to a renamed heading opens the file at the top.",
                fix: "Point the reference at a file or identifier that exists, or create the target. For an ambiguous identifier, rename one of the definitions so each identifier names one file. For a fragment, use the anchor of an existing heading.",
                limitations: &[
                    "The rule needs project inputs that contain the checked document: the configuration's project key or --project. Without them it reports an execution failure rather than passing. Editor (LSP) diagnostics skip it, like other rules that need an asynchronous host service.",
                    "References are what the Markdown parser and configured reference types find in Markdown documents and in code comment bodies: inline, reference-style, and image links, and text or inline code that a reference type matches. A reference type that sets code_blocks also matches each line of a code block. In MDX, JavaScript comments in expressions and in import and export blocks are read too, but comments in component props are not. Links written as raw HTML, and references in other formats, are not extracted.",
                    "Remote URLs are outside the check; omnicaliber/url-reachability covers them.",
                    "With site_routes, an extensionless link under a configured URL prefix needs a unique source file among the configured pages and directory indexes. Otherwise a link to a directory passes when the inventory has a file or symlink in it. A directory that is empty is missing, and so is one that holds only ignored files when the project sets gitignore to true. An image that names a directory is a finding. GitHub shows a page for a directory, but a published site might not serve that URL.",
                    "Link fragments are checked only where the project inputs enable them. heading_anchors checks headings and explicit anchors in .md and .markdown files, in GitHub's style. line_links checks line fragments such as #L10 in files that GitHub shows as source. Other fragments are execution failures.",
                    "Links follow symlinks to files and directories inside the project root. A link through a symlink that is broken or leaves the root is an execution failure. GitHub doesn't follow directory symlinks, so a link through one passes here and returns 404 there.",
                    "File paths in inline code and code blocks are checked only with a reference type that sets paths_from. Its pattern decides which code is a path, and whether to leave out a suffix such as :42. For these paths, the rule never checks that a line or an anchor in the file exists. A path in a link label is not checked, because the link destination names the file.",
                    "A project that the inventory does not declare, or declares incomplete, cannot prove that a target is missing, so such references are execution failures.",
                ],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::MarkdownStructure,
            services: omnicaliber_core::rule_services::RuleServices::of(&[
                omnicaliber_core::rule_services::RuleService::ProjectFiles,
            ]),
            fix_safety: None,
            severity: omnicaliber_core::severity::Severity::Error,
            locality: omnicaliber_core::rules::Locality::Project,
            confidence_threshold: None,
            supports_confidence_threshold: false,
            available_in_browser: true,
            supports_comment_bodies: true,
            on_by_default: false,
            semantics: "5".into(),
        }
    }

    fn validate(_options: &mut Self::Options) -> Result<(), String> {
        Ok(())
    }
    fn prepare(_options: Self::Options) -> Result<Self::Prepared, String> {
        Ok(PreparedProjectRelationships(Arc::new(
            |document, project, suppressions| {
                omnicaliber_core::rules::references::check_references(
                    ID,
                    document,
                    project.from,
                    project.references.occurrences(),
                    project.resolver,
                    suppressions,
                )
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
