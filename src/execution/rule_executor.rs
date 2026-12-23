//! Capability-specific adapters for prepared rules.
use std::{future::Future, pin::Pin, sync::Arc};

use crate::{
    artifacts::markdown::Document,
    artifacts::{
        email,
        email_addresses::{EmailAddressArtifact, EmailAddressFacts},
        headings::HeadingArtifact,
        html, pdf,
        prose::ProseError,
        structured, svg,
        text::{ProseArtifact, TextSource},
        website,
    },
    cancellation::Cancellation,
    decisions::{DecisionOutcome, OpenRouter},
    finding_management::{suppressions::Suppressions, unused_suppression::OtherStage},
    rule_definition::ProseCheck,
    rules::{CheckResult, catalog::Analysis},
    visual::{Image, VisualFinding},
};

/// Inline asynchronous evaluation. Cross-thread scheduling must additionally require `Send`.
/// Browser transports and borrowed source adapters are allowed to remain local.
pub type RuleFuture<'a, T> = Pin<Box<dyn Future<Output = T> + 'a>>;
/// Complete heading facts and their original source.
pub type HeadingsCheck =
    dyn Fn(&dyn HeadingArtifact, &dyn TextSource, &Suppressions) -> CheckResult + Send + Sync;
/// A check over a document's email addresses. The host reports the facts'
/// gaps and unread regions, so the check doesn't have to.
pub type EmailAddressesCheck =
    dyn Fn(&EmailAddressFacts, &dyn TextSource, &Suppressions) -> CheckResult + Send + Sync;
/// A synchronous Markdown check with shared suppression bookkeeping.
pub type MarkdownCheck = dyn for<'a> Fn(&Document<'a>, &Suppressions) -> CheckResult + Send + Sync;
/// A check over one source file's facts and the files its comments link
/// (ADR 0052).
pub type LinkedSourceCheck = dyn for<'a> Fn(
        &crate::execution::linked_source::SourceFile<'a>,
        &'a dyn crate::execution::linked_source::LinkedFiles,
        &Suppressions,
    ) -> CheckResult
    + Send
    + Sync;
/// A check over one source file's facts and the files its comments link
/// that awaits host services, such as model judgments or issue lookups.
pub type AsyncLinkedSourceCheck = dyn for<'a> Fn(
        &'a crate::execution::linked_source::SourceFile<'a>,
        &'a dyn crate::execution::linked_source::LinkedFiles,
        super::Services<'a>,
        &'a Cancellation,
        &'a Suppressions,
    ) -> RuleFuture<'a, CheckResult>
    + Send
    + Sync;
/// A check over the text of a file as written. The host drops the findings that
/// the file's directives hide.
pub type SourceTextCheck = dyn Fn(&dyn TextSource) -> CheckResult + Send + Sync;
/// A check over one source file's own facts. It can't reach another file.
pub type SourceFileCheck = dyn for<'a> Fn(&crate::execution::linked_source::SourceFile<'a>, &Suppressions) -> CheckResult
    + Send
    + Sync;
/// A check over one source file's own facts that awaits host services. The
/// services never include project relationships.
pub type AsyncSourceFileCheck = dyn for<'a> Fn(
        &'a crate::execution::linked_source::SourceFile<'a>,
        super::Services<'a>,
        &'a Cancellation,
        &'a Suppressions,
    ) -> RuleFuture<'a, CheckResult>
    + Send
    + Sync;
/// A Markdown check over the project relationships the host assembled for it.
pub type ProjectRelationshipsCheck = dyn for<'a> Fn(
        &Document<'a>,
        crate::execution::ProjectRelationships<'a>,
        &Suppressions,
    ) -> CheckResult
    + Send
    + Sync;
/// An asynchronous prose check over the original mapped artifact.
pub type AsyncProseCheck = dyn for<'a> Fn(
        &'a dyn ProseArtifact,
        Option<&'a OpenRouter>,
        &'a Suppressions,
    ) -> RuleFuture<'a, CheckResult>
    + Send
    + Sync;
/// An asynchronous Markdown check with explicit cancellation and services. The
/// services never include project relationships, which have their own stage.
pub type AsyncMarkdownCheck = dyn for<'a> Fn(
        &'a Document<'a>,
        super::Services<'a>,
        &'a Cancellation,
        &'a Suppressions,
    ) -> RuleFuture<'a, CheckResult>
    + Send
    + Sync;
