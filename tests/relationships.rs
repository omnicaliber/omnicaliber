//! Public-API tests for the relationship overlay and its declared check
//! contract. The stale-reference rule built on it is tested in `rules-standard`.
//!
//! The overlay is the worked case behind ADR 0016: a `References` hop alone
//! cannot decide the finding, because the current ADR is an unbounded number of
//! `Supersedes` hops from the referenced one. ADR 0022 wires that example onto
//! the finding path through a declared [`RelationshipSelector`].
#![allow(clippy::unwrap_used, reason = "test fixtures")]

use omnicaliber_core::references::ArtifactRef;
use omnicaliber_core::relationships::{
    DependencyScope, Direction, EdgeKind, NodeRef, Relationship, RelationshipError,
    RelationshipGraph, RelationshipSelector,
};

fn adr(path: &str) -> NodeRef {
    NodeRef::artifact(ArtifactRef {
        project: "docs".into(),
        path: format!("decisions/{path}"),
        revision: "r1".into(),
    })
}

fn spec(path: &str) -> NodeRef {
    NodeRef::artifact(ArtifactRef {
        project: "docs".into(),
        path: format!("requirements/{path}"),
        revision: "r1".into(),
    })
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
    assert_eq!(context.errors(), []);
    assert!(context.is_complete());
}

#[test]
fn a_provider_can_declare_and_query_its_own_edge_kind() {
    // A semantic overlay generator contributes a kind this crate never defined.
    // It is a first-class edge, queryable with the same primitives as the
    // built-ins, and distinct from a same-named kind in another namespace.
    let covers = EdgeKind::new("acme.covers");
    let other = EdgeKind::new("other.covers");

    let mut builder = RelationshipGraph::builder().complete(true);
    builder.add_edge(spec("b.md"), adr("0002.md"), covers.clone(), Some(0..8));
    let graph = builder.build();

    assert_eq!(
        graph
            .neighbors(&spec("b.md"), &covers, Direction::Outgoing)
            .unwrap(),
        vec![&adr("0002.md")]
    );
    // Namespacing keeps distinct kinds distinct, and the built-ins do not match.
    assert_eq!(
        graph
            .neighbors(&spec("b.md"), &other, Direction::Outgoing)
            .unwrap(),
        Vec::<&NodeRef>::new()
    );
    assert_eq!(
        graph
            .neighbors(&spec("b.md"), &EdgeKind::REFERENCES, Direction::Outgoing)
            .unwrap(),
        Vec::<&NodeRef>::new()
    );
    assert_eq!(covers.as_str(), "acme.covers");
}

#[test]
fn parallel_edges_resolve_chains_and_remain_visible_as_neighbors() {
    for anchor in [None, Some(0..2), Some(4..6)] {
        let mut builder = RelationshipGraph::builder();
        builder.add_edge(
            adr("new.md"),
            adr("old.md"),
            EdgeKind::SUPERSEDES,
            Some(0..2),
        );
        builder.add_edge(adr("new.md"), adr("old.md"), EdgeKind::SUPERSEDES, anchor);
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
    // Other edge kinds do not create a fork in the supersession chain.
    builder.add_edge(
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
        assert_eq!(context.errors(), []);
    }
    // Each parallel reference edge keeps its own occurrence anchor.
    let anchors: Vec<_> = graph
        .edges(&EdgeKind::REFERENCES)
        .map(|edge| (edge.source.clone(), edge.anchor.cloned()))
        .collect();
    assert_eq!(
        anchors,
        vec![(spec("a.md"), Some(0..2)), (spec("a.md"), Some(4..6))]
    );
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
            builder.add_edge(from, to, EdgeKind::SUPERSEDES, None);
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
            builder.add_edge(
                adr("a.md"),
                adr(other),
                EdgeKind::SUPERSEDES,
                anchor.clone(),
            );
            builder.add_edge(adr(other), adr("a.md"), EdgeKind::SUPERSEDES, anchor);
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
        builder.add_node(registered.clone());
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
        assert_eq!(
            graph
                .neighbors(&registered, &EdgeKind::COVERS, Direction::Incoming)
                .unwrap(),
            Vec::<&NodeRef>::new()
        );
        assert_eq!(
            graph
                .chain_head(&registered, &EdgeKind::COVERS, Direction::Incoming)
                .unwrap(),
            registered
        );
    }
}
