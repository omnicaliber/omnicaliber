//! Check results and document execution. Hosts own loading and output.
use crate::cancellation::Cancellation;
use crate::references::{ArtifactRef, ReferenceOverlay, ReferenceResolver};
use crate::rule_services::RuleService;
use crate::{artifacts::markdown::Document, decisions::OpenRouter, rules::Rule};

#[cfg(test)]
mod accumulation_tests;
pub mod applicability;
#[cfg(not(target_arch = "wasm32"))]
mod browser;
#[cfg(test)]
mod capability_tests;
pub mod capture;
pub mod claim_selection;
pub mod comments;
#[cfg(not(target_arch = "wasm32"))]
pub mod file_sets;
pub mod fix;
#[cfg(not(target_arch = "wasm32"))]
pub mod harness;
pub(crate) mod identity;
pub mod input;
pub mod linked_source;
pub mod model_calls;
pub mod native;
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        dead_code,
        reason = "the browser build reads plugin data but runs no plugin"
    )
)]
mod plugins;
pub mod reference_view;
pub mod revision_capture;
pub mod rule_executor;
#[cfg(not(target_arch = "wasm32"))]
pub mod run;
pub mod run_input;
pub mod run_results;
pub use identity::{Identities, evaluation_identities};
pub mod sdk;
mod source_text;
#[cfg(not(target_arch = "wasm32"))]
pub mod target_rules;
pub use source_text::lint_source_text;
#[cfg(not(target_arch = "wasm32"))]
pub mod views;
#[cfg(not(target_arch = "wasm32"))]
mod worker_stage;
#[cfg(not(target_arch = "wasm32"))]
pub use worker_stage::WorkerInputs;
pub mod website;

mod structured;
pub use structured::{lint_structured, lint_structured_with, lint_structured_with_collection};

mod pdf;
pub use pdf::{lint_pdf, prepare_pdf};

mod extracted_images;
#[cfg(not(target_arch = "wasm32"))]
pub mod file_type;
pub use extracted_images::{ImageOcr, lint_extracted_images};

mod image;
pub use image::lint_image;

mod results;
pub use results::{
    AnalysisStage, ExecutionError, Finding, FindingEvidence, GroundedFinding, LocalFailureContext,
    RelatedEvidence, RelatedLocation,
};
pub use results::{FindingOrder, order_findings};

/// Run Markdown checks through the shared capture model.
pub async fn lint_document(
    document: &Document<'_>,
    rules: &[Rule],
    services: Services<'_>,
    cancel: &Cancellation,
) -> run_results::RunReport {
    lint_markdown(document, rules, services, cancel, None).await
}

async fn lint_markdown(
    document: &Document<'_>,
    rules: &[Rule],
    services: Services<'_>,
    cancel: &Cancellation,
    body: Option<crate::finding_management::suppressions::Suppressions>,
) -> run_results::RunReport {
    let mut artifact = capture::begin(document, &crate::rules::rule_ids(rules))
        .with_finding_policy(crate::execution::capture::rule_policy(rules))
        .with_identities(identity::run_identities(rules, services.provider));
    let mut sink = capture::CheckSink::new(document, &mut artifact);
    crate::semantic::evaluate_markdown(document, rules, services, cancel, &mut sink, body).await;
    capture::finish(
        artifact,
        services.provider.is_some_and(OpenRouter::planning),
    )
}

pub(crate) fn markdown_suppressions(
    document: &Document<'_>,
    rules: &[Rule],
) -> crate::finding_management::suppressions::Suppressions {
    use crate::finding_management::suppressions::Suppressions;
    use crate::rules::catalog::Analysis;

    // Plain snapshots can expose YAML strings as HTML comments. Read directives
    // from the same body as the metadata rules, which report any parse errors.
    if document.front_matter().is_none()
        && document
            .source()
            .trim_start_matches('\u{feff}')
            .starts_with("---")
        && rules
            .iter()
            .any(|rule| rule.metadata().analysis() == Analysis::MarkdownMetadata)
        && let Ok(parsed) = document.parse_alike(document.source())
    {
        return Suppressions::new(&parsed).for_rules(rules);
    }
    Suppressions::new(document).for_rules(rules)
}

