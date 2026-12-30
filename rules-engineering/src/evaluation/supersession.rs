//! Stale references to wholly superseded records, over host-assembled project
//! relationships (ADR 0050).
use std::collections::BTreeSet;
use std::ops::Range;

use omnicaliber_core::{
    artifacts::markdown::Document,
    execution::{
        ExecutionError, Finding, FindingOrder as _, ProjectRelationships, RelatedLocation,
    },
    finding_management::suppressions::Suppressions,
    references::{ReferenceKind, Resolution},
    relationships::{
        DependencyScope, Direction, EdgeKind, NodeRef, Relationship, RelationshipGraph,
        RelationshipSelector,
    },
    rule_id::RuleId,
    rules::CheckResult,
};

use crate::stale_adr_reference::ID;

/// Report each reference to a wholly superseded record, anchored at the
/// reference. A reference whose chain ends at a record with an unreadable or
/// unresolvable field is an execution failure instead, because that record's
/// replacement is unknown. References that resolve to no record are left to the
/// reference existence check. Unavailable and ambiguous resolutions that could
/// name a record are errors, because that check may not be selected.
#[must_use]
pub fn check(
    document: &Document<'_>,
    project: ProjectRelationships<'_>,
    suppressions: &Suppressions,
) -> CheckResult {
    let mut report = CheckResult::default();
    let Some(overlay) = project.supersession else {
        report
            .errors
            .push("the project inputs declare no supersession".into());
        return report;
    };
    let mut builder = overlay.builder();
    let referrer = NodeRef::artifact(project.from.clone());
    builder.add_node(referrer.clone());
    let mut record_links = Vec::new();
    for reference in project.references.occurrences() {
        // This rule doesn't check comments in source files either.
        if reference.in_comment {
            continue;
        }
        if document.source_text(reference.span.clone()).is_none() {
            report.errors.push("invalid reference source span".into());
            continue;
        }
        let at = reference.span.start;
        match project
            .resolver
            .resolve(&without_fragment(&reference.kind), project.from)
        {
            // A document cannot cite a newer version of itself, so self-links
            // and same-page anchors are never stale.
            Resolution::Resolved(target) if &target == project.from => {}
            Resolution::Resolved(target) if overlay.contains(&target) => {
                builder.add_edge(
                    referrer.clone(),
                    NodeRef::artifact(target.clone()),
                    EdgeKind::REFERENCES,
                    Some(reference.span.clone()),
                );
                record_links.push((reference.span.clone(), target));
            }
            Resolution::Ambiguous(targets) if targets.iter().any(|t| overlay.contains(t)) => {
                report.errors.push(
                    format!("reference at byte {at} names several targets, including a record")
                        .into(),
                );
            }
            Resolution::Unavailable(reason) => report
                .errors
                .push(format!("reference at byte {at}: {reason}").into()),
            Resolution::Resolved(_)
            | Resolution::Directory { .. }
            | Resolution::Missing(_)
            | Resolution::MissingFragment(_)
            | Resolution::Ambiguous(_) => {}
        }
    }
    let graph = builder.build();
    let mut unresolved = BTreeSet::new();
    for (span, target) in &record_links {
        let referenced = NodeRef::artifact(target.clone());
        // A record with an error has no successor, so it can only be a chain's
        // head and never sits inside a cycle. `stale_references` reports
        // cyclic chains as malformed.
        let Ok(head) = graph.chain_head(&referenced, &EdgeKind::SUPERSEDES, Direction::Incoming)
        else {
            continue;
        };
        if let Some(error) = overlay.error(&head.artifact) {
            report.errors.push(
                ExecutionError::from(format!(
                    "{:?}/{:?} field {:?}: {error}",
                    head.artifact.project, head.artifact.path, overlay.field
                ))
                .at(span.clone()),
            );
            unresolved.insert(span.start);
        }
    }
    report.findings = stale_references(&graph)
        .into_iter()
        .map(|result| result.finding)
        .filter(|finding| {
            !unresolved.contains(&finding.span.start)
                && !suppressions.suppressed(document, finding.rule_id.as_str(), finding.span.start)
        })
        .collect();
    report
}

