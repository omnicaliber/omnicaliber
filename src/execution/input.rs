//! Execute already-loaded inputs through the shared result model.
use super::{ReferenceCheck, run_results::RunReport};
use crate::{
    Document, Position,
    artifacts::{email, html, image, pdf, structured, svg, text::TextSource},
    cancellation::Cancellation,
    rules::Rule,
};

/// An input whose loading and parsing are complete.
pub enum InputDocument<'a> {
    /// Prepared PDF structure and page observations.
    Pdf(&'a pdf::Document),
    /// Extracted PDF text with original page evidence.
    PdfText(&'a pdf::text::Document),
    /// Parsed Markdown.
    Markdown(Document<'a>),
    /// Selected records from structured data.
    Structured(structured::Input<'a>),
    /// Recognized image text.
    Image(&'a image::Document),
    /// Captured website alternatives and pixels.
    Website(&'a crate::artifacts::website::Document),
    /// Parsed HTML prose.
    Html(html::Document<'a>),
    /// Parsed email content.
    Email(email::Document<'a>),
    /// Parsed SVG text and markup.
    Svg(Box<svg::Document<'a>>),
}
impl TextSource for InputDocument<'_> {
    fn resolve_evidence(
        &self,
        span: std::ops::Range<usize>,
    ) -> Result<crate::artifacts::evidence::Evidence, String> {
        match self {
            Self::Structured(document) => document.resolve_evidence(span),
            Self::Image(document) => document.resolve_evidence(span),
            Self::Markdown(document) => document.resolve_evidence(span),
            Self::Html(document) => document.resolve_evidence(span),
            Self::Email(document) => document.resolve_evidence(span),
            Self::Pdf(document) => document.resolve_evidence(span),
            Self::PdfText(document) => document.resolve_evidence(span),
            Self::Svg(document) => document.resolve_evidence(span),
            Self::Website(document) => document.resolve_evidence(span),
        }
    }

    fn original_snapshot(&self) -> Result<crate::artifacts::evidence::Snapshot, String> {
        match self {
            Self::Pdf(document) => document.original_snapshot(),
            Self::PdfText(document) => document.original_snapshot(),
            Self::Markdown(document) => document.original_snapshot(),
            Self::Structured(document) => document.original_snapshot(),
            Self::Image(document) => document.original_snapshot(),
            Self::Website(document) => document.original_snapshot(),
            Self::Html(document) => document.original_snapshot(),
            Self::Email(document) => document.original_snapshot(),
            Self::Svg(document) => document.original_snapshot(),
        }
    }
    fn source(&self) -> &str {
        match self {
            Self::Structured(document) => document.source(),
            Self::Image(document) => document.source(),
            Self::Markdown(document) => document.source(),
            Self::Html(document) => document.source(),
            Self::Email(document) => document.source(),
            Self::Pdf(document) => document.source(),
            Self::PdfText(document) => document.source(),
            Self::Svg(document) => document.source(),
            Self::Website(document) => document.source(),
        }
    }
    fn position(&self, offset: usize) -> Option<Position> {
        match self {
            Self::Structured(document) => document.position(offset),
            Self::Image(document) => document.position(offset),
            Self::Markdown(document) => document.position(offset),
            Self::Html(document) => document.position(offset),
            Self::Email(document) => document.position(offset),
            Self::Pdf(document) => document.position(offset),
            Self::PdfText(document) => document.position(offset),
            Self::Svg(document) => document.position(offset),
            Self::Website(document) => document.position(offset),
        }
    }
}

impl InputDocument<'_> {
    /// Evaluate the selected checks and retain their evidence before returning.
    pub async fn lint(
        &self,
        rules: &[Rule],
        services: super::Services<'_>,
        selection: &structured::CompiledSelection,
        references: Option<ReferenceCheck<'_>>,
        cancel: &Cancellation,
    ) -> RunReport {
        let provider = services.provider;
        if references.is_some() && !matches!(self, Self::Markdown(_)) {
            return capture_local(
                self,
                rules,
                Err("reference checks require Markdown input".into()),
            );
        }
        match self {
            Self::Structured(document) => {
                super::lint_structured(document, selection, rules, provider).await
            }
            Self::PdfText(document) => {
                crate::semantic::lint_prose_async(*document, rules, provider).await
            }
            Self::Image(document) => {
                crate::semantic::lint_prose_async(*document, rules, provider).await
            }
            Self::Markdown(document) => {
                super::lint_document(document, rules, services, references, cancel).await
            }
            Self::Website(document) => super::website::lint(document, rules, provider).await,
            Self::Svg(document) => crate::rules::svg::lint_async(document, rules, provider).await,
            Self::Pdf(document) => super::lint_pdf(document, rules),
            Self::Email(document) => capture_result(
                document,
                rules,
                crate::rules::email::evaluate(document, rules),
            ),
            Self::Html(document) => capture_result(
                document,
                rules,
                crate::rules::html::evaluate(document, rules),
            ),
        }
    }
}
fn capture_local(
    document: &impl TextSource,
    rules: &[Rule],
    result: Result<Vec<super::Finding>, String>,
) -> RunReport {
    let mut artifact = super::capture::begin(document, &crate::rules::rule_ids(rules))
        .with_finding_policy(crate::execution::capture::rule_policy(rules))
        .with_evaluation_semantics(crate::execution::evaluation_identity(rules));
    let mut sink = super::capture::CheckSink::new(document, &mut artifact);
    match result {
        Ok(findings) => sink.findings(findings),
        Err(error) => sink.error(error.into()),
    }
    super::capture::finish(artifact, false)
}

fn capture_result(
    document: &impl TextSource,
    rules: &[Rule],
    result: crate::rules::CheckResult,
) -> RunReport {
    let mut artifact = super::capture::begin(document, &crate::rules::rule_ids(rules))
        .with_finding_policy(super::capture::rule_policy(rules))
        .with_evaluation_semantics(super::evaluation_identity(rules));
    super::capture::CheckSink::new(document, &mut artifact).append(result);
    super::capture::finish(artifact, false)
}
