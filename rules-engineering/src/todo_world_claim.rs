//! Definition and configuration for `omnicaliber/todo-world-claim`.
use std::sync::Arc;

use omnicaliber_core::execution::rule_executor::PreparedAsyncSourceFile;
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition, SourceRequirements};

use crate::evaluation::todo_world_claim::TodoWorldClaimPolicy;

#[derive(Clone, Default, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {
    #[serde(default)]
    pub todo_world_claim: TodoWorldClaimPolicy,
}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    const SOURCE_REQUIREMENTS: SourceRequirements = SourceRequirements::Comments;
    const GUIDANCE: Option<&'static str> = Some(
        "Name a specific public event that will unblock the task. Check whether it has already happened.",
    );
    type Options = Options;
    type Prepared = PreparedAsyncSourceFile;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/todo-world-claim"),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "A TODO, FIXME, or HACK comment waits on a public condition, such as `TODO: drop this polyfill once Safari supports the Popover API`, and web evidence says the condition now holds. Insufficient or ambiguous evidence is reported too, as an unknown condition.",
                rationale: "A TODO that waits on the outside world stays in place long after the release, deprecation, or support change it waited for, because nothing tells the reader the condition changed.",
                fix: "Do the TODO and delete the comment. When the evidence is insufficient or ambiguous, reword the condition so it names a specific, checkable event.",
                limitations: &[
                    "The condition is the clause after `once`, `as soon as`, or `until`, else after `when`, `after`, or `if`, else the whole TODO. Every other TODO costs one gate request on its first run. TODOs with an issue reference or a date tag item belong to `omnicaliber/todo-issue` and `omnicaliber/todo-date`.",
                    "The local egress gate decides whether a condition is public and checkable; a condition about internal work is never sent to the web verifier. The gate model's background knowledge never settles a condition.",
                    "Verification needs a web-grounded verifier. Without one, such as in the browser, cleared conditions are not checked. A verdict is reused for `recheck_days` days, then requested again.",
                    "Only comments are read, as for `omnicaliber/todo-issue`.",
                ],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::LinkedSource,
            services: omnicaliber_core::rule_services::RuleServices::of(&[
                omnicaliber_core::rule_services::RuleService::DecisionModel,
                omnicaliber_core::rule_services::RuleService::WebSearch,
            ]),
            fix_safety: None,
            severity: omnicaliber_core::severity::Severity::Info,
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
        options
            .todo_world_claim
            .validate()
            .map_err(|error| format!("todo_world_claim: {error}"))
    }
    fn prepare(options: Self::Options) -> Result<Self::Prepared, String> {
        let policy = options.todo_world_claim;
        Ok(PreparedAsyncSourceFile(Arc::new(
            move |file, services, _cancel, suppressions| {
                let policy = policy.clone();
                Box::pin(async move {
                    crate::evaluation::todo_world_claim::check(
                        file,
                        &policy,
                        services.provider,
                        suppressions,
                    )
                    .await
                })
            },
        )))
    }
}

/// Build this rule from typed settings using its registered validator.
///
/// # Errors
/// Rejects out-of-range thresholds, windows, or dates.
pub fn build(policy: TodoWorldClaimPolicy) -> Result<omnicaliber_core::rules::Rule, String> {
    omnicaliber_core::rule_definition::configure_typed::<Definition>(Options {
        todo_world_claim: policy,
    })
}