/// The anchor of a relationship finding, as the primary span in the referrer's
/// snapshot. An edge with no recorded anchor addresses the whole referrer
/// artifact, the empty-at-zero span the evidence layer grounds as
/// `WholeArtifact` precision.
fn referrer_span(anchor: Option<&Range<usize>>) -> Range<usize> {
    anchor.cloned().unwrap_or(0..0)
}

/// Find references that point at a superseded ADR instead of its current
/// version, as [`Finding`]s on the normal finding path.
///
/// For every `References` edge, this resolves the referenced ADR's `Supersedes`
/// `chain_head`; when the head differs from the
/// referenced ADR, the reference is stale. The finding is anchored at the
/// reference occurrence in the referrer's snapshot (its primary span) and names
/// the superseded ADR and the current head as cross-artifact related locations.
/// A malformed chain (cycle or fork) becomes its own finding (a distinct
/// `finding_code`) anchored at the same reference, so one broken chain cannot
/// suppress a well-formed finding. This preserves the separation between
/// stale and malformed in [ADR 0016](../../../docs/decisions/0016-relationship-overlay.md),
/// now on the finding path
/// ([ADR 0022](../../../docs/decisions/0022-relationship-check-contract.md)).
///
/// Each finding is paired with its referrer, because a `Finding` span is
/// relative to the referrer's snapshot and does not name that snapshot. Findings
/// are deduplicated by `(referrer, span, finding_code, message)`: the same reference
/// occurrence reported twice collapses, but two distinct referrers that
/// reference the same ADR at an equal anchor stay distinct. Results are ordered
/// by referrer, then by finding order.
///
/// This is a **presence** rule: a supersession that is in the overlay is a true
/// finding regardless of completeness, so it does not consult
/// `ResolvedContext::is_complete`. The deciding context (the chain head) is an
/// unbounded number of `Supersedes` hops from the referenced ADR, which is why a
/// single `References` hop cannot decide it.
#[must_use]
pub fn stale_references(graph: &RelationshipGraph) -> Vec<ReferrerFinding> {
    let selector = RelationshipSelector {
        relationship: Relationship::ChainHead {
            kind: EdgeKind::SUPERSEDES,
            direction: Direction::Incoming,
        },
        scope: DependencyScope::Project,
    };
    let mut findings = Vec::new();
    let mut seen = BTreeSet::new();
    for edge in graph.edges(&EdgeKind::REFERENCES) {
        let (referrer, referenced) = (edge.source, edge.target);
        let span = referrer_span(edge.anchor);
        let (related, errors) = match graph.resolve(referenced, &selector) {
            Ok(context) => (context.related().to_vec(), context.errors().to_vec()),
            Err(error) => (Vec::new(), vec![error]),
        };
        let finding = if let Some(error) = errors.first() {
            Finding {
                rule_id: RuleId::from_static(ID),
                finding_code: Some("malformed-chain".into()),
                reference_type: None,
                structured: None,
                message: format!("reference points into a malformed supersession chain: {error}"),
                span,
                related: vec![RelatedLocation::CrossArtifact {
                    artifact: referenced.artifact.clone(),
                    anchor: None,
                }],
                frequency: None,
                confidence: None,
                fix: None,
            }
        } else if let Some(current) = related.first().filter(|c| *c != referenced) {
            Finding {
                rule_id: RuleId::from_static(ID),
                finding_code: Some("stale".into()),
                reference_type: None,
                structured: None,
                message: format!(
                    "reference to superseded {}; current is {}",
                    referenced.artifact.path, current.artifact.path
                ),
                span,
                related: vec![
                    RelatedLocation::CrossArtifact {
                        artifact: referenced.artifact.clone(),
                        anchor: None,
                    },
                    RelatedLocation::CrossArtifact {
                        artifact: current.artifact.clone(),
                        anchor: None,
                    },
                ],
                frequency: None,
                confidence: None,
                fix: None,
            }
        } else {
            continue;
        };
        let key = (
            referrer.clone(),
            finding.span.start,
            finding.span.end,
            finding.finding_code.clone(),
            finding.message.clone(),
        );
        if seen.insert(key) {
            findings.push(ReferrerFinding {
                referrer: referrer.clone(),
                finding,
            });
        }
    }
    findings.sort_by(|left, right| {
        (&left.referrer, left.finding.order_key())
            .cmp(&(&right.referrer, right.finding.order_key()))
    });
    findings
}

