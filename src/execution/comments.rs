//! Apply existing Markdown policies to extracted comment bodies.
use super::run_results::{Failure, RunReport};
use crate::{
    artifacts::text::{Mappings, original_span},
    config::Config,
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
    fn validate(&self, document: &crate::artifacts::markdown::Document<'_>) -> Result<(), String> {
        if !self.documentation {
            return Ok(());
        }
        let shortcuts = document
            .nodes()
            .iter()
            .any(|node| matches!(node.kind(), crate::artifacts::markdown::NodeKind::Text(text) if text.contains('[')));
        let links = document.nodes().iter().any(|node| {
            matches!(
                node.kind(),
                crate::artifacts::markdown::NodeKind::Link(_)
                    | crate::artifacts::markdown::NodeKind::Image(_)
            )
        });
        match self.inputs.documentation {
            Some(resolver) if shortcuts || links => resolver.validate(self.body, self.inputs.from),
            None if shortcuts => {
                Err("documentation shortcuts require a language-aware resolver".into())
            }
            _ => Ok(()),
        }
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
    let provider = services.provider;
    crate::plugins::comments::validate(source, extraction)?;
    validate_rules(&rules)?;
    let mut report = super::capture::begin(source, &crate::rules::rule_ids(&rules))
        .with_finding_policy(crate::execution::capture::rule_policy(&rules))
        .with_identities(super::identity::run_identities(&rules, provider));
    super::capture::errors(
        &mut report,
        extraction.errors.iter().map(|error| error.clone().into()),
    );
    let rules = runnable(rules, references.is_some(), services, &mut report);
    let index = crate::artifacts::text::SourceIndex::default();
    let file = references
        .as_ref()
        .map(|inputs| inputs.index.within(inputs.from, source));
    let fragments = super::capture::Fragments::new(source);
    for comment in &extraction.comments {
        let (body, mappings) = body(source, comment)?;
        if body.is_empty() {
            continue;
        }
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
            && let Err(error) = resolver.validate(&document)
        {
            super::capture::errors(&mut report, [error.into()]);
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
        let rules = rules_for_body(&rules, &mappings);
        // Each body carries its own overlay, so the body's relationships
        // replace any project the caller passed for the whole file.
        let checked = super::lint_document(
            &document,
            &rules,
            super::Services {
                project: project.map(Ok),
                ..services
            },
            cancellation,
        )
        .await;
        for captured in checked.artifacts() {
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
    Ok(super::capture::finish(
        report,
        provider.is_some_and(crate::decisions::OpenRouter::planning),
    ))
}

/// The rules, with the other stage's directives moved to one comment body.
fn rules_for_body(
    rules: &[crate::rules::Rule],
    mappings: &[(Range<usize>, Range<usize>)],
) -> Vec<crate::rules::Rule> {
    let Some(other) = super::rule_executor::other_stage(rules) else {
        return rules.to_vec();
    };
    let other = std::sync::Arc::new(other.within(mappings));
    rules
        .iter()
        .map(|rule| rule.clone().with_other_stage(&other))
        .collect()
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