/// A synchronous HTML check.
pub type HtmlCheck =
    dyn for<'a> Fn(&html::Document<'a>, &Suppressions) -> CheckResult + Send + Sync;
/// A synchronous email check.
pub type EmailCheck =
    dyn for<'a> Fn(&email::Document<'a>, &Suppressions) -> CheckResult + Send + Sync;
/// A check over explicitly prepared PDF observations.
pub type PdfCheck = dyn Fn(&pdf::Document) -> CheckResult + Send + Sync;
/// A synchronous SVG markup check.
pub type SvgCheck = dyn for<'a> Fn(&svg::Document<'a>, &Suppressions) -> CheckResult + Send + Sync;
/// An asynchronous SVG check, including rendering when declared.
pub type AsyncSvgCheck = dyn for<'a> Fn(
        &'a svg::Document<'a>,
        Option<&'a OpenRouter>,
        &'a Suppressions,
    ) -> RuleFuture<'a, CheckResult>
    + Send
    + Sync;
/// A check over decoded pixels; OCR is a separate analysis capability.
pub type ImagePixelCheck = dyn for<'a> Fn(
        &'a Image,
        Option<&'a OpenRouter>,
    )
        -> RuleFuture<'a, Result<DecisionOutcome<Vec<VisualFinding>>, super::ExecutionError>>
    + Send
    + Sync;
/// A check over captured image alternatives and page context.
pub type WebsiteCheck = dyn for<'a> Fn(&'a website::Document, Option<&'a OpenRouter>) -> RuleFuture<'a, CheckResult>
    + Send
    + Sync;
/// A check over one selected structured record.
pub type RecordCheckCallback = dyn for<'a> Fn(&structured::Record<'a>) -> CheckResult + Send + Sync;
/// A check over a complete selected population.
pub type CollectionCheckCallback =
    dyn for<'a> Fn(&[structured::Record<'a>]) -> CheckResult + Send + Sync;

/// A finite set of input shapes; adding a rule to an existing shape adds no dispatch arm.
#[derive(Clone)]
pub enum Executor {
    /// Prepared synchronous prose policy.
    Prose(Arc<dyn ProseCheck>),
    /// Ordered complete heading facts.
    Headings(Arc<HeadingsCheck>),
    /// Email addresses in prose, links, and code.
    EmailAddresses(Arc<EmailAddressesCheck>),
    /// Markdown structure or metadata.
    Markdown(Arc<MarkdownCheck>),
    /// Prose with asynchronous host services.
    AsyncProse(Arc<AsyncProseCheck>),
    /// Markdown with asynchronous host services.
    AsyncMarkdown(Arc<AsyncMarkdownCheck>),
    /// HTML structure.
    Html(Arc<HtmlCheck>),
    /// Email structure.
    Email(Arc<EmailCheck>),
    /// Prepared PDF observations.
    Pdf {
        /// Analysis that must complete before evaluation.
        capability: pdf::Capability,
        /// Prepared evaluator for those observations.
        check: Arc<PdfCheck>,
    },
    /// SVG markup.
    Svg(Arc<SvgCheck>),
    /// Rendered SVG judgments.
    AsyncSvg(Arc<AsyncSvgCheck>),
    /// Decoded image pixels.
    ImagePixels(Arc<ImagePixelCheck>),
    /// Captured image alternatives and context.
    Website(Arc<WebsiteCheck>),
    /// Individual records.
    Record(Arc<RecordCheckCallback>),
    /// Selected record population.
    Collection(Arc<CollectionCheckCallback>),
    /// Engine-owned suppression consumption finalization, with what another
    /// stage did with the same file's directives.
    SuppressionFinalizer(Option<Arc<OtherStage>>),
    /// Markdown against project relationships the host assembled (ADR 0050).
    ProjectRelationships(Arc<ProjectRelationshipsCheck>),
    /// A source file's facts and the files its comments link (ADR 0052).
    LinkedSource(Arc<LinkedSourceCheck>),
    /// Model judgments over a source file and the files its comments link.
    AsyncLinkedSource(Arc<AsyncLinkedSourceCheck>),
    /// A source file's own facts.
    SourceFile(Arc<SourceFileCheck>),
    /// A source file's own facts with asynchronous host services.
    AsyncSourceFile(Arc<AsyncSourceFileCheck>),
    /// The text of a file as written.
    SourceText(Arc<SourceTextCheck>),
    /// The suppression directives in a file, wherever its rules read them.
    Suppressions(crate::rule_definition::PreparedSuppressionCheck),
}

