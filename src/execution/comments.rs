//! Apply existing Markdown policies to extracted comment bodies.
use super::run_results::{Failure, RunReport};
use crate::{
    artifacts::text::{Mappings, TextSource, original_span},
    config::Config,
    finding_management::suppressions::Suppressions,
    plugins::protocol,
    references::{
        ArtifactRef, DocumentResolver, ReferenceIndex, ReferenceKind, ReferenceOverlay,
        ReferenceResolver, Resolution,
    },
};
use std::ops::Range;

pub use crate::plugins::comments::{Language, extract};

/// Caller-owned language and publication policy for documentation links.
/// Implementations must return unavailable for documents or links they cannot verify.
pub trait DocumentationReferences {
    /// Confirm that the renderer covered this exact body in the source target.
    ///
    /// # Errors
    /// Returns an error when coverage is missing, stale, or unsupported.
    fn validate(&self, body: &str, from: &ArtifactRef) -> Result<(), String>;

    /// Resolve a destination in this exact documentation body and source target.
    fn resolve(&self, body: &str, destination: &str, from: &ArtifactRef) -> Resolution;
}

/// Source inventory and optional renderer-aware documentation resolution.
pub struct CommentReferences<'a> {
    /// Referring source file.
    pub from: &'a ArtifactRef,
    /// The language that the file was read as, if known. Without `documentation`,
    /// `[Name]` in a Rust documentation comment is a link that can't be checked.
    pub language: Option<Language>,
    /// Source-relative paths and configured symbolic references.
    pub index: &'a ReferenceIndex,
    /// Documentation links need their renderer's namespace and symbol context.
    pub documentation: Option<&'a dyn DocumentationReferences>,
}

struct Resolver<'a> {
    /// The index, with the whole code file as the document.
    file: &'a DocumentResolver<'a>,
    inputs: &'a CommentReferences<'a>,
    body: &'a str,
    documentation: bool,
}

impl ReferenceResolver for Resolver<'_> {
    fn resolve(&self, reference: &ReferenceKind, from: &ArtifactRef) -> Resolution {
        if self.documentation
            && let ReferenceKind::File(destination) = reference
        {
            return self.inputs.documentation.map_or_else(
                || Resolution::Unavailable("documentation reference requires a language-aware resolver and rendered-document context".into()),
                |resolver| resolver.resolve(self.body, destination, from),
            );
        }
        self.file.resolve(reference, from)
    }
}

impl Resolver<'_> {
    /// The error's span, when present, is a position in the comment body.
    fn validate(
        &self,
        document: &crate::artifacts::markdown::Document<'_>,
    ) -> Result<(), super::ExecutionError> {
        use crate::artifacts::markdown::NodeKind;
        if !self.documentation {
            return Ok(());
        }
        let shortcut = document
            .nodes()
            .iter()
            .find(|node| matches!(node.kind(), NodeKind::Text(text) if text.contains('[')))
            .map(|node| {
                let span = node.span();
                // An entity can spell the bracket, so the source might not have one.
                document.source()[span.clone()]
                    .find('[')
                    .map_or(span.clone(), |offset| {
                        span.start + offset..span.start + offset + 1
                    })
            });
        let Some(resolver) = self.inputs.documentation else {
            // Rustdoc reads `[Name]` as a link. In JSDoc, brackets are types and
            // optional parameters.
            return match shortcut {
                Some(span) if self.inputs.language == Some(Language::Rust) => {
                    Err(super::ExecutionError::from(
                        "documentation shortcuts require a language-aware resolver",
                    )
                    .at(span))
                }
                _ => Ok(()),
            };
        };
        let link = document
            .nodes()
            .iter()
            .find(|node| matches!(node.kind(), NodeKind::Link(_) | NodeKind::Image(_)))
            .map(crate::artifacts::markdown::Node::span);
        let Some(first) = shortcut
            .into_iter()
            .chain(link)
            .min_by_key(|span| span.start)
        else {
            return Ok(());
        };
        resolver
            .validate(self.body, self.inputs.from)
            .map_err(|error| super::ExecutionError::from(error).at(first))
    }

    fn occurrences(
        &self,
        document: &crate::artifacts::markdown::Document<'_>,
    ) -> Vec<crate::references::Reference> {
        let mut occurrences = self.inputs.index.extract(document, self.inputs.from);
        if self.documentation {
            for node in document.nodes() {
                if let crate::artifacts::markdown::NodeKind::Link(link) = node.kind()
                    && link.destination.contains("::")
                    && !link.destination.contains('/')
                {
                    // Generic URI extraction interprets `crate::Item` as a scheme.
                    occurrences.push(crate::references::Reference {
                        kind: ReferenceKind::File(link.destination.to_string()),
                        span: node.span(),
                        image: false,
                        in_comment: false,
                    });
                }
            }
        }
        occurrences
    }
}