pub mod incremental;
mod markup;
pub use markup::{lint_email, lint_html};
mod svg;
pub use svg::lint_svg;
pub(crate) mod synchronous;
pub use synchronous::{lint_document_sync, lint_prose_sync};

/// Borrowed host capabilities for one evaluation. Defaults perform no network access.
#[derive(Clone, Copy, Default)]
pub struct Services<'a> {
    /// Optional model provider, including planning and accounting state.
    pub provider: Option<&'a OpenRouter>,
    /// Optional URL retrieval backend and its managed cache.
    #[cfg(not(target_arch = "wasm32"))]
    pub urls: Option<&'a crate::url_fetch::UrlRetrieval>,
    /// Optional GitHub issue-state lookups and their managed cache (ADR 0054).
    pub issues: Option<&'a crate::issue_state::IssueStates>,
    /// Project relationships for the document being checked, when the host
    /// loaded project inputs, or why it could not build the inventory.
    pub project: Option<Result<ProjectRelationships<'a>, &'a str>>,
}

impl<'a> Services<'a> {
    /// Supply a model provider; other services remain absent.
    #[must_use]
    pub fn new(provider: Option<&'a OpenRouter>) -> Self {
        Self {
            provider,
            #[cfg(not(target_arch = "wasm32"))]
            urls: None,
            issues: None,
            project: None,
        }
    }
}

/// The host's services, handed to each rule only as far as it declared them. A
/// planning run estimates model spend, so it withholds the network services.
pub(crate) struct Granted<'a> {
    offered: Services<'a>,
    /// The model without its web verifier, for rules that don't declare web search.
    /// Boxed, because every runner holds it across awaits.
    ungrounded: Option<Box<OpenRouter>>,
    planning: bool,
}

impl<'a> Granted<'a> {
    pub(crate) fn new(mut offered: Services<'a>) -> Self {
        let planning = offered.provider.is_some_and(OpenRouter::planning);
        if planning {
            #[cfg(not(target_arch = "wasm32"))]
            {
                offered.urls = None;
            }
            offered.issues = None;
        }
        Self {
            offered,
            planning,
            ungrounded: offered
                .provider
                .map(|provider| Box::new(provider.without_verifier())),
        }
    }

    /// Whether a planning run leaves `rule` out, because it needs a network
    /// service and has no model spend to estimate.
    pub(crate) fn unplanned(&self, rule: &Rule) -> bool {
        let needs = |service| rule.metadata().needs(service);
        self.planning
            && !needs(RuleService::DecisionModel)
            && (needs(RuleService::UrlRetrieval) || needs(RuleService::IssueStates))
    }

    /// What `rule` may use.
    pub(crate) fn to(&self, rule: &Rule) -> Services<'_> {
        let needs = |service| rule.metadata().needs(service);
        let provider = if needs(RuleService::WebSearch) {
            self.offered.provider
        } else {
            self.ungrounded.as_deref()
        };
        Services {
            provider: provider.filter(|_| needs(RuleService::DecisionModel)),
            #[cfg(not(target_arch = "wasm32"))]
            urls: self
                .offered
                .urls
                .filter(|_| needs(RuleService::UrlRetrieval)),
            issues: self
                .offered
                .issues
                .filter(|_| needs(RuleService::IssueStates)),
            project: self
                .offered
                .project
                .filter(|_| needs(RuleService::ProjectFiles)),
        }
    }
}

/// The failure of each project-relationship rule when the host could not build
/// the inventory.
pub(crate) fn unavailable_project(reason: &str) -> String {
    format!("project relationships are unavailable: {reason}")
}

/// The referring document's place in a project, assembled by the host before
/// evaluation (ADR 0050).
#[derive(Clone, Copy)]
pub struct ProjectRelationships<'a> {
    /// The referring document's project identity.
    pub from: &'a ArtifactRef,
    /// References extracted from the same document snapshot.
    pub references: &'a ReferenceOverlay,
    /// Lookup over the project inventory.
    pub resolver: &'a dyn ReferenceResolver,
    /// Declared whole supersession among typed records, when configured.
    pub supersession: Option<&'a crate::relationships::supersession::SupersessionOverlay>,
}
