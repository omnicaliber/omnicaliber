//! Read-only review of accepted occurrences in two stored baselines.
use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use super::Baseline;
use crate::finding_management::revisions::{Acceptance, Match, Occurrence, State};

/// Counts of accepted occurrences, independent of diagnostic severity.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Counts {
    /// Accepted only in the newer baseline, or without exact correspondence.
    pub added: usize,
    /// Accepted only in the older baseline, or without exact correspondence.
    pub removed: usize,
    /// Exact correspondence accepted on both sides.
    pub unchanged: usize,
}

/// One addition or removal with its stored evidence and correspondence decision.
#[derive(Clone, Debug, Serialize)]
pub struct Change {
    /// Snapshot-local occurrence and all available evidence.
    pub occurrence: Occurrence,
    /// Correspondence assessment against the other baseline's complete census.
    pub correspondence: Correspondence,
    /// Facts about this change and its context. Several may apply.
    pub observations: Vec<Observation>,
}

/// Recorded differences do not explain why a rule produced a verdict.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Observation {
    /// Exact evidence has different acceptance membership.
    AcceptanceEdit,
    /// The document has a different source digest.
    SourceChanged,
    /// The analysis representation has a different digest.
    RepresentationChanged,
    /// The other document has no evaluation for this check.
    CheckMissing,
    /// The stored semantics differ, possibly including options or worker code.
    IdentityChanged,
    /// The extraction contract differs.
    ExtractionChanged,
    /// The dependency scope differs.
    ScopeChanged,
    /// The snapshots cannot establish what caused the acceptance difference.
    CauseUnknown,
}

/// Totals and references into the detailed groups for a single rule.
#[derive(Clone, Debug, Default, Serialize)]
pub struct RuleSummary {
    /// Same identity as the detailed groups.
    pub rule: String,
    /// Recording paths with at least one addition or removal.
    pub affected_files: usize,
    /// All accepted occurrences, including those in unchanged files.
    pub counts: Counts,
    /// Zero-based indices of changed groups.
    pub groups: Vec<usize>,
    /// Number of additions and removals carrying each observation.
    pub observations: BTreeMap<Observation, usize>,
}

fn summarize(groups: &[Group]) -> Vec<RuleSummary> {
    let mut summaries = BTreeMap::new();
    for (index, group) in groups.iter().enumerate() {
        let summary = summaries.entry(&group.rule).or_insert_with(|| RuleSummary {
            rule: group.rule.clone(),
            ..RuleSummary::default()
        });
        summary.counts.added += group.counts.added;
        summary.counts.removed += group.counts.removed;
        summary.counts.unchanged += group.counts.unchanged;
        if group.counts.added + group.counts.removed > 0 {
            summary.groups.push(index);
            summary.affected_files += 1;
        }
        for change in group.added.iter().chain(&group.removed) {
            for &fact in &change.observations {
                *summary.observations.entry(fact).or_default() += 1;
            }
        }
    }
    summaries.into_values().collect()
}

/// Evidence correspondence, separate from acceptance membership.
#[derive(Clone, Debug, Serialize)]
pub struct Correspondence {
    /// Strength of the evidence match.
    pub state: State,
    /// Snapshot-local candidates in the opposite baseline.
    pub candidates: Vec<String>,
    /// Explanation supplied by the revision matcher.
    pub reason: String,
}

/// Changes grouped by rule and recording path.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Group {
    /// Native qualified rule ID, or caller-owned check ID for explicit revisions.
    pub rule: String,
    /// Recording path for this side of the comparison.
    pub file: String,
    /// Group totals; unchanged evidence is omitted.
    pub counts: Counts,
    /// Newly accepted occurrences.
    pub added: Vec<Change>,
    /// Occurrences removed from the baseline; this does not establish a fix.
    pub removed: Vec<Change>,
}

/// Stored evaluation metadata changed for a logical document.
#[derive(Clone, Debug, Serialize)]
pub struct ScopeChange {
    /// Previous recording path.
    pub old_file: String,
    /// Current recording path.
    pub new_file: String,
    /// Previous evaluation scopes, including semantics and extraction versions.
    pub old: Vec<crate::artifacts::revisions::Evaluation>,
    /// Current evaluation scopes.
    pub new: Vec<crate::artifacts::revisions::Evaluation>,
}

/// Versioned acceptance review, without modifying either input.
#[derive(Clone, Debug, Serialize)]
pub struct Diff {
    /// Review schema version, independent of the baseline format version.
    pub version: u8,
    /// Whether any addition or removal has ambiguous or unassessed correspondence.
    pub uncertain: bool,
    /// Total accepted occurrences by disposition.
    pub counts: Counts,
    /// Deterministic rule/file groups, including unchanged counts only.
    pub groups: Vec<Group>,
    /// Cross-file totals in rule order.
    pub rules: Vec<RuleSummary>,
    /// Changed evaluation scopes of documents with entries in both baselines, even
    /// when neither side accepts findings. Clean documents have no entry.
    pub scope_changes: Vec<ScopeChange>,
}

