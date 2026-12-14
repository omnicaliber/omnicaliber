//! Check results and document execution. Hosts own loading and output.
use crate::cancellation::Cancellation;
use crate::references::{ArtifactRef, ReferenceOverlay, ReferenceResolver};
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
#[cfg(not(target_arch = "wasm32"))]
mod host_run;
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
pub mod revision_capture;
pub mod rule_executor;
pub mod run_results;
pub use identity::{Identities, evaluation_identities};
pub mod sdk;
mod source_text;
pub use source_text::lint_source_text;
#[cfg(not(target_arch = "wasm32"))]
pub mod views;
#[cfg(not(target_arch = "wasm32"))]
mod worker_stage;
#[cfg(not(target_arch = "wasm32"))]
pub use worker_stage::WorkerInputs;
pub mod website;
#[cfg(not(target_arch = "wasm32"))]
pub use host_run::FixOutcome;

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
    let mut artifact = capture::begin(document, &crate::rules::rule_ids(rules))
        .with_finding_policy(crate::execution::capture::rule_policy(rules))
        .with_identities(identity::run_identities(rules, services.provider));
    let mut sink = capture::CheckSink::new(document, &mut artifact);
    crate::semantic::evaluate_markdown(document, rules, services, cancel, &mut sink).await;
    capture::finish(
        artifact,
        services.provider.is_some_and(OpenRouter::planning),
    )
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
