//! Cross-document relationship checks over a small synthetic project.
//!
//! A per-span rule cannot tell that a spec cites a decision record that a later
//! record replaced, or that a requirement has no test. Both answers depend on
//! how documents relate. This example scans synthetic documents for three kinds
//! of edge (references, supersession, and test coverage), builds a
//! [`RelationshipGraph`], and runs two relationship checks:
//!
//! - [`stale_references`], the evaluator behind `omnicaliber/stale-adr-reference`,
//!   follows each referenced record's supersession chain to its head
//!   ([`RelationshipGraph::chain_head`]) and reports a reference that does not
//!   point at the current record.
//! - [`uncovered`] asks whether anything covers each requirement. That is an
//!   absence claim, so it holds only when the graph is marked complete. On an
//!   incomplete graph the same requirement is inconclusive.
//!
//! Run with `cargo run --example relationship-graph`.
use omnicaliber_core::references::ArtifactRef;
use omnicaliber_core::relationships::{
    DependencyScope, Direction, EdgeKind, NodeRef, Relationship, RelationshipGraph,
    RelationshipSelector,
};
use regex::Regex;
use rules_engineering::evaluation::supersession::stale_references;

/// Synthetic project files: (path, contents).
const FILES: &[(&str, &str)] = &[
    (
        "decisions/0001-storage.md",
        "# 1. Store sync state in files\n",
    ),
    (
        "decisions/0004-storage-sqlite.md",
        "# 4. Store sync state in SQLite\n\nSupersedes [ADR 1](decisions/0001-storage.md).\n",
    ),
    (
        "decisions/0007-storage-journal.md",
        "# 7. Journal sync state\n\nSupersedes [ADR 4](decisions/0004-storage-sqlite.md).\n",
    ),
    (
        "specs/sync.md",
        "# Sync\n\nState is stored as described in [ADR 1](decisions/0001-storage.md).\n\
         Writes follow [ADR 7](decisions/0007-storage-journal.md).\n",
    ),
    (
        "requirements/offline-edits.md",
        "# Offline edits survive a restart\n",
    ),
    (
        "requirements/conflict-merge.md",
        "# Concurrent edits merge without loss\n",
    ),
    (
        "tests/offline_edits.rs",
        "// covers: requirements/offline-edits.md\n#[test]\nfn survives_restart() {}\n",
    ),
];

fn node(path: &str) -> NodeRef {
    NodeRef::artifact(ArtifactRef {
        project: "example".to_owned(),
        path: path.to_owned(),
        revision: "r1".to_owned(),
    })
}

/// Scan every file for edges. Every file is registered as a node, including
/// ones with no edges, so the graph can answer questions about them.
fn build(complete: bool) -> Result<RelationshipGraph, regex::Error> {
    let link = Regex::new(r"(Supersedes )?\[[^\]]*\]\(([^)]+)\)")?;
    let covers = Regex::new(r"// covers: (\S+)")?;
    let mut builder = RelationshipGraph::builder().complete(complete);
    for &(path, text) in FILES {
        builder.add_node(node(path));
        for found in link.captures_iter(text) {
            let (Some(whole), Some(target)) = (found.get(0), found.get(2)) else {
                continue;
            };
            let kind = if found.get(1).is_some() {
                EdgeKind::SUPERSEDES
            } else {
                EdgeKind::REFERENCES
            };
            builder.add_edge(node(path), node(target.as_str()), kind, Some(whole.range()));
        }
        for found in covers.captures_iter(text) {
            let (Some(whole), Some(target)) = (found.get(0), found.get(1)) else {
                continue;
            };
            builder.add_edge(
                node(path),
                node(target.as_str()),
                EdgeKind::COVERS,
                Some(whole.range()),
            );
        }
    }
    Ok(builder.build())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let graph = build(true)?;

    // The current version of a decision is the head of its supersession chain.
    let head = graph.chain_head(
        &node("decisions/0001-storage.md"),
        &EdgeKind::SUPERSEDES,
        Direction::Incoming,
    )?;
    println!(
        "current version of decisions/0001-storage.md: {}",
        head.artifact.path
    );

    // A rule declares the relation it needs; the host resolves it to context.
    let references = graph.resolve(
        &node("specs/sync.md"),
        &RelationshipSelector {
            relationship: Relationship::Neighbors {
                kind: EdgeKind::REFERENCES,
                direction: Direction::Outgoing,
            },
            scope: DependencyScope::Artifact,
        },
    )?;
    let mut cited: Vec<_> = references
        .related()
        .iter()
        .map(|related| related.artifact.path.as_str())
        .collect();
    cited.sort_unstable();
    println!("specs/sync.md references {cited:?}");

    // Each finding's span is relative to its referrer's snapshot.
    for result in stale_references(&graph) {
        let finding = result.finding;
        println!(
            "{} [{}] in {} at bytes {}..{}: {}",
            finding.rule_id,
            finding.finding_code.as_deref().unwrap_or("-"),
            result.referrer.artifact.path,
            finding.span.start,
            finding.span.end,
            finding.message
        );
    }

    let requirements = [
        node("requirements/offline-edits.md"),
        node("requirements/conflict-merge.md"),
    ];
    for requirement in &requirements {
        if report(requirement, uncovered(&graph, requirement)) == Some(true) {
            println!(
                "requirement {} is covered by nothing",
                requirement.artifact.path
            );
        }
    }

    // The same query over a graph that does not claim to hold every test file.
    let partial = build(false)?;
    for requirement in &requirements {
        if report(requirement, uncovered(&partial, requirement)).is_none() {
            println!(
                "incomplete graph: coverage of {} is inconclusive, not a finding",
                requirement.artifact.path
            );
        }
    }
    Ok(())
}

/// Print a failed query and keep going, so one missing target does not hide
/// the results for the others.
fn report(
    requirement: &NodeRef,
    result: Result<Option<bool>, omnicaliber_core::relationships::RelationshipError>,
) -> Option<bool> {
    result.unwrap_or_else(|error| {
        println!("{}: {error}", requirement.artifact.path);
        Some(false)
    })
}

/// Whether nothing covers `requirement`: `Some(true)` when uncovered,
/// `Some(false)` when covered, and `None` when the graph is incomplete and no
/// cover was observed, since the cover may lie outside the loaded scope.
fn uncovered(
    graph: &RelationshipGraph,
    requirement: &NodeRef,
) -> Result<Option<bool>, omnicaliber_core::relationships::RelationshipError> {
    let context = graph.resolve(
        requirement,
        &RelationshipSelector {
            relationship: Relationship::Neighbors {
                kind: EdgeKind::COVERS,
                direction: Direction::Incoming,
            },
            scope: DependencyScope::Project,
        },
    )?;
    Ok(if !context.related().is_empty() {
        Some(false)
    } else if context.is_complete() {
        Some(true)
    } else {
        None
    })
}