/// Evaluate each comment as Markdown and retain original code-file evidence.
/// With `references`, each comment body's reference overlay and the code
/// file's inventory reach the selected project-relationship rules. Ordinary
/// references use the code file; documentation links require explicit policy.
/// Syntax errors survive alongside findings from successfully extracted comments.
/// No fix is authorized across stripped comment delimiters.
///
/// # Errors
/// Rejects invalid rule configuration or malformed extraction mappings.
pub async fn lint(
    registry: &crate::rule_definition::Registry,
    source: &str,
    extraction: &protocol::ExtractedComments,
    config: &Config,
    services: super::Services<'_>,
    references: Option<CommentReferences<'_>>,
    cancellation: &crate::cancellation::Cancellation,
) -> Result<RunReport, String> {
    let rules = config.select(registry, &[])?;
    lint_rules(
        source,
        extraction,
        rules,
        services,
        references,
        cancellation,
    )
    .await
}

/// [`lint`] for rules that the host already selected.
///
/// # Errors
/// Rejects rules that don't check comment bodies and malformed extraction mappings.
pub async fn lint_rules(
    source: &str,
    extraction: &protocol::ExtractedComments,
    rules: Vec<crate::rules::Rule>,
    services: super::Services<'_>,
    references: Option<CommentReferences<'_>>,
    cancellation: &crate::cancellation::Cancellation,
) -> Result<RunReport, String> {
    let errors = extraction
        .errors
        .iter()
        .cloned()
        .map(super::ExecutionError::from)
        .collect();
    lint_extracted(
        source,
        (extraction, errors),
        rules,
        services,
        references,
        cancellation,
    )
    .await
}

/// Check a linked language while keeping parser locations outside the string-only
/// worker protocol.
///
/// # Errors
/// Rejects invalid mappings and rules that cannot read comment bodies.
pub async fn lint_native(
    source: &str,
    language: Language,
    rules: Vec<crate::rules::Rule>,
    services: super::Services<'_>,
    references: Option<CommentReferences<'_>>,
    cancellation: &crate::cancellation::Cancellation,
) -> Result<RunReport, String> {
    let native = omnicaliber_syntax::extract_comments(
        source,
        language,
        omnicaliber_syntax::DEFAULT_CONTEXT_BYTES,
    );
    lint_parsed(source, native, rules, services, references, cancellation).await
}

pub(super) async fn lint_parsed(
    source: &str,
    mut native: omnicaliber_syntax::Extraction,
    rules: Vec<crate::rules::Rule>,
    services: super::Services<'_>,
    references: Option<CommentReferences<'_>>,
    cancellation: &crate::cancellation::Cancellation,
) -> Result<RunReport, String> {
    let errors = std::mem::take(&mut native.errors)
        .into_iter()
        .filter(|_| !rules.is_empty())
        .map(|failure| {
            let error = super::ExecutionError::from(failure.message);
            match failure.span {
                Some(span) => error.at(span),
                None => error,
            }
        })
        .collect();
    let extraction = crate::plugins::comments::wire(source, native);
    lint_extracted(
        source,
        (&extraction, errors),
        rules,
        services,
        references,
        cancellation,
    )
    .await
}

