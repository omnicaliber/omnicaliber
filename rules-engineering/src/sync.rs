//! Definition and configuration for `omnicaliber/sync`.
use std::sync::Arc;

use omnicaliber_core::execution::rule_executor::PreparedLinkedSource;
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition};

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    const GUIDANCE: Option<&'static str> = Some(
        "Check that each sync link resolves. Match copied values to their declarations and update linked blocks together.",
    );
    type Options = Options;
    type Prepared = PreparedLinkedSource;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/sync"),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "A constant marked with an `omnicaliber-sync: path#name` comment differs from the declaration that the comment links, a block between `omnicaliber-sync-begin` and `omnicaliber-sync-end` changed without its target, or the link is broken.",
                rationale: "Values duplicated across files and languages drift apart when one side changes and the other is forgotten.",
                fix: "Change one side so both values match, update the block's target alongside the block, or point the directive at the right declaration or label. When one generator can produce both files, generate them instead of linking them.",
                limitations: &[
                    "The directive must be a comment directly above a declaration, with no blank line between. A target starting with `/` is relative to the checkout root; any other path is relative to the file. Without `#name`, the target name is the declaration's own name.",
                    "Values compare by type and meaning: `10_000_000`, `1e7`, and `10000000.0` are equal, `'a'` equals `\"a\"`, and `1000` differs from `\"1000\"`. TypeScript can refer to an earlier, unique scalar `const` in the same file. Unsupported expressions give `not-literal`.",
                    "Compare TypeScript arrays with Python lists or tuples of scalar literals in order. Write `omnicaliber-sync: unordered settings.py#CHANNELS` to ignore order and keep duplicate counts. For TypeScript `new Set` with an array literal or a Python set literal, ignore order and count each distinct set member once. Select static entries with `.url -> settings.py#SERVER.url`. A spread or dynamic key can prevent comparison.",
                    "A block is the lines between `omnicaliber-sync-begin: path#label` and `omnicaliber-sync-end`. Its target is the whole file, or the lines between `omnicaliber-label: label` and `omnicaliber-label-end` in that file. Without a base revision, only the target's existence is checked.",
                    "With `omnicaliber check --base <ref>`, a block whose lines changed since the merge-base of HEAD and `<ref>` is reported when its target region didn't change. Directive-only edits and blocks or labels added since the base don't fire. A block that can't be paired with the base, such as one in a file that may have moved from a deleted file, leaves co-change incomplete. Without `--base`, co-change is recorded as not run.",
                    "Only files with a first-party provider are read: Rust, JavaScript, TypeScript, TSX, Python, JSON, YAML, TOML, Markdown, and MDX. Markdown holds blocks and labels in HTML comments but no declarations. MDX holds directives in `{/* */}` comments and in import and export blocks, and its exported constants are declarations. Comments in component props are not read. Directives in other files are not read. A target with another extension is an execution failure, even when a worker adapter supports it.",
                    "A link is checked only from the file that holds the directive. Annotate both sides to report the mismatch in both files.",
                    "Each checked file may link at most 32 other files inside the checkout, each at most 4 MiB. The browser playground resolves targets among the files loaded with the checked file.",
                    "`unused-suppression` reports a stale suppression of this rule in an HTML comment in Markdown or a `{/* */}` comment in MDX. It never reports one on a block, because co-change findings depend on the base revision. Other comments aren't judged. Editing a target un-accepts baselined findings that cite it.",
                ],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::LinkedSource,
            services: omnicaliber_core::rule_services::RuleServices::NONE,
            fix_safety: None,
            severity: omnicaliber_core::severity::Severity::Error,
            locality: omnicaliber_core::rules::Locality::Project,
            confidence_threshold: None,
            supports_confidence_threshold: false,
            available_in_browser: true,
            supports_comment_bodies: false,
            on_by_default: false,
            semantics: "3".into(),
        }
    }

    fn validate(_options: &mut Self::Options) -> Result<(), String> {
        Ok(())
    }
    fn prepare(_options: Self::Options) -> Result<Self::Prepared, String> {
        Ok(PreparedLinkedSource(Arc::new(
            crate::evaluation::sync::check,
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
