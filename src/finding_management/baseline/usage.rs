//! Coverage for reviewing acceptances after the host has combined all inputs.
use super::Baseline;
use crate::execution::run_results::{ArtifactReport, FileSetRecord, RunReport};
#[cfg(not(target_arch = "wasm32"))]
use crate::execution::run_results::{BaselineNotice, BaselineUsage};
use crate::rule_id::check_rule;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

fn known(declaration: &Value) -> bool {
    declaration["values"].as_object().is_some_and(|values| {
        values.iter().all(|(key, value)| {
            !key.trim().is_empty() && value.as_str().is_some_and(|s| !s.is_empty())
        })
    })
}

type Paths<'a> = BTreeMap<&'a String, Option<&'a ArtifactReport>>;

fn index(report: &RunReport) -> Paths<'_> {
    let mut paths = BTreeMap::new();
    for artifact in report.artifacts() {
        paths
            .entry(artifact.path())
            .and_modify(|a| *a = None)
            .or_insert(Some(artifact));
    }
    paths
}

fn subjects_covered(record: &FileSetRecord, comparison: &Value, paths: &Paths<'_>) -> bool {
    let dependencies = &comparison["subject_dependencies"];
    let subjects = comparison["subjects"].as_array();
    let keys: BTreeSet<_> = subjects
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if let Some(subjects) = subjects
        && (subjects.len() != keys.len()
            || keys.iter().any(|s| s.trim().is_empty())
            || record
                .worker_targets
                .is_some_and(|count| count as usize != keys.len()))
    {
        return false;
    }
    if !dependencies.is_null()
        && (subjects.is_none()
            || !dependencies.as_object().is_some_and(|map| {
                map.len() == keys.len() && keys.iter().all(|key| known(&dependencies[*key]))
            }))
    {
        return false;
    }
    paths
        .values()
        .flatten()
        .flat_map(|a| a.findings())
        .filter(|f| f.rule_id == record.rule)
        .all(|f| match (subjects, f.subject.as_deref()) {
            (None, None) => true,
            (Some(_), Some(key)) => keys.contains(key),
            _ => false,
        })
}

// Member bytes can change during a repair. Keep the inputs that determine
// what the rule examined, including peers with no findings of their own.
fn scope(record: &FileSetRecord, paths: &Paths<'_>) -> Option<String> {
    let comparison = record.comparison.as_ref()?;
    if !record.failures.is_empty()
        || record.suppressed != 0
        || record.withheld != 0
        || record.worker_targets == Some(0)
        || !known(&comparison["dependencies"])
        || !subjects_covered(record, comparison, paths)
    {
        return None;
    }
    let mut comparison = comparison.clone();
    if let Some(subjects) = comparison["subjects"].as_array_mut() {
        subjects.sort_unstable_by(|a, b| a.as_str().cmp(&b.as_str()));
    }
    let mut sets = BTreeMap::new();
    for (name, set) in &record.sets {
        if !set.complete || !set.unlisted.is_empty() {
            return None;
        }
        let mut members = BTreeMap::new();
        for member in &set.members {
            let mut evidence = member.collection.clone()?;
            if member.error.is_some()
                || member.snapshot.is_none()
                || evidence["directives"] != false
                || evidence["policy"]["enabled"] != true
                || !known(&evidence["dependencies"])
                || (evidence["adapter"] == true && !known(&evidence["adapter_dependencies"]))
                || (evidence["views"]["references"] == true && !evidence["references"].is_string())
                || paths
                    .get(&member.path)
                    .is_some_and(|a| a.is_none_or(|a| a.snapshot() != &member.snapshot))
            {
                return None;
            }
            if let Some(view) = evidence["semantic_view"].as_object_mut() {
                view.remove("spans");
                view.remove("reused");
            }
            members.insert(&member.path, evidence);
        }
        sets.insert(
            name,
            (set.files.as_slice(), set.exclude.as_slice(), members),
        );
    }
    Some(crate::execution::identity::digest(
        "baseline-file-set-v1",
        &json!([record.identity, sets, comparison]),
    ))
}