/// A relationship finding and the snapshot its primary span belongs to.
#[derive(Clone, Debug)]
pub struct ReferrerFinding {
    /// The node whose source contains the finding's span.
    pub referrer: NodeRef,
    /// The finding, with its span in `referrer`'s snapshot coordinates.
    pub finding: Finding,
}

/// Whole supersession relates records, so a fragment never changes which record
/// a link names. Dropping it lets a section link resolve without a fragment
/// resolver.
fn without_fragment(kind: &ReferenceKind) -> ReferenceKind {
    match kind {
        ReferenceKind::File(destination) => {
            let end = destination.find('#').unwrap_or(destination.len());
            ReferenceKind::File(destination[..end].to_owned())
        }
        ReferenceKind::Path { .. } | ReferenceKind::Symbol { .. } => kind.clone(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test fixtures")]
    use omnicaliber_core::{
        execution::{Finding, RelatedLocation},
        references::ArtifactRef,
        relationships::{EdgeKind, NodeRef, RelationshipGraph},
    };

    use super::stale_references;

    /// Stale-reference findings without their referrers.
    fn stale(graph: &RelationshipGraph) -> Vec<Finding> {
        stale_references(graph)
            .into_iter()
            .map(|result| result.finding)
            .collect()
    }

    /// The cross-artifact targets a finding's `related` locations name, in order.
    fn related_paths(finding: &Finding) -> Vec<String> {
        finding
            .related
            .iter()
            .filter_map(|location| match location {
                RelatedLocation::CrossArtifact { artifact, .. } => Some(artifact.path.clone()),
                RelatedLocation::SameArtifact(_)
                | RelatedLocation::Structured { .. }
                | RelatedLocation::ExternalCitation { .. } => None,
            })
            .collect()
    }

    fn node(path: &str) -> NodeRef {
        NodeRef::artifact(ArtifactRef {
            project: "docs".into(),
            path: path.into(),
            revision: "r1".into(),
        })
    }

    fn adr(path: &str) -> NodeRef {
        node(&format!("decisions/{path}"))
    }

    fn spec(path: &str) -> NodeRef {
        node(&format!("requirements/{path}"))
    }

    /// A realistic overlay: two supersession chains and three specs, one of which
    /// still points at a two-hops-superseded ADR.
    fn overlay() -> RelationshipGraph {
        let mut builder = RelationshipGraph::builder().complete(true);

        // 0009 supersedes 0005 supersedes 0002.
        builder.add_edge(adr("0009.md"), adr("0005.md"), EdgeKind::SUPERSEDES, None);
        builder.add_edge(adr("0005.md"), adr("0002.md"), EdgeKind::SUPERSEDES, None);
        // 0008 supersedes 0003 (a separate, one-hop chain).
        builder.add_edge(adr("0008.md"), adr("0003.md"), EdgeKind::SUPERSEDES, None);

        // spec-a correctly references the current 0009.
        builder.add_edge(
            spec("a.md"),
            adr("0009.md"),
            EdgeKind::REFERENCES,
            Some(40..70),
        );
        // spec-b references 0002, superseded twice over.
        builder.add_edge(
            spec("b.md"),
            adr("0002.md"),
            EdgeKind::REFERENCES,
            Some(12..42),
        );
        // spec-c references 0008, which is current.
        builder.add_edge(
            spec("c.md"),
            adr("0008.md"),
            EdgeKind::REFERENCES,
            Some(5..35),
        );

        builder.build()
    }

    #[test]
    fn flags_a_superseded_target() {
        // spec references 0003; 0005 supersedes 0003.
        let mut builder = RelationshipGraph::builder();
        builder.add_edge(adr("0005.md"), adr("0003.md"), EdgeKind::SUPERSEDES, None);
        builder.add_edge(
            adr("spec.md"),
            adr("0003.md"),
            EdgeKind::REFERENCES,
            Some(10..24),
        );
        let graph = builder.build();

        let findings = stale(&graph);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].finding_code.as_deref(), Some("stale"));
        // Anchored at the reference occurrence in the referrer's snapshot...
        assert_eq!(findings[0].span, 10..24);
        // ...and naming both the superseded ADR and its current head.
        assert_eq!(
            related_paths(&findings[0]),
            vec!["decisions/0003.md", "decisions/0005.md"]
        );
    }

    #[test]
    fn is_silent_for_current_targets() {
        // spec references 0005, which is the head of the chain.
        let mut builder = RelationshipGraph::builder();
        builder.add_edge(adr("0005.md"), adr("0003.md"), EdgeKind::SUPERSEDES, None);
        builder.add_edge(
            adr("spec.md"),
            adr("0005.md"),
            EdgeKind::REFERENCES,
            Some(10..24),
        );
        let graph = builder.build();

        assert!(stale(&graph).is_empty());
    }

    #[test]
    fn resolves_through_a_multi_hop_chain() {
        // spec references 0001; 0005 supersedes 0003 supersedes 0001.
        let mut builder = RelationshipGraph::builder();
        builder.add_edge(adr("0005.md"), adr("0003.md"), EdgeKind::SUPERSEDES, None);
        builder.add_edge(adr("0003.md"), adr("0001.md"), EdgeKind::SUPERSEDES, None);
        builder.add_edge(adr("spec.md"), adr("0001.md"), EdgeKind::REFERENCES, None);
        let graph = builder.build();

        let findings = stale(&graph);
        assert_eq!(findings.len(), 1);
        // The current head is the newest, two hops from the referenced ADR.
        assert_eq!(
            related_paths(&findings[0]),
            vec!["decisions/0001.md", "decisions/0005.md"]
        );
        // No recorded anchor addresses the whole referrer artifact.
        assert_eq!(findings[0].span, 0..0);
    }

    #[test]
    fn deduplicates_identical_references() {
        // The same reference edge added twice is one finding, but two distinct
        // reference occurrences (different anchors) are two findings.
        let mut builder = RelationshipGraph::builder();
        builder.add_edge(adr("0005.md"), adr("0003.md"), EdgeKind::SUPERSEDES, None);
        builder.add_edge(
            adr("spec.md"),
            adr("0003.md"),
            EdgeKind::REFERENCES,
            Some(1..5),
        );
        builder.add_edge(
            adr("spec.md"),
            adr("0003.md"),
            EdgeKind::REFERENCES,
            Some(1..5),
        );
        builder.add_edge(
            adr("spec.md"),
            adr("0003.md"),
            EdgeKind::REFERENCES,
            Some(9..13),
        );
        let graph = builder.build();

        let findings = stale(&graph);
        assert_eq!(findings.len(), 2);
        assert_eq!(findings[0].span, 1..5);
        assert_eq!(findings[1].span, 9..13);
    }

    #[test]
    fn keeps_distinct_referrers_at_the_same_anchor() {
        // Two different specs reference the same superseded ADR at an equal
        // anchor. The findings are byte-identical except for the referrer, so a
        // referrer-blind dedup would wrongly collapse them to one.
        let mut builder = RelationshipGraph::builder();
        builder.add_edge(adr("0005.md"), adr("0003.md"), EdgeKind::SUPERSEDES, None);
        builder.add_edge(
            adr("a.md"),
            adr("0003.md"),
            EdgeKind::REFERENCES,
            Some(1..5),
        );
        builder.add_edge(
            adr("b.md"),
            adr("0003.md"),
            EdgeKind::REFERENCES,
            Some(1..5),
        );
        let graph = builder.build();

        let referrers: Vec<_> = stale_references(&graph)
            .into_iter()
            .map(|result| result.referrer)
            .collect();
        assert_eq!(referrers, vec![adr("a.md"), adr("b.md")]);
    }

    #[test]
    fn isolates_a_malformed_chain() {
        // A cycle in one chain is reported as its own finding without losing a
        // valid finding from the well-formed chain.
        let mut builder = RelationshipGraph::builder();
        builder.add_edge(adr("0002.md"), adr("0004.md"), EdgeKind::SUPERSEDES, None);
        builder.add_edge(adr("0004.md"), adr("0002.md"), EdgeKind::SUPERSEDES, None);
        builder.add_edge(
            adr("spec_bad.md"),
            adr("0002.md"),
            EdgeKind::REFERENCES,
            Some(1..5),
        );
        builder.add_edge(adr("0009.md"), adr("0007.md"), EdgeKind::SUPERSEDES, None);
        builder.add_edge(
            adr("spec_ok.md"),
            adr("0007.md"),
            EdgeKind::REFERENCES,
            Some(6..10),
        );
        let graph = builder.build();

        let findings = stale(&graph);
        assert_eq!(findings.len(), 2);
        let stale: Vec<_> = findings
            .iter()
            .filter(|finding| finding.finding_code.as_deref() == Some("stale"))
            .collect();
        assert_eq!(stale.len(), 1);
        assert_eq!(
            related_paths(stale[0]),
            vec!["decisions/0007.md", "decisions/0009.md"]
        );
        assert!(
            findings
                .iter()
                .any(|finding| finding.finding_code.as_deref() == Some("malformed-chain"))
        );
    }

    #[test]
    fn reports_only_the_stale_reference_with_its_current_target() {
        let findings = stale(&overlay());

        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].finding_code.as_deref(), Some("stale"));
        // Anchored at the stale reference occurrence in spec-b's snapshot.
        assert_eq!(findings[0].span, 12..42);
        // Naming the superseded ADR and its current head, both cross-artifact.
        assert_eq!(
            related_paths(&findings[0]),
            vec!["decisions/0002.md", "decisions/0009.md"]
        );
    }

    #[test]
    fn a_cycle_in_the_chain_is_surfaced_as_a_malformed_finding() {
        let mut builder = RelationshipGraph::builder().complete(true);
        builder.add_edge(adr("0002.md"), adr("0005.md"), EdgeKind::SUPERSEDES, None);
        builder.add_edge(adr("0005.md"), adr("0002.md"), EdgeKind::SUPERSEDES, None);
        builder.add_edge(
            spec("b.md"),
            adr("0002.md"),
            EdgeKind::REFERENCES,
            Some(1..5),
        );
        let graph = builder.build();

        let findings = stale(&graph);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].finding_code.as_deref(), Some("malformed-chain"));
    }

    #[test]
    fn incomplete_overlays_still_report_a_found_supersession() {
        // Completeness only gates *absence* claims; a supersession that is present
        // is a true finding regardless of whether the whole scope was loaded.
        let mut builder = RelationshipGraph::builder().complete(false);
        builder.add_edge(adr("0005.md"), adr("0002.md"), EdgeKind::SUPERSEDES, None);
        builder.add_edge(spec("b.md"), adr("0002.md"), EdgeKind::REFERENCES, None);
        let graph = builder.build();

        assert!(!graph.is_complete());
        let findings = stale(&graph);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].finding_code.as_deref(), Some("stale"));
    }

    #[test]
    fn parallel_supersession_edges_keep_each_reference_occurrence() {
        let mut builder = RelationshipGraph::builder();
        for anchor in [Some(0..2), Some(4..6)] {
            builder.add_edge(
                adr("new.md"),
                adr("middle.md"),
                EdgeKind::SUPERSEDES,
                anchor.clone(),
            );
            builder.add_edge(
                adr("middle.md"),
                adr("old.md"),
                EdgeKind::SUPERSEDES,
                anchor.clone(),
            );
            builder.add_edge(spec("a.md"), adr("old.md"), EdgeKind::REFERENCES, anchor);
        }
        let findings = stale(&builder.build());
        let mut spans: Vec<_> = findings
            .iter()
            .map(|finding| finding.span.clone())
            .collect();
        spans.sort_by_key(|span| span.start);
        assert_eq!(spans, vec![0..2, 4..6]);
        for finding in findings {
            assert_eq!(finding.finding_code.as_deref(), Some("stale"));
            assert_eq!(
                related_paths(&finding),
                vec!["decisions/old.md", "decisions/new.md"]
            );
        }
    }
}
