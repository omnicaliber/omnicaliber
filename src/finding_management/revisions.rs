//! Conservative correspondence across explicit document revisions.
//! Display locations never authorize acceptance; exact evidence and scope do.
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

pub use crate::artifacts::revisions::{
    Anchor, Comparison, DocumentId, Evaluation, Match, Occurrence, Previous, Revision, State,
};

fn compatible(old: &Evaluation, new: &Evaluation) -> bool {
    old.check == new.check
        && old.semantics == new.semantics
        && old.extraction == new.extraction
        && old.scope == new.scope
}

fn key(occurrence: &Occurrence) -> (String, Vec<(String, String, String)>) {
    (
        occurrence.evaluation.check.clone(),
        occurrence
            .anchors
            .iter()
            .map(|a| (a.role.clone(), a.story.clone(), a.text.clone()))
            .collect(),
    )
}

fn validate(revision: &Revision) -> Result<(), String> {
    if revision.document.namespace.is_empty()
        || revision.document.id.is_empty()
        || revision.snapshot.is_empty()
        || revision.representation.is_empty()
    {
        return Err("revision requires logical, snapshot, and representation identities".into());
    }
    if revision.occurrences.len() > 100_000 {
        return Err("revision exceeds 100000 occurrences".into());
    }
    let evaluations: BTreeSet<_> = revision.evaluations.iter().collect();
    let mut ids = BTreeSet::new();
    for occurrence in &revision.occurrences {
        let evaluation = &occurrence.evaluation;
        if occurrence.id.is_empty()
            || !ids.insert(&occurrence.id)
            || occurrence.anchors.is_empty()
            || occurrence.positions.iter().any(|p| p.start > p.end)
            || occurrence.locations.iter().any(|fragment| {
                fragment.role.is_empty()
                    || fragment.span.start >= fragment.span.end
                    || fragment.locations.is_empty()
                    || fragment
                        .locations
                        .iter()
                        .any(|location| !crate::artifacts::evidence::valid_location(location))
            })
            || occurrence
                .anchors
                .iter()
                .any(|a| a.role.is_empty() || a.story.is_empty() || a.text.is_empty())
            || evaluation.check.is_empty()
            || evaluation.semantics.is_empty()
            || evaluation.extraction.is_empty()
            || evaluation.scope.is_empty()
            || !evaluations.contains(evaluation)
        {
            return Err("invalid occurrence identity, evidence, or evaluation scope".into());
        }
    }
    Ok(())
}

/// Compare one explicit predecessor; never infer lineage from hashes or paths.
/// Unique exact evidence is a continuity policy, not proof of editor history.
///
/// # Errors
/// Rejects malformed identities, duplicate occurrence IDs, invalid accepted IDs,
/// and inputs above the occurrence limit. No partial result is silently returned.
pub fn compare(
    old: &Revision,
    new: &Revision,
    accepted: &BTreeSet<String>,
) -> Result<Comparison, String> {
    validate(old)?;
    validate(new)?;
    let prior_ids: BTreeSet<_> = old.occurrences.iter().map(|o| &o.id).collect();
    if accepted.iter().any(|id| !prior_ids.contains(id)) {
        return Err("acceptance names an unknown predecessor occurrence".into());
    }
    let same_document = old.document == new.document;
    let same_snapshot = old.snapshot == new.snapshot && old.representation == new.representation;
    let mut old_index = BTreeMap::new();
    let mut new_counts = BTreeMap::new();
    let mut address_counts = BTreeMap::new();
    for item in &old.occurrences {
        old_index
            .entry(key(item))
            .or_insert_with(Vec::new)
            .push(item);
    }
    for item in &new.occurrences {
        *new_counts.entry(key(item)).or_insert(0_usize) += 1;
        *address_counts
            .entry((key(item), positions(item)))
            .or_insert(0_usize) += 1;
    }
    let mut matches = Vec::new();
    let mut edges = 0_usize;
    for current in &new.occurrences {
        let candidates = if same_document {
            old_index.get(&key(current)).cloned().unwrap_or_default()
        } else {
            Vec::new()
        };
        edges += candidates.len();
        if edges > 1_000_000 {
            return Err("revision candidate limit exceeded".into());
        }
        let exact_addresses: Vec<_> = candidates
            .iter()
            .filter(|o| {
                same_snapshot && !current.positions.is_empty() && o.positions == current.positions
            })
            .collect();
        let (state, reason) = classify(
            current,
            &candidates,
            same_document,
            old.failures.is_empty()
                && new.failures.is_empty()
                && !old.evaluations.iter().any(|e| {
                    e.check == current.evaluation.check
                        && (!e.complete || !compatible(e, &current.evaluation))
                }),
            exact_addresses.len() == 1 && address_counts[&(key(current), positions(current))] == 1,
            new_counts[&key(current)],
        );
        let candidates = if state == State::Exact && exact_addresses.len() == 1 {
            vec![*exact_addresses[0]]
        } else {
            candidates
        };
        matches.push(Match {
            current: current.id.clone(),
            accepted: state == State::Exact && accepted.contains(&candidates[0].id),
            candidates: candidates.iter().map(|o| o.id.clone()).collect(),
            state,
            reason: reason.into(),
        });
    }
    let previous = assess_previous(old, new, &matches);

    Ok(Comparison {
        version: 1,
        matches,
        previous,
    })
}