/// A prepared type fixes its input stage before the factory is executed.
///
/// A pixel evaluator cannot satisfy a prose factory's prepared type:
/// ```compile_fail
/// use omnicaliber_core::execution::rule_executor::{PreparedImagePixels, PreparedProse};
/// fn prose_factory(pixels: PreparedImagePixels) -> PreparedProse {
///     pixels
/// }
/// ```
pub trait PreparedExecutor: Send + Sync + 'static {
    /// Analyses accepted by this prepared input interface.
    fn supports(analysis: Analysis) -> bool;
    /// Whether this interface returns an asynchronous evaluation future.
    fn asynchronous() -> bool;
    /// Whether this input stage consumes shared occurrence policies.
    #[must_use]
    fn consumes_occurrences() -> bool {
        false
    }
    /// Whether the host gives this stage the contents of files other than the
    /// checked one, or results that depend on them. Its rules must declare
    /// [`Locality::Project`](crate::rules::Locality::Project).
    fn reads_other_files() -> bool;
    /// Erase the prepared type only after its stage has been validated.
    fn into_executor(self) -> Executor;
}

macro_rules! prepared_stage {
    ($name:ident, $variant:ident, $check:ty, $asynchronous:literal, $occurrences:literal, $other_files:literal, $($analysis:pat_param)|+) => {
        #[doc = concat!("Prepared ", stringify!($variant), " input stage.")]
        #[derive(Clone)]
        pub struct $name(#[doc = "Prepared evaluator for this input shape."] pub Arc<$check>);
        impl PreparedExecutor for $name {
            fn supports(analysis: Analysis) -> bool { matches!(analysis, $($analysis)|+) }
            fn asynchronous() -> bool { $asynchronous }
            fn consumes_occurrences() -> bool { $occurrences }
            fn reads_other_files() -> bool { $other_files }
            fn into_executor(self) -> Executor { Executor::$variant(self.0) }
        }
    };
}
prepared_stage!(
    PreparedProse,
    Prose,
    dyn ProseCheck,
    false,
    true,
    false,
    Analysis::Prose
);
prepared_stage!(
    PreparedHeadings,
    Headings,
    HeadingsCheck,
    false,
    false,
    false,
    Analysis::Headings
);
prepared_stage!(
    PreparedEmailAddresses,
    EmailAddresses,
    EmailAddressesCheck,
    false,
    false,
    false,
    Analysis::EmailAddresses
);
prepared_stage!(
    PreparedMarkdown,
    Markdown,
    MarkdownCheck,
    false,
    false,
    false,
    Analysis::MarkdownStructure | Analysis::MarkdownMetadata
);
prepared_stage!(
    PreparedAsyncProse,
    AsyncProse,
    AsyncProseCheck,
    true,
    false,
    false,
    Analysis::Prose
);
prepared_stage!(
    PreparedAsyncMarkdown,
    AsyncMarkdown,
    AsyncMarkdownCheck,
    true,
    false,
    false,
    Analysis::MarkdownStructure | Analysis::MarkdownMetadata
);
prepared_stage!(
    PreparedProjectRelationships,
    ProjectRelationships,
    ProjectRelationshipsCheck,
    true,
    false,
    true,
    Analysis::MarkdownStructure
);
prepared_stage!(
    PreparedHtml,
    Html,
    HtmlCheck,
    false,
    false,
    false,
    Analysis::Html
);
prepared_stage!(
    PreparedEmail,
    Email,
    EmailCheck,
    false,
    false,
    false,
    Analysis::Email
);
prepared_stage!(
    PreparedSvg,
    Svg,
    SvgCheck,
    false,
    false,
    false,
    Analysis::Svg
);
prepared_stage!(
    PreparedAsyncSvg,
    AsyncSvg,
    AsyncSvgCheck,
    true,
    false,
    false,
    Analysis::SvgPixels
);
prepared_stage!(
    PreparedImagePixels,
    ImagePixels,
    ImagePixelCheck,
    true,
    false,
    false,
    Analysis::ImagePixels
);
prepared_stage!(
    PreparedLinkedSource,
    LinkedSource,
    LinkedSourceCheck,
    false,
    false,
    true,
    Analysis::LinkedSource
);
prepared_stage!(
    PreparedAsyncLinkedSource,
    AsyncLinkedSource,
    AsyncLinkedSourceCheck,
    true,
    false,
    true,
    Analysis::LinkedSource
);
prepared_stage!(
    PreparedSourceFile,
    SourceFile,
    SourceFileCheck,
    false,
    false,
    false,
    Analysis::LinkedSource
);
prepared_stage!(
    PreparedAsyncSourceFile,
    AsyncSourceFile,
    AsyncSourceFileCheck,
    true,
    false,
    false,
    Analysis::LinkedSource
);
prepared_stage!(
    PreparedSourceText,
    SourceText,
    SourceTextCheck,
    false,
    false,
    false,
    Analysis::SourceText
);
prepared_stage!(
    PreparedWebsite,
    Website,
    WebsiteCheck,
    true,
    false,
    true,
    Analysis::ImageAlt
);
prepared_stage!(
    PreparedRecord,
    Record,
    RecordCheckCallback,
    false,
    false,
    false,
    Analysis::Structured
);
prepared_stage!(
    PreparedCollection,
    Collection,
    CollectionCheckCallback,
    false,
    false,
    false,
    Analysis::Structured
);

/// Prepared PDF stage and its explicit prerequisite analysis.
#[derive(Clone)]
pub struct PreparedPdf {
    /// Required completed PDF analysis.
    pub capability: pdf::Capability,
    /// Evaluator consuming that analysis.
    pub check: Arc<PdfCheck>,
}
impl PreparedExecutor for PreparedPdf {
    fn supports(analysis: Analysis) -> bool {
        analysis == Analysis::Pdf
    }
    fn asynchronous() -> bool {
        false
    }
    fn reads_other_files() -> bool {
        false
    }
    fn into_executor(self) -> Executor {
        Executor::Pdf {
            capability: self.capability,
            check: self.check,
        }
    }
}

impl PreparedExecutor for crate::rule_definition::PreparedSuppressionFinalizer {
    fn supports(analysis: Analysis) -> bool {
        analysis == Analysis::Prose
    }
    fn asynchronous() -> bool {
        false
    }
    // Whether a directive was used depends on the other rules' findings, and
    // those rules can read other files.
    fn reads_other_files() -> bool {
        true
    }
    fn into_executor(self) -> Executor {
        Executor::SuppressionFinalizer(None)
    }
}

impl PreparedExecutor for crate::rule_definition::PreparedSuppressionCheck {
    fn supports(analysis: Analysis) -> bool {
        analysis == Analysis::SourceText
    }
    fn asynchronous() -> bool {
        false
    }
    fn reads_other_files() -> bool {
        false
    }
    fn into_executor(self) -> Executor {
        Executor::Suppressions(self)
    }
}

impl Executor {
    /// Whether an executor implements the descriptor's declared analysis.
    #[must_use]
    pub fn supports(&self, analysis: Analysis) -> bool {
        matches!(
            (self, analysis),
            (
                Self::Prose(_) | Self::AsyncProse(_) | Self::SuppressionFinalizer(_),
                Analysis::Prose
            ) | (Self::Headings(_), Analysis::Headings)
                | (Self::EmailAddresses(_), Analysis::EmailAddresses)
                | (
                    Self::Markdown(_) | Self::AsyncMarkdown(_),
                    Analysis::MarkdownStructure | Analysis::MarkdownMetadata
                )
                | (Self::ProjectRelationships(_), Analysis::MarkdownStructure)
                | (Self::Html(_), Analysis::Html)
                | (Self::Email(_), Analysis::Email)
                | (Self::Pdf { .. }, Analysis::Pdf)
                | (Self::Svg(_), Analysis::Svg)
                | (Self::AsyncSvg(_), Analysis::SvgPixels)
                | (Self::ImagePixels(_), Analysis::ImagePixels)
                | (Self::Website(_), Analysis::ImageAlt)
                | (Self::Record(_) | Self::Collection(_), Analysis::Structured)
                | (
                    Self::LinkedSource(_)
                        | Self::AsyncLinkedSource(_)
                        | Self::SourceFile(_)
                        | Self::AsyncSourceFile(_),
                    Analysis::LinkedSource
                )
                | (
                    Self::SourceText(_) | Self::Suppressions(_),
                    Analysis::SourceText
                )
        )
    }

    /// Whether this prepared stage awaits host services.
    #[must_use]
    pub const fn asynchronous(&self) -> bool {
        matches!(
            self,
            Self::AsyncProse(_)
                | Self::AsyncMarkdown(_)
                | Self::AsyncSvg(_)
                | Self::ImagePixels(_)
                | Self::Website(_)
                | Self::ProjectRelationships(_)
                | Self::AsyncLinkedSource(_)
                | Self::AsyncSourceFile(_)
        )
    }

    /// Whether this stage receives other files' contents, or results that
    /// depend on them.
    #[must_use]
    pub const fn reads_other_files(&self) -> bool {
        matches!(
            self,
            Self::ProjectRelationships(_)
                | Self::LinkedSource(_)
                | Self::AsyncLinkedSource(_)
                // A capture's manifest and images sit beside the checked file.
                | Self::Website(_)
                | Self::SuppressionFinalizer(_)
        )
    }
}

/// Adapt a fallible source-mapped check without dropping failures.
#[must_use]
pub fn mapped(result: Result<Vec<super::Finding>, ProseError>) -> CheckResult {
    match result {
        Ok(findings) => CheckResult {
            findings,
            ..CheckResult::default()
        },
        Err(error) => CheckResult {
            errors: vec![error.to_string().into()],
            ..CheckResult::default()
        },
    }
}

/// Each selected rule once, in selection order. Every runner iterates through this
/// so duplicate selections evaluate once.
pub(crate) fn distinct(rules: &[crate::rules::Rule]) -> impl Iterator<Item = &crate::rules::Rule> {
    let mut seen = std::collections::HashSet::new();
    rules.iter().filter(move |rule| seen.insert(rule.id()))
}

/// Run a check over a document's email addresses and keep what the adapter
/// couldn't read.
pub(crate) fn email_addresses(
    check: &EmailAddressesCheck,
    document: &(impl EmailAddressArtifact + TextSource),
    suppressions: &Suppressions,
) -> CheckResult {
    let facts = document.email_addresses();
    let mut result = check(&facts, document, suppressions);
    result.unread.extend_from_slice(facts.unread());
    result.errors.extend(facts.gaps().iter().map(|gap| {
        super::ExecutionError::from(format!("email addresses not read: {}", gap.reason))
            .at(gap.span.clone())
    }));
    result
}

pub(crate) fn attribute(
    result: CheckResult,
    document: &(impl TextSource + ?Sized),
    id: &str,
) -> CheckResult {
    let mut result = bind_identity(result, id);
    for error in &mut result.errors {
        if error.context.is_none()
            && error.local.is_none()
            && let Ok(artifact) = document.original_snapshot()
        {
            error.local = Some(super::LocalFailureContext {
                artifact,
                stage: super::AnalysisStage::Evaluation,
                rule_ids: vec![id.to_owned()],
            });
        }
    }
    result
}

pub(crate) fn bind_identity(mut result: CheckResult, id: &str) -> CheckResult {
    let mut findings = Vec::with_capacity(result.findings.len());
    for finding in result.findings {
        if finding.rule_id.as_str() == id {
            findings.push(finding);
        } else {
            result.errors.push(
                format!(
                    "evaluator emitted a finding for another rule: {}",
                    finding.rule_id
                )
                .into(),
            );
        }
    }
    result.findings = findings;
    result
}

/// What another stage did with the directives that these rules finalize.
pub(crate) fn other_stage(rules: &[crate::rules::Rule]) -> Option<&OtherStage> {
    rules.iter().find_map(|rule| match rule.executor() {
        Executor::SuppressionFinalizer(other) => other.as_deref(),
        _ => None,
    })
}

/// Diagnostic for directives left unjudged when a selected check fails.
pub const INCOMPLETE_FINALIZATION: &str = "suppression finalization requires complete evaluation of selected checks; directives remain unjudged";

pub(crate) fn incomplete_finalizer(
    document: &(impl TextSource + ?Sized),
    rules: &[crate::rules::Rule],
) -> CheckResult {
    let mut result = CheckResult::default();
    for rule in rules
        .iter()
        .filter(|rule| matches!(rule.executor(), Executor::SuppressionFinalizer(_)))
    {
        result.merge(attribute(
            CheckResult {
                errors: vec![INCOMPLETE_FINALIZATION.into()],
                ..CheckResult::default()
            },
            document,
            rule.id(),
        ));
    }
    result
}