async fn lint_extracted(
    source: &str,
    (extraction, errors): (&protocol::ExtractedComments, Vec<super::ExecutionError>),
    rules: Vec<crate::rules::Rule>,
    services: super::Services<'_>,
    references: Option<CommentReferences<'_>>,
    cancellation: &crate::cancellation::Cancellation,
) -> Result<RunReport, String> {
    let provider = services.provider;
    crate::plugins::comments::validate(source, extraction)?;
    validate_rules(&rules)?;
    let mut report = super::capture::begin(source, &crate::rules::rule_ids(&rules))
        .with_finding_policy(crate::execution::capture::rule_policy(&rules))
        .with_identities(super::identity::run_identities(&rules, provider));
    let fragments = super::capture::Fragments::new(source);
    super::capture::errors_in(&mut report, &fragments, errors);
    let rules = runnable(rules, references.is_some(), services, &mut report);
    let index = crate::artifacts::text::SourceIndex::default();
    let file = references
        .as_ref()
        .map(|inputs| inputs.index.within(inputs.from, source));
    let text = super::linked_source::Text::new(source);
    let suppressions = directives(&text, extraction, &rules, &fragments, &mut report)?;
    let mut checked_body = false;
    for comment in &extraction.comments {
        let (body, mappings) = body(source, comment)?;
        if body.is_empty() {
            continue;
        }
        checked_body = true;
        let document = crate::artifacts::markdown::Document::parse(&body);
        let resolver = references
            .as_ref()
            .zip(file.as_ref())
            .map(|(inputs, file)| Resolver {
                file,
                inputs,
                body: &body,
                documentation: comment.documentation,
            });
        if let Some(resolver) = &resolver
            && let Err(mut error) = resolver.validate(&document)
        {
            error.stopped = error.stopped.and_then(|mut stopped| {
                stopped.span = original_span(&mappings, stopped.span).ok()?;
                Some(stopped)
            });
            super::capture::errors_in(&mut report, &fragments, [error]);
        }
        let overlay = resolver
            .as_ref()
            .map(|resolver| ReferenceOverlay::new(&body, resolver.occurrences(&document)));
        let project = resolver
            .as_ref()
            .zip(overlay.as_ref())
            .map(|(resolver, references)| super::ProjectRelationships {
                from: resolver.inputs.from,
                references,
                resolver,
                supersession: None,
            });
        let lines = body_lines(&text, &body, &mappings)?;
        // Each body carries its own overlay, so the body's relationships
        // replace any project the caller passed for the whole file.
        let checked = super::lint_markdown(
            &document,
            &rules,
            super::Services {
                project: project.map(Ok),
                ..services
            },
            cancellation,
            Some(suppressions.for_embedded(lines)),
        )
        .await;
        for captured in checked.artifacts() {
            report.extend_selections(captured.target_selections().iter().cloned());
            if !captured.claim_analyses().is_empty() {
                report.fail(Failure::stage(
                    super::run_results::FailureSubject::Comments,
                    "comment claim overlays are unsupported",
                ));
            }
            for mut error in captured.execution_errors().iter().cloned() {
                // Like the failures below, its position is in the comment body.
                error.stopped = None;
                if let Some(local) = &mut error.local {
                    local.artifact = crate::artifacts::evidence::Snapshot::new(source.as_bytes());
                }
                report.extend_execution_errors([error]);
            }
            for failure in captured.failures() {
                report.fail(map_failure(source, &index, &mappings, failure.clone()));
            }
            report.extend_unread(map_unread(source, &index, &mappings, captured.unread())?);
            for finding in captured.findings() {
                match map_finding(&fragments, &mappings, finding.clone()) {
                    Ok(mapped) => report.push_finding(&finding.rule_id, mapped),
                    Err(message) => report.fail(Failure::rule(finding.rule_id.clone(), message)),
                }
            }
        }
    }
    let planning = provider.is_some_and(crate::decisions::OpenRouter::planning);
    if !planning {
        finalize(&text, &suppressions, &rules, checked_body, &mut report);
    }
    Ok(super::capture::finish(report, planning))
}

fn directives(
    text: &dyn TextSource,
    extraction: &protocol::ExtractedComments,
    rules: &[crate::rules::Rule],
    fragments: &super::capture::Fragments<'_>,
    report: &mut super::run_results::ArtifactAccumulator,
) -> Result<Suppressions, String> {
    let comments = super::source_text::code_comments(text.source(), extraction)?;
    let suppressions = Suppressions::from_comments(text, comments.all()).for_rules(rules);
    super::capture::errors_in(
        report,
        fragments,
        super::capture::mistakes_for(text, &suppressions, rules),
    );
    super::capture::CheckSink::new(text, report).forbidden(&suppressions);
    Ok(suppressions)
}

fn body_lines(
    text: &dyn TextSource,
    body: &str,
    mappings: &Mappings,
) -> Result<Vec<usize>, String> {
    let mut lines = Vec::new();
    for (derived, original) in mappings {
        if derived.is_empty() && derived.start == 0 {
            continue;
        }
        let first = text
            .position(original.start)
            .ok_or("invalid comment offset")?
            .line;
        let breaks = body[derived.clone()].matches('\n').count();
        lines.extend(first..=first + breaks);
    }
    Ok(lines)
}

fn finalize(
    text: &dyn TextSource,
    suppressions: &Suppressions,
    rules: &[crate::rules::Rule],
    checked_body: bool,
    report: &mut super::run_results::ArtifactAccumulator,
) {
    if !checked_body {
        for rule in rules {
            if !matches!(
                rule.executor(),
                super::rule_executor::Executor::SuppressionFinalizer(_)
            ) {
                report
                    .empty_targets
                    .insert(rule.rule_id().clone(), "no comment bodies with text");
            }
        }
    }
    let complete = report.failures().is_empty();
    let mut sink = super::capture::CheckSink::new(text, report);
    if !complete {
        sink.append(super::rule_executor::incomplete_finalizer(text, rules));
        return;
    }
    let mut unused = Vec::new();
    crate::finding_management::unused_suppression::append(
        &mut unused,
        text,
        suppressions,
        &crate::rules::rule_ids(rules),
        super::rule_executor::other_stage(rules),
    );
    for finding in &mut unused {
        finding.fix = None;
    }
    sink.findings(unused);
}

