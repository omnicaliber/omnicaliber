//! Definition and configuration for `omnicaliber/url-reachability`.
use omnicaliber_core::execution::rule_executor::PreparedAsyncMarkdown;
use omnicaliber_core::rule_definition::{Metadata, RuleDefinition};
use std::sync::Arc;

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {
    #[serde(default)]
    pub url_reachability: crate::evaluation::url_reachability::UrlReachabilityPolicy,
    #[serde(skip)]
    compiled: Option<regex::RegexSet>,
}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    type Options = Options;
    type Prepared = PreparedAsyncMarkdown;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/url-reachability"),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "A URL in a Markdown link, autolink, or image destination returns a failing HTTP status (by default 404 or 410) when fetched.",
                rationale: "Dead links decay a document's credibility and strand readers; checking them before publication catches rot and typos a text rule cannot. Bot-wall statuses like 403 and 429 are tolerated by default because the built-in fetcher cannot distinguish a wall from a genuine block.",
                fix: "Point the link at a live destination, or remove it. Widen failed_status_codes for stricter checking; suppress a link a backend cannot reach without authentication.",
                limitations: &[],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::MarkdownStructure,
            requires_provider: true,
            needs_decision_model: false,
            requires_web_grounding: false,
            fix_safety: None,
            severity: omnicaliber_core::severity::Severity::Warning,
            locality: omnicaliber_core::rules::Locality::Document,
            confidence_threshold: None,
            supports_confidence_threshold: false,
            available_in_browser: false,
            supports_comment_bodies: true,
            semantics: "1".into(),
        }
    }

    fn validate(options: &mut Self::Options) -> Result<(), String> {
        options.compiled = Some(
            options
                .url_reachability
                .compile()
                .map_err(|error| format!("url_reachability: {error}"))?,
        );
        Ok(())
    }
    fn prepare(options: Self::Options) -> Result<Self::Prepared, String> {
        let policy = options.url_reachability;
        let ignored = options.compiled.ok_or("options were not validated")?;
        Ok(PreparedAsyncMarkdown(Arc::new(
            move |document, services, cancel, suppressions| {
                let policy = policy.clone();
                let ignored = ignored.clone();
                Box::pin(async move {
                    if services
                        .provider
                        .is_some_and(omnicaliber_core::decisions::OpenRouter::planning)
                    {
                        return omnicaliber_core::rules::CheckResult::default();
                    }
                    crate::evaluation::url_reachability::lint(
                        document,
                        &policy,
                        &ignored,
                        services,
                        cancel,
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
/// Rejects invalid settings or an unavailable execution stage.
pub fn build(
    url_reachability: crate::evaluation::url_reachability::UrlReachabilityPolicy,
) -> Result<omnicaliber_core::rules::Rule, String> {
    omnicaliber_core::rule_definition::configure_typed::<Definition>(Options {
        url_reachability,
        compiled: None,
    })
}
