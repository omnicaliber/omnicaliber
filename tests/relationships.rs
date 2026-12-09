//! Public-API tests for the relationship overlay, its declared check contract,
//! and the stale-ADR finding example.
//!
//! The overlay is the worked case behind ADR 0016: a `References` hop alone
//! cannot decide the finding, because the current ADR is an unbounded number of
//! `Supersedes` hops from the referenced one. ADR 0022 wires that example onto
//! the finding path through a declared [`RelationshipSelector`].
#![allow(clippy::unwrap_used, reason = "test fixtures")]

use omnicaliber_core::execution::{Finding, RelatedLocation};
use omnicaliber_core::references::Target;
use omnicaliber_core::relationships::{
    DependencyScope, Direction, EdgeKind, NodeRef, Relationship, RelationshipError,
    RelationshipGraph, RelationshipSelector, stale_adr_references, uncovered_requirements,
};

fn adr(path: &str) -> NodeRef {
    NodeRef::artifact(Target {
        project: "docs".into(),
        path: format!("decisions/{path}"),
        revision: "r1".into(),
    })
}

fn spec(path: &str) -> NodeRef {
    NodeRef::artifact(Target {
        project: "docs".into(),
        path: format!("requirements/{path}"),
        revision: "r1".into(),
    })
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

/// A realistic overlay: two supersession chains and three specs, one of which
/// still points at a two-hops-superseded ADR.
fn overlay() -> RelationshipGraph {
    let mut builder = RelationshipGraph::builder().complete(true);

    // 0009 supersedes 0005 supersedes 0002.
    builder.edge(adr("0009.md"), adr("0005.md"), EdgeKind::SUPERSEDES, None);
    builder.edge(adr("0005.md"), adr("0002.md"), EdgeKind::SUPERSEDES, None);
    // 0008 supersedes 0003 (a separate, one-hop chain).
    builder.edge(adr("0008.md"), adr("0003.md"), EdgeKind::SUPERSEDES, None);

    // spec-a correctly references the current 0009.
    builder.edge(
        spec("a.md"),
        adr("0009.md"),
        EdgeKind::REFERENCES,
        Some(40..70),
    );
    // spec-b references 0002, superseded twice over.
    builder.edge(
        spec("b.md"),
        adr("0002.md"),
        EdgeKind::REFERENCES,
        Some(12..42),
    );
    // spec-c references 0008, which is current.
    builder.edge(
        spec("c.md"),
        adr("0008.md"),
        EdgeKind::REFERENCES,
        Some(5..35),
    );

    builder.build()
}

#[test]
fn reports_only_the_stale_reference_with_its_current_target() {
    let findings = stale_adr_references(&overlay());

    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].check_id, Some("stale"));
    // Anchored at the stale reference occurrence in spec-b's snapshot.
    assert_eq!(findings[0].span, 12..42);
    // Naming the superseded ADR and its current head, both cross-artifact.
    assert_eq!(
        related_paths(&findings[0]),
        vec!["decisions/0002.md", "decisions/0009.md"]
    );
}

#[test]
fn chain_head_resolves_the_current_adr() {
    let graph = overlay();
    assert_eq!(
        graph
            .chain_head(&adr("0002.md"), &EdgeKind::SUPERSEDES, Direction::Incoming)
            .unwrap(),
        adr("0009.md")
    );
}

#[test]
fn neighbors_answers_the_one_hop_existence_question() {
    let graph = overlay();
    // Does anything supersede 0005? Yes, exactly 0009, one hop up.
    assert_eq!(
        graph
            .neighbors(&adr("0005.md"), &EdgeKind::SUPERSEDES, Direction::Incoming)
            .unwrap(),
        vec![&adr("0009.md")]
    );
}