fn positions(item: &Occurrence) -> Vec<(usize, usize)> {
    item.positions.iter().map(|p| (p.start, p.end)).collect()
}

fn classify(
    current: &Occurrence,
    candidates: &[&Occurrence],
    same_document: bool,
    successful: bool,
    same_address: bool,
    current_count: usize,
) -> (State, &'static str) {
    if !same_document {
        return (State::Unmatched, "different logical document");
    }
    if !successful
        || !current.evaluation.complete
        || current.anchors.iter().any(|a| a.occurrences == 0)
    {
        return (
            State::Unassessed,
            "failed, incomplete, or unknown dependency scope",
        );
    }
    if candidates.is_empty() {
        return (State::Unmatched, "no exact evidence candidate");
    }
    if candidates.iter().any(|o| {
        !o.evaluation.complete
            || !compatible(&o.evaluation, &current.evaluation)
            || o.anchors.iter().any(|a| a.occurrences == 0)
    }) {
        return (
            State::Unassessed,
            "incompatible or incomplete predecessor evaluation",
        );
    }
    if same_address {
        return (
            State::Exact,
            "same immutable snapshot and operand addresses",
        );
    }
    if candidates.len() != 1
        || current_count != 1
        || current.anchors.iter().any(|a| a.occurrences != 1)
        || candidates
            .iter()
            .any(|o| o.anchors.iter().any(|a| a.occurrences != 1))
    {
        return (State::Ambiguous, "evidence is not unique in both scopes");
    }
    (
        State::Exact,
        "unique exact operands and compatible complete scopes",
    )
}

fn assess_previous(old: &Revision, new: &Revision, matches: &[Match]) -> Vec<Previous> {
    let retained: BTreeSet<_> = matches.iter().flat_map(|m| &m.candidates).collect();
    old.occurrences
        .iter()
        .map(|prior| {
            let still_candidate = retained.contains(&prior.id);
            let complete = old.document == new.document
                && old.failures.is_empty()
                && new.failures.is_empty()
                && prior.evaluation.complete
                && prior.evaluation.absence_complete
                && new
                    .evaluations
                    .iter()
                    .any(|e| e.complete && e.absence_complete && compatible(&prior.evaluation, e));
            let resolved = complete && !still_candidate;
            Previous {
                id: prior.id.clone(),
                resolved,
                reason: if resolved {
                    "absent after complete compatible evaluation"
                } else if still_candidate {
                    "retained correspondence or ambiguity"
                } else {
                    "unassessed: scope incomplete or incompatible"
                }
                .into(),
            }
        })
        .collect()
}

/// Versioned acceptance record containing the predecessor evidence, not only hashes.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Acceptance {
    pub(crate) version: u32,
    /// Full predecessor, needed to distinguish deletion of duplicate occurrences.
    pub revision: Revision,
    /// Explicitly accepted occurrence IDs; other prior findings remain in the census.
    pub accepted: BTreeSet<String>,
}
impl Acceptance {
    /// Record selected occurrences after a complete successful evaluation.
    ///
    /// # Errors
    /// Rejects incomplete work and unknown IDs.
    pub fn new(revision: Revision, accepted: BTreeSet<String>) -> Result<Self, String> {
        validate(&revision)?;
        if !revision.failures.is_empty() || revision.evaluations.iter().any(|e| !e.complete) {
            return Err("cannot accept an incomplete revision".into());
        }
        let ids: BTreeSet<_> = revision.occurrences.iter().map(|o| &o.id).collect();
        if accepted.iter().any(|id| !ids.contains(id)) {
            return Err("acceptance names an unknown predecessor occurrence".into());
        }
        Ok(Self {
            version: 1,
            revision,
            accepted,
        })
    }
    /// Decode a strict acceptance record, rejecting other schema versions.
    ///
    /// # Errors
    /// Rejects malformed records and unsupported versions.
    pub fn from_json(text: &str) -> Result<Self, String> {
        let value: Self = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if value.version != 1 {
            return Err("unsupported revision acceptance version".into());
        }
        Self::new(value.revision, value.accepted)
    }
    /// Apply acceptance without deleting any current or previous finding.
    ///
    /// # Errors
    /// Rejects malformed current revisions.
    pub fn apply(&self, current: &Revision) -> Result<Comparison, String> {
        compare(&self.revision, current, &self.accepted)
    }
}
