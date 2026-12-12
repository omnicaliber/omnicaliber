//! Incremental synchronous checks using a single file's Git unified diff.
//!
//! Hosts retain one runner per document and supply the diff from its last successful
//! snapshot. Parsing and suppressions always use the current snapshot. A missing,
//! stale, or unsupported diff causes a full check, never a partial report.
//!
//! ```
//! use omnicaliber_core::{execution::incremental::IncrementalLint, artifacts::markdown::Document};
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let registry = omnicaliber_core::rule_definition::Registry::new(rules_unslop::suite())?;
//! let rule = registry.configure("omnicaliber/no-em-dash", serde_json::json!({}))?;
//! let mut runner = IncrementalLint::new(vec![rule])?;
//! runner.lint(&Document::parse("a—b\n"), None);
//! let report = runner.lint(
//!     &Document::parse("intro\na—b\n"),
//!     Some("@@ -0,0 +1 @@\n+intro\n"),
//! );
//! assert_eq!(runner.counts().reused, 1);
//! assert_eq!(report.artifacts()[0].findings()[0].primary().span, 7..10);
//! # Ok(())
//! # }
//! ```
use super::{
    applicability::Runner,
    rule_executor::Executor,
    run_results::{Completion, RunReport},
    synchronous::{OccurrenceGroup, PreparedOccurrences},
};
use crate::formats::InputKind;
use std::{collections::HashMap, ops::Range};

use crate::{
    artifacts::markdown::{Document, ProseError},
    rules::{Locality, Rule},
};

/// Work performed by the last successful incremental run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CheckCounts {
    /// Occurrence judgments evaluated, including passing numeric ranges.
    pub checked: usize,
    /// Occurrence judgments reused from the previous snapshot.
    pub reused: usize,
    /// Distinct rules evaluated in full: every rule without occurrence locality.
    pub documents: usize,
}

#[derive(Clone, Debug)]
struct Candidate {
    policy: usize,
    span: Range<usize>,
    dependency: Range<usize>,
    eligible: bool,
}

/// Retained judgments for one document with a fixed rule configuration.
///
/// Construct a new runner when configuration changes. This runner supports the
/// synchronous rules only; async and cross-artifact checks keep their full runners.
/// It returns all current findings, including findings outside changed lines.
pub struct IncrementalLint {
    rules: Vec<Rule>,
    source: Option<String>,
    candidates: Vec<Candidate>,
    counts: CheckCounts,
}

impl IncrementalLint {
    /// Start without reusable results.
    ///
    /// # Errors
    /// Rejects async rules and rules that need other files' contents, just like
    /// the synchronous full runner.
    pub fn new(rules: Vec<Rule>) -> Result<Self, ProseError> {
        Runner::synchronous(InputKind::Markdown)
            .validate(&rules, true)
            .map_err(|error| ProseError(error.reason.into()))?;
        Ok(Self {
            rules,
            source: None,
            candidates: Vec::new(),
            counts: CheckCounts::default(),
        })
    }

    /// Counts from the most recent successful run.
    #[must_use]
    pub fn counts(&self) -> CheckCounts {
        self.counts
    }

    /// Check a current snapshot, optionally reusing judgments through Git hunks.
    ///
    /// Supply a single-file unified diff, preferably `git diff --no-ext-diff
    /// --no-textconv --no-color --unified=0 OLD -- FILE`, whose old side is the last
    /// successful snapshot and whose new side is `document`. Unchanged hunk
    /// prefixes and suffixes are retained; interior context can cause extra checks. Both indexed and
    /// working-tree edits must be included. No Git process or repository is required.
    ///
    /// Failed checks remain in the report beside valid findings. Only complete runs
    /// replace the retained state, so a failed run never becomes a reuse baseline.
    pub fn lint(&mut self, document: &Document<'_>, diff: Option<&str>) -> RunReport {
        let source = document.source();
        let reusable = self.reusable(source, diff);
        let mut counts = CheckCounts::default();
        let prose = document.prose();
        let mut candidates = Vec::new();
        let mut prepared = PreparedOccurrences { groups: Vec::new() };
        for rule in &self.rules {
            let Executor::Prose(check) = rule.executor() else {
                continue;
            };
            let Some(policy) = check.occurrence_policy() else {
                continue;
            };
            if prepared
                .groups
                .iter()
                .any(|group| std::ptr::eq(group.policy, policy))
            {
                continue;
            }
            let policy_index = prepared.groups.len();
            let found = match prose.find(policy.pattern) {
                Ok(found) => found,
                Err(error) => {
                    prepared.groups.push(OccurrenceGroup {
                        policy,
                        occurrences: Err(error),
                    });
                    continue;
                }
            };
            let mut occurrences = Vec::new();
            for occurrence in found {
                let span = occurrence.spans[0].clone();
                let dependency = policy.dependency(document, &occurrence);
                let key = (
                    policy_index,
                    span.start,
                    span.end,
                    dependency.start,
                    dependency.end,
                );
                let eligible = if let Some(eligible) = reusable.get(&key) {
                    counts.reused += 1;
                    *eligible
                } else {
                    counts.checked += 1;
                    policy.eligible(document, &occurrence)
                };
                candidates.push(Candidate {
                    policy: policy_index,
                    span,
                    dependency,
                    eligible,
                });
                if eligible {
                    occurrences.push(occurrence);
                }
            }
            prepared.groups.push(OccurrenceGroup {
                policy,
                occurrences: Ok(occurrences),
            });
        }
        counts.documents = self
            .rules
            .iter()
            .filter(|rule| rule.locality() != Locality::Occurrence)
            .map(Rule::id)
            .collect::<std::collections::HashSet<_>>()
            .len();
        let report =
            super::synchronous::lint_document_prepared(document, &self.rules, &prose, &prepared);
        if report.completion() == Completion::Complete {
            self.source = Some(source.to_owned());
            self.candidates = candidates;
            self.counts = counts;
        }
        report
    }

