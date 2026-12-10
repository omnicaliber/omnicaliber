//! Check results and document execution. Hosts own loading and output.
use crate::cancellation::Cancellation;
use crate::references::{Reference, ReferenceResolver, Target};
use crate::rules::references::check_references;
use crate::{Document, decisions::OpenRouter, rules::Rule};

#[cfg(test)]
mod accumulation_tests;
pub mod applicability;
mod browser;
mod builtin;
#[cfg(test)]
mod capability_tests;
pub mod capture;
pub mod claim_selection;
pub mod comments;
pub mod fix;
pub mod harness;
pub mod input;
pub mod model_calls;
pub mod native;
mod plugins;
pub mod revision_capture;
pub mod rule_executor;
pub mod run_results;
pub use rule_executor::evaluation_identity;
pub mod sdk;
pub mod website;
pub use plugins::FixOutcome;

mod structured;
pub use structured::{lint_structured, lint_structured_with, lint_structured_with_collection};

mod pdf;
pub use pdf::{lint_pdf, prepare_pdf};

mod extracted_images;
pub use extracted_images::lint_extracted_images;

mod image;
pub use image::lint_image;

mod results;
pub use results::{
    AnalysisStage, ExecutionError, Finding, FindingEvidence, GroundedFinding, LocalFailureContext,
    RelatedEvidence, RelatedLocation,
};
pub use results::{FindingOrder, order_findings};

/// Inputs for the reference existence rule, captured before execution.
pub struct ReferenceCheck<'a> {
    /// Referring artifact identity and revision.
    pub from: &'a Target,
    /// Occurrences extracted from the same document snapshot.
    pub occurrences: &'a [Reference],
    /// Lookup strategy over the declared inventory.
    pub resolver: &'a dyn ReferenceResolver,
}

/// Run Markdown checks and optional references through the shared capture model.
pub async fn lint_document(
    document: &Document<'_>,
    rules: &[Rule],
    services: Services<'_>,
    references: Option<ReferenceCheck<'_>>,
    cancel: &Cancellation,
) -> run_results::RunReport {
    let mut selected = crate::rules::rule_ids(rules);
    if references.is_some() && !selected.contains(&"omnicaliber/references-exist") {
        selected.push("omnicaliber/references-exist");
    }
    let mut artifact = capture::begin(document, &selected)
        .with_finding_policy(crate::execution::capture::rule_policy(rules))
        .with_evaluation_semantics(crate::execution::evaluation_identity(rules));
    let mut sink = capture::CheckSink::new(document, &mut artifact);
    crate::semantic::evaluate_markdown(document, rules, services, cancel, &mut sink).await;
    if let Some(check) = references {
        sink.append(check_references(
            "omnicaliber/references-exist",
            document,
            check.from,
            check.occurrences,
            check.resolver,
        ));
    }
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
}

impl<'a> Services<'a> {
    /// Supply a model provider; other services remain absent.
    #[must_use]
    pub fn new(provider: Option<&'a OpenRouter>) -> Self {
        Self {
            provider,
            #[cfg(not(target_arch = "wasm32"))]
            urls: None,
        }
    }
}