#[test]
fn resolve_hands_a_rule_the_declared_related_context() {
    let graph = overlay();
    let selector = RelationshipSelector {
        relationship: Relationship::ChainHead {
            kind: EdgeKind::SUPERSEDES,
            direction: Direction::Incoming,
        },
        scope: DependencyScope::Project,
    };
    let context = graph.resolve(&adr("0002.md"), &selector).unwrap();

    assert_eq!(context.related(), [adr("0009.md")]);
    assert!(context.errors().is_empty());
    assert!(context.is_complete());
}

#[test]
fn a_cycle_in_the_chain_is_surfaced_as_a_malformed_finding() {
    let mut builder = RelationshipGraph::builder().complete(true);
    builder.edge(adr("0002.md"), adr("0005.md"), EdgeKind::SUPERSEDES, None);
    builder.edge(adr("0005.md"), adr("0002.md"), EdgeKind::SUPERSEDES, None);
    builder.edge(
        spec("b.md"),
        adr("0002.md"),
        EdgeKind::REFERENCES,
        Some(1..5),
    );
    let graph = builder.build();

    let findings = stale_adr_references(&graph);
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].check_id, Some("malformed-chain"));
}

#[test]
fn incomplete_overlays_still_report_a_found_supersession() {
    // Completeness only gates *absence* claims; a supersession that is present
    // is a true finding regardless of whether the whole scope was loaded.
    let mut builder = RelationshipGraph::builder().complete(false);
    builder.edge(adr("0005.md"), adr("0002.md"), EdgeKind::SUPERSEDES, None);
    builder.edge(spec("b.md"), adr("0002.md"), EdgeKind::REFERENCES, None);
    let graph = builder.build();

    assert!(!graph.is_complete());
    let findings = stale_adr_references(&graph);
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].check_id, Some("stale"));
}

#[test]
fn uncovered_requirements_gate_absence_on_completeness() {
    // req-covered has a covering test; req-open has none.
    let edges = |complete: bool| {
        let mut builder = RelationshipGraph::builder().complete(complete);
        builder.edge(
            spec("test.md"),
            spec("req-covered.md"),
            EdgeKind::COVERS,
            None,
        );
        builder.node(spec("req-open.md"));
        builder.build()
    };
    let requirements = [spec("req-covered.md"), spec("req-open.md")];

    // Complete: the uncovered requirement is reported.
    let findings = uncovered_requirements(&edges(true), &requirements).findings;
    assert_eq!(findings.len(), 1);
    assert!(findings[0].message.contains("req-open.md"));

    // Incomplete: absence is inconclusive, so nothing is reported.
    assert!(
        uncovered_requirements(&edges(false), &requirements)
            .findings
            .is_empty()
    );
}

#[test]
fn a_provider_can_declare_and_query_its_own_edge_kind() {
    // A semantic overlay generator contributes a kind this crate never defined.
    // It is a first-class edge, queryable with the same primitives as the
    // built-ins, and distinct from a same-named kind in another namespace.
    let covers = EdgeKind::new("acme.covers");
    let other = EdgeKind::new("other.covers");

    let mut builder = RelationshipGraph::builder().complete(true);
    builder.edge(spec("b.md"), adr("0002.md"), covers.clone(), Some(0..8));
    let graph = builder.build();

    assert_eq!(
        graph
            .neighbors(&spec("b.md"), &covers, Direction::Outgoing)
            .unwrap(),
        vec![&adr("0002.md")]
    );
    // Namespacing keeps distinct kinds distinct, and the built-ins do not match.
    assert!(
        graph
            .neighbors(&spec("b.md"), &other, Direction::Outgoing)
            .unwrap()
            .is_empty()
    );
    assert!(
        graph
            .neighbors(&spec("b.md"), &EdgeKind::REFERENCES, Direction::Outgoing)
            .unwrap()
            .is_empty()
    );
    assert_eq!(covers.as_str(), "acme.covers");
}