    /// Retained eligibility judgments keyed by their current policy, span, and dependency.
    fn reusable(&self, source: &str, diff: Option<&str>) -> HashMap<CandidateKey, bool> {
        let Some(mapping) = self
            .source
            .as_deref()
            .zip(diff)
            .and_then(|(old, diff)| unchanged_ranges(old, source, diff))
        else {
            return HashMap::new();
        };
        self.candidates
            .iter()
            .filter_map(|candidate| {
                let span = translate(&candidate.span, &mapping)?;
                let dependency = translate(&candidate.dependency, &mapping)?;
                Some((
                    (
                        candidate.policy,
                        span.start,
                        span.end,
                        dependency.start,
                        dependency.end,
                    ),
                    candidate.eligible,
                ))
            })
            .collect()
    }
}

type CandidateKey = (usize, usize, usize, usize, usize);

fn translate(
    span: &Range<usize>,
    mapping: &[(Range<usize>, Range<usize>)],
) -> Option<Range<usize>> {
    let index = mapping.partition_point(|(old, _)| old.end < span.end);
    let (old, new) = mapping.get(index)?;
    (old.start <= span.start && span.end <= old.end)
        .then(|| new.start + (span.start - old.start)..new.start + (span.end - old.start))
}

// Hunk headers are only hints. Verify every purportedly unchanged byte against
// both snapshots before allowing reuse, including the tail and empty diffs.
fn unchanged_ranges(old: &str, new: &str, diff: &str) -> Option<Vec<(Range<usize>, Range<usize>)>> {
    let mut mapping = Vec::new();
    let old_lines = line_offsets(old);
    let new_lines = line_offsets(new);
    let (mut old_end, mut new_end) = (0, 0);
    let mut files = 0;
    for line in diff.lines() {
        if line.starts_with("diff --git ") {
            files += 1;
            if files > 1 {
                return None;
            }
        }
        if line.starts_with("@@@")
            || line.contains("GIT binary patch")
            || line.starts_with("Binary files ")
        {
            return None;
        }
        if !line.starts_with("@@") {
            continue;
        }
        let mut parts = line.split_whitespace();
        if parts.next()? != "@@" {
            return None;
        }
        let old_range = line_range(&old_lines, parts.next()?.strip_prefix('-')?)?;
        let new_range = line_range(&new_lines, parts.next()?.strip_prefix('+')?)?;
        if parts.next()? != "@@" || old_range.start < old_end || new_range.start < new_end {
            return None;
        }
        let old_gap = old_end..old_range.start;
        let new_gap = new_end..new_range.start;
        if old.get(old_gap.clone())? != new.get(new_gap.clone())? {
            return None;
        }
        mapping.push((old_gap, new_gap));
        matching_edges(old, new, &old_range, &new_range, &mut mapping);
        old_end = old_range.end;
        new_end = new_range.end;
    }
    if old.get(old_end..)? != new.get(new_end..)? {
        return None;
    }
    mapping.push((old_end..old.len(), new_end..new.len()));
    Some(mapping)
}

fn matching_edges(
    old: &str,
    new: &str,
    old_range: &Range<usize>,
    new_range: &Range<usize>,
    mapping: &mut Vec<(Range<usize>, Range<usize>)>,
) {
    let old_text = &old[old_range.clone()];
    let new_text = &new[new_range.clone()];
    let prefix: usize = old_text
        .chars()
        .zip(new_text.chars())
        .take_while(|(a, b)| a == b)
        .map(|(ch, _)| ch.len_utf8())
        .sum();
    let suffix: usize = old_text[prefix..]
        .chars()
        .rev()
        .zip(new_text[prefix..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(ch, _)| ch.len_utf8())
        .sum();
    if prefix > 0 {
        mapping.push((
            old_range.start..old_range.start + prefix,
            new_range.start..new_range.start + prefix,
        ));
    }
    if suffix > 0 {
        mapping.push((
            old_range.end - suffix..old_range.end,
            new_range.end - suffix..new_range.end,
        ));
    }
}

fn line_offsets(source: &str) -> Vec<usize> {
    let mut offsets: Vec<_> = source
        .split_inclusive('\n')
        .scan(0, |offset, line| {
            let start = *offset;
            *offset += line.len();
            Some(start)
        })
        .collect();
    offsets.push(source.len());
    offsets
}

fn line_range(offsets: &[usize], field: &str) -> Option<Range<usize>> {
    let (start, count) = field.split_once(',').unwrap_or((field, "1"));
    let start = start.parse::<usize>().ok()?;
    let count = count.parse::<usize>().ok()?;
    let first = if count == 0 {
        start
    } else {
        start.checked_sub(1)?
    };
    Some(*offsets.get(first)?..*offsets.get(first.checked_add(count)?)?)
}