impl Baseline {
    /// Compare accepted sets using the existing whole-census revision matcher.
    ///
    /// # Errors
    /// Rejects invalid revision contracts and comparisons exceeding matcher limits.
    pub fn diff(&self, newer: &Self) -> Result<Diff, String> {
        self.validate()?;
        newer.validate()?;
        let old_by_document: BTreeMap<_, _> = self
            .entries
            .iter()
            .map(|(path, entry)| (&entry.revision.document, (path, entry)))
            .collect();
        let new_by_document: BTreeMap<_, _> = newer
            .entries
            .iter()
            .map(|(path, entry)| (&entry.revision.document, (path, entry)))
            .collect();
        let mut groups = BTreeMap::new();
        let mut scope_changes = Vec::new();
        let mut retained = BTreeMap::new();
        for (path, current) in &newer.entries {
            let prior = old_by_document.get(&current.revision.document).copied();
            if let Some((old_path, old)) = prior {
                let old_scopes: BTreeSet<_> = old.revision.evaluations.iter().collect();
                let new_scopes: BTreeSet<_> = current.revision.evaluations.iter().collect();
                if old_scopes != new_scopes {
                    scope_changes.push(ScopeChange {
                        old_file: old_path.clone(),
                        new_file: path.clone(),
                        old: old_scopes.into_iter().cloned().collect(),
                        new: new_scopes.into_iter().cloned().collect(),
                    });
                }
            }
            let ids = collect(path, current, prior.map(|(_, e)| e), None, &mut groups)?;
            retained.insert(&current.revision.document, ids);
        }
        // Scope guards can be asymmetric. Only forward matches remove old
        // acceptances from the removal list; reverse matches explain evidence.
        for (path, prior) in &self.entries {
            let current = new_by_document
                .get(&prior.revision.document)
                .map(|(_, e)| *e);
            let empty = BTreeSet::new();
            let ids = retained.get(&prior.revision.document).unwrap_or(&empty);
            collect(path, prior, current, Some(ids), &mut groups)?;
        }
        let groups: Vec<Group> = groups.into_values().collect();
        let counts = Counts {
            added: groups.iter().map(|g| g.counts.added).sum(),
            removed: groups.iter().map(|g| g.counts.removed).sum(),
            unchanged: groups.iter().map(|g| g.counts.unchanged).sum(),
        };
        let uncertain = groups
            .iter()
            .flat_map(|g| g.added.iter().chain(&g.removed))
            .any(|c| matches!(c.correspondence.state, State::Ambiguous | State::Unassessed));
        Ok(Diff {
            version: 2,
            rules: summarize(&groups),
            uncertain,
            counts,
            groups,
            scope_changes,
        })
    }
}

fn collect(
    path: &str,
    entry: &Acceptance,
    other: Option<&Acceptance>,
    retained: Option<&BTreeSet<String>>,
    groups: &mut BTreeMap<(String, String), Group>,
) -> Result<BTreeSet<String>, String> {
    let additions = retained.is_none();
    let mut matched_ids = BTreeSet::new();
    let matches = other
        .map(|other| other.apply(&entry.revision))
        .transpose()?;
    for (index, occurrence) in entry.revision.occurrences.iter().enumerate() {
        if !entry.accepted.contains(&occurrence.id) {
            continue;
        }
        let correspondence = matches.as_ref().map_or_else(
            || Match {
                current: occurrence.id.clone(),
                candidates: Vec::new(),
                state: State::Unmatched,
                reason: "other baseline records no findings for this document".into(),
                accepted: false,
            },
            |comparison| comparison.matches[index].clone(),
        );
        if retained.is_some_and(|ids| ids.contains(&occurrence.id)) {
            continue;
        }
        let rule = rule_name(&occurrence.evaluation.check);
        let group = groups
            .entry((rule.clone(), path.into()))
            .or_insert_with(|| Group {
                rule,
                file: path.into(),
                ..Group::default()
            });
        if correspondence.accepted && additions {
            matched_ids.extend(correspondence.candidates.iter().cloned());
            group.counts.unchanged += 1;
        } else {
            let change = Change {
                occurrence: occurrence.clone(),
                observations: observations(entry, other, occurrence, &correspondence),
                correspondence: Correspondence {
                    state: correspondence.state,
                    candidates: correspondence.candidates,
                    reason: correspondence.reason,
                },
            };
            if additions {
                group.counts.added += 1;
                group.added.push(change);
            } else {
                group.counts.removed += 1;
                group.removed.push(change);
            }
        }
    }
    Ok(matched_ids)
}

fn rule_name(check: &str) -> String {
    crate::rule_id::check_rule(check).into()
}

fn observations(
    entry: &Acceptance,
    other: Option<&Acceptance>,
    item: &Occurrence,
    correspondence: &Match,
) -> Vec<Observation> {
    use Observation::{
        AcceptanceEdit, CauseUnknown, CheckMissing, ExtractionChanged, IdentityChanged,
        RepresentationChanged, ScopeChanged, SourceChanged,
    };
    let Some(other) = other else {
        return vec![CauseUnknown];
    };
    let mut facts = vec![
        if correspondence.state == State::Exact && !correspondence.accepted {
            AcceptanceEdit
        } else {
            CauseUnknown
        },
    ];
    if entry.revision.snapshot != other.revision.snapshot {
        facts.push(SourceChanged);
    }
    if entry.revision.representation != other.revision.representation {
        facts.push(RepresentationChanged);
    }
    let evaluation = &item.evaluation;
    let scopes: Vec<_> = other
        .revision
        .evaluations
        .iter()
        .filter(|e| e.check == evaluation.check)
        .collect();
    if scopes.is_empty() {
        facts.push(CheckMissing);
    } else {
        if scopes
            .iter()
            .all(|e| !e.semantics.is_empty() && e.semantics != evaluation.semantics)
        {
            facts.push(IdentityChanged);
        }
        if scopes
            .iter()
            .all(|e| !e.extraction.is_empty() && e.extraction != evaluation.extraction)
        {
            facts.push(ExtractionChanged);
        }
        if scopes
            .iter()
            .all(|e| !e.scope.is_empty() && e.scope != evaluation.scope)
        {
            facts.push(ScopeChanged);
        }
    }
    facts
}
