//! Execute already-loaded inputs through the shared result model.
use super::run_results::{ArtifactAccumulator, Completion, Failure, FailureSubject, RunReport};
use crate::{
    artifacts::markdown::{self, Document, Position},
    artifacts::{email, evidence::Snapshot, html, image, pdf, structured, svg, text::TextSource},
    cancellation::Cancellation,
    formats::Format,
    rules::{Rule, catalog::Analysis},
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

/// Parse a text format's document view.
///
/// # Errors
/// Reports malformed input and formats that have no text document.
pub fn parse_text<'a>(
    format: Format,
    source: &'a str,
    rules: &[Rule],
) -> Result<InputDocument<'a>, String> {
    match format {
        Format::Email => email::Document::parse(source).map(InputDocument::Email),
        Format::Json => structured::Document::parse_json(source)
            .map(structured::Input::from_document)
            .map(InputDocument::Structured),
        Format::Yaml => structured::Document::parse_yaml(source)
            .map(structured::Input::from_document)
            .map(InputDocument::Structured),
        Format::Csv => Ok(InputDocument::Structured(structured::Input::parse_csv(
            source,
        ))),
        Format::Jsonl => Ok(InputDocument::Structured(structured::Input::parse_jsonl(
            source,
        ))),
        Format::Svg => svg::Document::parse(source)
            .map(Box::new)
            .map(InputDocument::Svg),
        Format::Html => html::Document::parse(source)
            .map(InputDocument::Html)
            .map_err(|error| error.to_string()),
        Format::Markdown => {
            let document = if rules
                .iter()
                .any(|rule| rule.metadata().analysis() == Analysis::MarkdownMetadata)
            {
                markdown::Document::parse_with_front_matter(source)
                    .map_err(|error| error.to_string())?
            } else {
                markdown::Document::parse(source)
            };
            Ok(InputDocument::Markdown(document))
        }
        Format::Mdx => markdown::Document::parse_mdx(source)
            .map(InputDocument::Markdown)
            .map_err(|error| error.to_string()),
        Format::Pdf
        | Format::Docx
        | Format::Image
        | Format::Website
        | Format::Text
        | Format::Toml
        | Format::Audio
        | Format::Code(_)
        | Format::Configured(_) => Err(format!("{} input has no text document", format.name())),
    }
}

/// Report input that no view could read, for a host that combines it with the
/// results of rules that don't need a view. With no rule to fail, the input
/// itself carries the error.
#[must_use]
pub fn unreadable(bytes: Option<&[u8]>, rules: &[Rule], message: &str) -> RunReport {
    let mut artifact = failed_input(bytes, rules, message);
    if rules.is_empty() {
        artifact.fail(Failure::stage(FailureSubject::Input, message.to_owned()));
    }
    RunReport::new(vec![artifact.finish()], false)
}

/// Report malformed front matter, or malformed MDX that hides it, once, instead of for
/// each rule that needs the file or needs a type that it might declare. `untyped` has the reasons that the file's
/// type is unknown, each of which ends with its cause.
#[must_use]
pub fn one_front_matter_failure<'a>(
    mut report: RunReport,
    format: Format,
    source: &str,
    untyped: impl IntoIterator<Item = &'a str>,
) -> RunReport {
    if !matches!(format, Format::Markdown | Format::Mdx) {
        return report;
    }
    let mut untyped = untyped.into_iter().peekable();
    let front_matter = markdown::front_matter::parse(source).err();
    let error = match front_matter {
        Some(error) => Some(error.to_string()),
        // Parse the whole file again only if something failed.
        None if format == Format::Mdx
            && (untyped.peek().is_some() || report.completion() == Completion::Partial) =>
        {
            let document = markdown::Document::parse_mdx(source);
            document.err().map(|error| error.to_string())
        }
        None => None,
    };
    if let Some(error) = error {
        let mut causes = vec![error.as_str()];
        for reason in untyped {
            if reason.ends_with(&error) {
                causes.push(reason);
            }
        }
        report.fail_input_once(&error, &causes);
    }
    report
}

/// Fail each rule for the same reason, against the snapshot of `bytes`.
pub(super) fn failed_input(
    bytes: Option<&[u8]>,
    rules: &[Rule],
    message: &str,
) -> ArtifactAccumulator {
    let mut artifact = ArtifactAccumulator::new(
        "<input>".into(),
        "unevaluated",
        rules.iter().map(|rule| rule.rule_id().clone()).collect(),
    )
    .with_identities(super::evaluation_identities(rules));
    if let Some(bytes) = bytes {
        artifact.capture_snapshot(Snapshot::new(bytes));
    }
    for rule in rules {
        artifact.fail(Failure::rule(rule.rule_id().clone(), message.to_owned()));
    }
    artifact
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
        cancel: &Cancellation,
    ) -> RunReport {
        let provider = services.provider;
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
                super::lint_document(document, rules, services, cancel).await
            }
            Self::Website(document) => super::website::lint(document, rules, provider).await,
            Self::Svg(document) => super::lint_svg(document, rules, provider).await,
            Self::Pdf(document) => super::lint_pdf(document, rules),
            Self::Email(document) => super::lint_email(document, rules),
            Self::Html(document) => super::lint_html(document, rules),
        }
    }
}
