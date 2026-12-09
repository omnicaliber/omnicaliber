//! Apply existing Markdown policies to extracted comment bodies.
use super::run_results::{Failure, RunReport};
use crate::{
    config::Config,
    plugins::protocol,
    references::{ReferenceIndex, ReferenceKind, ReferenceResolver, Resolution, Target},
};
use std::ops::Range;

/// Caller-owned language and publication policy for documentation links.
/// Implementations must return unavailable for documents or links they cannot verify.
pub trait DocumentationReferences {
    /// Confirm that the renderer covered this exact body in the source target.
    ///
    /// # Errors
    /// Returns an error when coverage is missing, stale, or unsupported.
    fn validate(&self, body: &str, from: &Target) -> Result<(), String>;

    /// Resolve a destination in this exact documentation body and source target.
    fn resolve(&self, body: &str, destination: &str, from: &Target) -> Resolution;
}

/// Source inventory and optional renderer-aware documentation resolution.
pub struct CommentReferences<'a> {
    /// Referring source file.
    pub from: &'a Target,
    /// Source-relative paths and configured symbolic references.
    pub index: &'a ReferenceIndex,
    /// Documentation links need their renderer's namespace and symbol context.
    pub documentation: Option<&'a dyn DocumentationReferences>,
}

struct Resolver<'a> {
    inputs: &'a CommentReferences<'a>,
    body: &'a str,
    documentation: bool,
}

impl ReferenceResolver for Resolver<'_> {
    fn resolve(&self, reference: &ReferenceKind, from: &Target) -> Resolution {
        if self.documentation
            && let ReferenceKind::File(destination) = reference
        {
            return self.inputs.documentation.map_or_else(
                || Resolution::Unavailable("documentation reference requires a language-aware resolver and rendered-document context".into()),
                |resolver| resolver.resolve(self.body, destination, from),
            );
        }
        self.inputs.index.resolve(reference, from)
    }
}

impl Resolver<'_> {
    fn validate(&self, document: &crate::Document<'_>) -> Result<(), String> {
        if !self.documentation {
            return Ok(());
        }
        let shortcuts = document
            .nodes()
            .iter()
            .any(|node| matches!(node.kind(), crate::NodeKind::Text(text) if text.contains('[')));
        let links = document.nodes().iter().any(|node| {
            matches!(
                node.kind(),
                crate::NodeKind::Link(_) | crate::NodeKind::Image(_)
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

    fn occurrences(&self, document: &crate::Document<'_>) -> Vec<crate::references::Reference> {
        let mut occurrences = self.inputs.index.extract(document);
        if self.documentation {
            for node in document.nodes() {
                if let crate::NodeKind::Link(link) = node.kind()
                    && link.destination.contains("::")
                    && !link.destination.contains('/')
                {
                    // Generic URI extraction interprets `crate::Item` as a scheme.
                    occurrences.push(crate::references::Reference {
                        kind: ReferenceKind::File(link.destination.to_string()),
                        span: node.span(),
                    });
                }
            }
        }
        occurrences
    }
}

/// Evaluate each comment as Markdown and retain original code-file evidence.
/// Ordinary references use the code file; documentation links require explicit policy.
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
    let provider = services.provider;
    crate::plugins::comments::validate(source, extraction)?;
    let rules = config.select(registry, &[])?;
    validate_rules(&rules)?;
    let mut selected = crate::rules::rule_ids(&rules);
    if references.is_some() && !selected.contains(&"omnicaliber/references-exist") {
        selected.push("omnicaliber/references-exist");
    }
    let mut report = super::capture::begin(source, &selected)
        .with_finding_policy(crate::execution::capture::rule_policy(&rules))
        .with_evaluation_semantics(crate::execution::evaluation_identity(&rules));
    super::capture::errors(
        &mut report,
        extraction.errors.iter().map(|error| error.clone().into()),
    );
    for comment in &extraction.comments {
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
        if body.is_empty() {
            continue;
        }
        let document = crate::Document::parse(&body);
        let resolver = references.as_ref().map(|inputs| Resolver {
            inputs,
            body: &body,
            documentation: comment.documentation,
        });
        if let Some(resolver) = &resolver
            && let Err(error) = resolver.validate(&document)
        {
            super::capture::errors(&mut report, [error.into()]);
        }
        let occurrences = resolver
            .as_ref()
            .map(|resolver| resolver.occurrences(&document));
        let reference_check = references
            .as_ref()
            .zip(occurrences.as_ref())
            .zip(resolver.as_ref())
            .map(|((inputs, occurrences), resolver)| super::ReferenceCheck {
                from: inputs.from,
                occurrences,
                resolver,
            });
        let checked =
            super::lint_document(&document, &rules, services, reference_check, cancellation).await;
        for captured in checked.artifacts() {
            if !captured.claim_analyses().is_empty() {
                report.fail(Failure {
                    extension: "comments".into(),
                    message: "comment claim overlays are unsupported".into(),
                });
            }
            for mut error in captured.execution_errors().iter().cloned() {
                if let Some(local) = &mut error.local {
                    local.artifact = crate::artifacts::evidence::Snapshot::new(source.as_bytes());
                }
                report.extend_execution_errors([error]);
            }
            for failure in captured.failures() {
                report.fail(failure.clone());
            }
            for finding in captured.findings() {
                match map_finding(source, &mappings, finding.clone()) {
                    Ok(finding) => report.push_finding(&finding.rule_id.clone(), finding),
                    Err(message) => report.fail(Failure {
                        extension: finding.rule_id.clone(),
                        message,
                    }),
                }
            }
        }
    }
    Ok(super::capture::finish(
        report,
        provider.is_some_and(crate::decisions::OpenRouter::planning),
    ))
}

fn map_finding(
    source: &str,
    mappings: &[(Range<usize>, Range<usize>)],
    mut finding: super::run_results::Diagnostic,
) -> Result<super::run_results::Diagnostic, String> {
    finding.fragments = finding
        .fragments
        .iter()
        .map(|fragment| super::capture::fragment(source, map(mappings, fragment.span.clone())?))
        .collect::<Result<_, _>>()?;
    for related in &mut finding.related {
        if let super::RelatedLocation::SameArtifact(range) = related {
            *range = map(mappings, range.clone())?;
        }
    }
    if let Some(occurrences) = finding
        .frequency
        .as_mut()
        .and_then(|frequency| frequency.occurrences.as_mut())
    {
        for occurrence in occurrences {
            for range in &mut occurrence.spans {
                *range = map(mappings, range.clone())?;
            }
        }
    }
    finding.fix = None;
    Ok(finding)
}

fn map(
    mappings: &[(Range<usize>, Range<usize>)],
    span: Range<usize>,
) -> Result<Range<usize>, String> {
    let pieces: Vec<_> = mappings
        .iter()
        .filter_map(|(derived, original)| {
            let start = span.start.max(derived.start);
            let end = span.end.min(derived.end);
            (start < end).then(|| {
                (original.start + start - derived.start)..(original.start + end - derived.start)
            })
        })
        .collect();
    Ok(pieces
        .first()
        .ok_or("comment finding has no original evidence")?
        .start..pieces.last().ok_or("missing comment evidence")?.end)
}

pub(crate) fn validate_rules(rules: &[crate::rules::Rule]) -> Result<(), String> {
    for rule in rules {
        if !rule.metadata().supports_comment_bodies {
            return Err(format!("{} is unsupported on comment bodies", rule.id()));
        }
    }
    Ok(())
}