#[test]
fn parallel_edges_resolve_chains_and_remain_visible_as_neighbors() {
    for anchor in [None, Some(0..2), Some(4..6)] {
        let mut builder = RelationshipGraph::builder();
        builder.edge(
            adr("new.md"),
            adr("old.md"),
            EdgeKind::SUPERSEDES,
            Some(0..2),
        );
        builder.edge(adr("new.md"), adr("old.md"), EdgeKind::SUPERSEDES, anchor);
        let graph = builder.build();
        for (start, head, direction) in [
            (adr("old.md"), adr("new.md"), Direction::Incoming),
            (adr("new.md"), adr("old.md"), Direction::Outgoing),
        ] {
            assert_eq!(
                graph
                    .neighbors(&start, &EdgeKind::SUPERSEDES, direction)
                    .unwrap(),
                vec![&head, &head]
            );
            assert_eq!(
                graph.chain_head(&start, &EdgeKind::SUPERSEDES, direction),
                Ok(head)
            );
        }
    }
}

#[test]
fn parallel_edges_resolve_multi_hop_chains_and_preserve_reference_anchors() {
    let mut builder = RelationshipGraph::builder();
    for anchor in [Some(0..2), Some(4..6)] {
        builder.edge(
            adr("new.md"),
            adr("middle.md"),
            EdgeKind::SUPERSEDES,
            anchor.clone(),
        );
        builder.edge(
            adr("middle.md"),
            adr("old.md"),
            EdgeKind::SUPERSEDES,
            anchor.clone(),
        );
        builder.edge(spec("a.md"), adr("old.md"), EdgeKind::REFERENCES, anchor);
    }
    // Other edge kinds do not create a fork in the supersession chain.
    builder.edge(
        adr("unrelated.md"),
        adr("middle.md"),
        EdgeKind::COVERS,
        None,
    );
    let graph = builder.build();
    for (start, head, direction) in [
        (adr("old.md"), adr("new.md"), Direction::Incoming),
        (adr("new.md"), adr("old.md"), Direction::Outgoing),
    ] {
        let context = graph
            .resolve(
                &start,
                &RelationshipSelector {
                    relationship: Relationship::ChainHead {
                        kind: EdgeKind::SUPERSEDES,
                        direction,
                    },
                    scope: DependencyScope::Project,
                },
            )
            .unwrap();
        assert_eq!(context.related(), [head]);
        assert!(context.errors().is_empty());
    }
    let findings = stale_adr_references(&graph);
    let mut spans: Vec<_> = findings
        .iter()
        .map(|finding| finding.span.clone())
        .collect();
    spans.sort_by_key(|span| span.start);
    assert_eq!(spans, vec![0..2, 4..6]);
    for finding in findings {
        assert_eq!(finding.check_id, Some("stale"));
        assert_eq!(
            related_paths(&finding),
            vec!["decisions/old.md", "decisions/new.md"]
        );
    }
}

#[test]
fn parallel_edges_do_not_hide_real_forks() {
    for direction in [Direction::Incoming, Direction::Outgoing] {
        let mut builder = RelationshipGraph::builder();
        for neighbor in ["a.md", "b.md", "a.md"] {
            let (from, to) = match direction {
                Direction::Incoming => (adr(neighbor), adr("fork.md")),
                Direction::Outgoing => (adr("fork.md"), adr(neighbor)),
            };
            builder.edge(from, to, EdgeKind::SUPERSEDES, None);
        }
        assert_eq!(
            builder
                .build()
                .chain_head(&adr("fork.md"), &EdgeKind::SUPERSEDES, direction),
            Err(RelationshipError::Ambiguous(adr("fork.md"))),
        );
    }
}