impl Baseline {
    pub(super) fn capture_scopes(&mut self, report: &RunReport) {
        let paths = index(report);
        let rules: BTreeSet<_> = self
            .entries
            .values()
            .flat_map(|entry| &entry.revision.occurrences)
            .map(|item| check_rule(&item.evaluation.check))
            .collect();
        for record in report.file_sets() {
            if rules.contains(record.rule.as_str())
                && let Some(key) = scope(record, &paths)
            {
                self.file_set_scopes.insert(record.rule.to_string(), key);
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn review(
        &self,
        report: &RunReport,
        verify_rule: impl Fn(&str, bool) -> Result<(), &'static str>,
    ) -> Vec<BaselineNotice> {
        let mut notices = Vec::new();
        let paths = index(report);
        let sets: BTreeMap<_, _> = report
            .file_sets()
            .iter()
            .map(|record| (record.rule.as_str(), (record, scope(record, &paths))))
            .collect();
        for (path, entry) in &self.entries {
            let records = paths.get(path);
            let artifact = records.copied().flatten();
            let comparison = artifact.and_then(|a| a.comparison().as_ref());
            let mut candidates = BTreeMap::new();
            for matched in comparison.into_iter().flat_map(|c| &c.matches) {
                for id in &matched.candidates {
                    candidates.insert(id, matched);
                }
            }
            let previous: BTreeMap<_, _> = comparison
                .into_iter()
                .flat_map(|c| &c.previous)
                .map(|prior| (&prior.id, prior))
                .collect();
            for item in &entry.revision.occurrences {
                if !entry.accepted.contains(&item.id) {
                    continue;
                }
                let rule = check_rule(&item.evaluation.check);
                let candidate = candidates.get(&item.id);
                if candidate.is_some_and(|m| m.accepted) {
                    continue;
                }
                let set = sets.get(rule);
                let result = if report.planned()
                    || entry.revision.document.namespace != "path"
                    || entry.revision.document.id != *path
                {
                    Err("no comparable document")
                } else if matches!(records, Some(None)) {
                    Err("path checked more than once")
                } else if records.is_none()
                    && !set.is_some_and(|(record, _)| {
                        record
                            .sets
                            .values()
                            .any(|s| s.members.iter().any(|m| m.path == *path))
                    })
                {
                    Err(BaselineNotice::UNCHECKED)
                } else if candidate
                    .is_some_and(|m| m.state == crate::artifacts::revisions::State::Ambiguous)
                {
                    Err("ambiguous correspondence")
                } else if let Some((record, _)) = set
                    && record.identity != item.evaluation.semantics
                {
                    Err("evaluation identity changed")
                } else if let Some((_, key)) = set
                    && (key.is_none() || key.as_ref() != self.file_set_scopes.get(rule))
                {
                    Err("file-set coverage or dependencies changed or incomplete")
                } else if let Some(a) = artifact {
                    assess(
                        a,
                        rule,
                        &item.evaluation.semantics,
                        previous.get(&item.id).is_some_and(|p| p.resolved),
                    )
                } else {
                    // A clean peer may have only its collection record.
                    item.evaluation
                        .absence_complete
                        .then_some(())
                        .ok_or("incomplete coverage for file-set peer")
                };
                let result = result.and_then(|()| verify_rule(rule, set.is_some()));
                let (state, reason) = match result {
                    Ok(()) => (
                        BaselineUsage::Unused,
                        "absent after a complete compatible check",
                    ),
                    Err(reason) => (BaselineUsage::Unassessed, reason),
                };
                notices.push(BaselineNotice {
                    path: path.clone(),
                    rule: rule.into(),
                    occurrence: item.id.clone(),
                    message: item.message.clone(),
                    state,
                    reason,
                });
            }
        }
        notices
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn assess(
    a: &ArtifactReport,
    rule: &str,
    identity: &str,
    resolved: bool,
) -> Result<(), &'static str> {
    let id = a
        .selected()
        .iter()
        .find(|r| r.as_str() == rule)
        .ok_or("rule disabled or outside selection")?;
    if a.occurrence_identities
        .get(id)
        .or_else(|| a.evaluation_identities().get(id))
        .is_some_and(|value| value != identity)
    {
        return Err("evaluation identity changed");
    }
    if a.has_directives()
        || !a.unread().is_empty()
        || a.snapshot().is_none()
        || a.skipped().iter().any(|skip| skip.rule == rule)
        || !a.completed().contains(id)
        || !a.covers_absence(rule)
        || !resolved
    {
        return Err("incomplete coverage or uncertain correspondence");
    }
    Ok(())
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn duplicate_records_leave_the_acceptance_unassessed() {
    use crate::artifacts::markdown::Document;
    use crate::execution::run_results::ArtifactAccumulator;

    let mut baseline = Baseline::empty();
    let finding = crate::execution::Finding {
        rule_id: crate::rule_id::RuleId::from_static("test/check"),
        message: "bad label".into(),
        span: 0..3,
        finding_code: None,
        reference_type: None,
        structured: None,
        related: Vec::new(),
        frequency: None,
        confidence: None,
        fix: None,
    };
    baseline.record("a.md", &Document::parse("bad"), &finding, "v1");
    let artifact = || ArtifactAccumulator::new("a.md".into(), "v1", vec![]).finish();
    let report = RunReport::new(vec![artifact(), artifact()], false);
    let notices = baseline.review(&report, |_, _| Ok(()));
    assert_eq!(notices.len(), 1);
    assert!(matches!(notices[0].state, BaselineUsage::Unassessed));
    assert_eq!(notices[0].reason, "path checked more than once");
}