/// Join a comment's literal fragments into the Markdown body that rules read.
pub(super) fn body(
    source: &str,
    comment: &protocol::CodeComment,
) -> Result<(String, Mappings), String> {
    let mut body = String::new();
    let mut mappings = Vec::new();
    for fragment in &comment.fragments {
        let original = crate::plugins::comments::span(source, &fragment.span)?;
        if source[original.clone()] != fragment.text {
            return Err("nonliteral comment text".into());
        }
        if !body.is_empty() {
            body.push('\n');
        }
        let start = body.len();
        body.push_str(&fragment.text);
        mappings.push((start..body.len(), original));
    }
    Ok((body, mappings))
}

/// Without comment references, a project-relationship rule cannot run on any
/// body, so fail it once for the file instead of once per comment. The
/// failure says so when the host could not build the inventory. The rule might
/// have used any bare directive, so those stay unjudged.
fn runnable(
    rules: Vec<crate::rules::Rule>,
    references: bool,
    services: super::Services<'_>,
    report: &mut super::run_results::ArtifactAccumulator,
) -> Vec<crate::rules::Rule> {
    let (rules, unavailable): (Vec<_>, Vec<_>) = rules.into_iter().partition(|rule| {
        references
            || !matches!(
                rule.executor(),
                crate::execution::rule_executor::Executor::ProjectRelationships(_)
            )
    });
    let reason = services.project.and_then(Result::err).map_or_else(
        || {
            "comment bodies have no project relationships: the host supplied no comment references"
                .into()
        },
        super::unavailable_project,
    );
    for rule in &unavailable {
        report.fail(Failure::rule(rule.rule_id().clone(), reason.clone()));
    }
    if unavailable.is_empty() {
        return rules;
    }
    let mut directives = super::rule_executor::other_stage(&rules)
        .cloned()
        .unwrap_or_default();
    directives
        .failed
        .extend(unavailable.iter().map(|rule| rule.id().to_owned()));
    let directives = std::sync::Arc::new(directives);
    rules
        .into_iter()
        .map(|rule| rule.with_other_stage(&directives))
        .collect()
}

/// Move a failure from a comment body to the code file.
fn map_failure(
    source: &str,
    index: &crate::artifacts::text::SourceIndex,
    mappings: &[(Range<usize>, Range<usize>)],
    failure: Failure,
) -> Failure {
    let location = failure.location.as_ref().and_then(|location| {
        let span = original_span(mappings, location.span.clone()).ok()?;
        let position = index.position(source, span.start)?;
        Some(super::run_results::FailureLocation {
            span,
            line: position.line,
            column: position.column,
        })
    });
    Failure {
        location,
        // These positions are still relative to the comment body.
        related: Vec::new(),
        ..failure
    }
}

/// Move text that prose rules didn't read from a comment body to the code file.
fn map_unread(
    source: &str,
    index: &crate::artifacts::text::SourceIndex,
    mappings: &[(Range<usize>, Range<usize>)],
    unread: &[super::run_results::UnreadText],
) -> Result<Vec<super::run_results::UnreadText>, String> {
    unread
        .iter()
        .map(|unread| {
            let span = original_span(mappings, unread.location.span.clone())?;
            let position = index
                .position(source, span.start)
                .ok_or("invalid source position")?;
            Ok(super::run_results::UnreadText {
                location: super::run_results::FailureLocation {
                    span,
                    line: position.line,
                    column: position.column,
                },
                reason: unread.reason.clone(),
            })
        })
        .collect()
}

fn map_finding(
    source: &super::capture::Fragments<'_>,
    mappings: &[(Range<usize>, Range<usize>)],
    mut finding: super::run_results::Diagnostic,
) -> Result<super::run_results::Diagnostic, String> {
    for fragment in finding.fragments_mut() {
        *fragment = source.capture(original_span(mappings, fragment.span.clone())?)?;
    }
    for related in &mut finding.related {
        if let super::RelatedLocation::SameArtifact(range) = related {
            *range = original_span(mappings, range.clone())?;
        }
    }
    if let Some(occurrences) = finding
        .frequency
        .as_mut()
        .and_then(|frequency| frequency.occurrences.as_mut())
    {
        for occurrence in occurrences {
            for range in &mut occurrence.spans {
                *range = original_span(mappings, range.clone())?;
            }
        }
    }
    finding.fix = None;
    Ok(finding)
}

pub(crate) fn validate_rules(rules: &[crate::rules::Rule]) -> Result<(), String> {
    for rule in rules {
        if !rule.metadata().supports_comment_bodies {
            return Err(format!("{} is unsupported on comment bodies", rule.id()));
        }
    }
    Ok(())
}