#[test]
fn parallel_edges_still_report_cycles_including_self_loops() {
    for other in ["a.md", "b.md"] {
        let mut builder = RelationshipGraph::builder();
        for anchor in [Some(0..2), Some(4..6)] {
            builder.edge(
                adr("a.md"),
                adr(other),
                EdgeKind::SUPERSEDES,
                anchor.clone(),
            );
            builder.edge(adr(other), adr("a.md"), EdgeKind::SUPERSEDES, anchor);
        }
        let graph = builder.build();
        for direction in [Direction::Incoming, Direction::Outgoing] {
            assert_eq!(
                graph.chain_head(&adr("a.md"), &EdgeKind::SUPERSEDES, direction),
                Err(RelationshipError::Cycle(adr("a.md"))),
            );
        }
    }
}

#[test]
fn missing_targets_are_errors_for_every_query_form_and_identity_component() {
    let registered = spec("requirement.md");
    let mut wrong_revision = registered.clone();
    wrong_revision.artifact.revision = "other-revision".into();
    let mut wrong_project = registered.clone();
    wrong_project.artifact.project = "other-project".into();
    let mut wrong_fragment = registered.clone();
    wrong_fragment.fragment = Some(1);
    for complete in [false, true] {
        let mut builder = RelationshipGraph::builder().complete(complete);
        builder.node(registered.clone());
        let graph = builder.build();
        for missing in [
            spec("outside.md"),
            wrong_revision.clone(),
            wrong_project.clone(),
            wrong_fragment.clone(),
        ] {
            let expected = RelationshipError::MissingTarget(missing.clone());
            for direction in [Direction::Incoming, Direction::Outgoing] {
                assert_eq!(
                    graph.neighbors(&missing, &EdgeKind::COVERS, direction),
                    Err(expected.clone())
                );
                assert_eq!(
                    graph.chain_head(&missing, &EdgeKind::COVERS, direction),
                    Err(expected.clone())
                );
                for relationship in [
                    Relationship::Neighbors {
                        kind: EdgeKind::COVERS,
                        direction,
                    },
                    Relationship::ChainHead {
                        kind: EdgeKind::COVERS,
                        direction,
                    },
                ] {
                    let selector = RelationshipSelector {
                        relationship,
                        scope: DependencyScope::Project,
                    };
                    assert_eq!(graph.resolve(&missing, &selector), Err(expected.clone()));
                }
            }
            assert!(!graph.contains(&missing));
            let message = expected.to_string();
            assert!(message.contains(&missing.artifact.project));
            assert!(message.contains(&missing.artifact.path));
            assert!(message.contains(&missing.artifact.revision));
            assert!(message.contains(&format!("{:?}", missing.fragment)));
        }
        assert!(
            graph
                .neighbors(&registered, &EdgeKind::COVERS, Direction::Incoming)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            graph
                .chain_head(&registered, &EdgeKind::COVERS, Direction::Incoming)
                .unwrap(),
            registered
        );
    }
}

#[test]
fn coverage_preserves_findings_errors_and_inconclusive_targets() {
    let missing = spec("outside.md");
    let isolated = spec("isolated.md");
    let covered = spec("covered.md");
    for complete in [false, true] {
        let mut builder = RelationshipGraph::builder().complete(complete);
        builder.node(isolated.clone());
        builder.edge(spec("test.md"), covered.clone(), EdgeKind::COVERS, None);
        let graph = builder.build();
        let report = uncovered_requirements(
            &graph,
            &[missing.clone(), isolated.clone(), covered.clone()],
        );
        assert_eq!(
            report.errors,
            vec![RelationshipError::MissingTarget(missing.clone())]
        );
        if complete {
            assert_eq!(report.findings.len(), 1);
            assert!(report.findings[0].message.contains("isolated.md"));
            assert!(report.inconclusive.is_empty());
        } else {
            assert!(report.findings.is_empty());
            assert_eq!(report.inconclusive, vec![isolated.clone()]);
        }
    }
    let empty = RelationshipGraph::builder().complete(true).build();
    let report = uncovered_requirements(&empty, std::slice::from_ref(&missing));
    assert!(report.findings.is_empty());
    assert_eq!(
        report.errors,
        vec![RelationshipError::MissingTarget(missing)]
    );
}
