//! Compare unfiltered evaluations without loading a project or running its rules.
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};

use omnicaliber_core::execution::run_results::RunReport;
use omnicaliber_core::finding_management::baseline::diagnostic_digest;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(clap::Args)]
pub(crate) struct Options {
    /// Earlier --save-run report.
    old: PathBuf,
    /// Later --save-run report.
    new: PathBuf,
    #[arg(long, value_parser = ["text", "json"], default_value = "text")]
    output_format: String,
}

pub(crate) fn save(path: &Path, report: &RunReport, format: Option<&str>) -> Result<(), String> {
    let mut document = serde_json::to_value(report).map_err(|e| e.to_string())?;
    let registry = crate::composition::registry()?;
    document["format_override"] = json!(format);
    document["saved_run"] = json!(1);
    document["tool_version"] = json!(env!("CARGO_PKG_VERSION"));
    for (index, artifact) in report.artifacts().iter().enumerate() {
        let record = &mut document["artifacts"][index];
        let local_rules: Vec<_> = artifact
            .selected()
            .iter()
            .filter(|rule| {
                registry.get(rule.as_str()).is_some_and(|descriptor| {
                    descriptor.metadata().locality() != omnicaliber_core::rules::Locality::Project
                })
            })
            .collect();
        record["local_rules"] = json!(local_rules);
        record["has_directives"] = json!(artifact.has_directives());
        for (i, finding) in artifact.findings().iter().enumerate() {
            record["findings"][i]["fingerprint"] = json!(diagnostic_digest(finding)?);
        }
    }
    let bytes = serde_json::to_vec(&document).map_err(|e| e.to_string())?;
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

#[derive(Deserialize)]
struct Run {
    version: u32,
    #[serde(rename = "saved_run")]
    schema: u32,
    tool_version: String,
    format_override: Value,
    planned: bool,
    command: Command,
    completion: String,
    gate: String,
    artifacts: Vec<Artifact>,
    #[serde(default)]
    file_sets: Vec<Value>,
}

#[derive(Deserialize, Serialize)]
struct Command {
    outcome: String,
    notifications: Vec<Value>,
}

#[derive(Deserialize)]
struct Artifact {
    path: String,
    snapshot: Value,
    revision: Value,
    selected: Vec<String>,
    local_rules: Vec<String>,
    completed: Vec<String>,
    evaluation_identities: BTreeMap<String, String>,
    inputs: BTreeMap<String, BTreeMap<String, Value>>,
    has_directives: bool,
    #[serde(default)]
    skipped: Vec<Value>,
    #[serde(default)]
    unread: Vec<Value>,
    failures: Vec<Value>,
    outcomes: Vec<Value>,
    execution_errors: Vec<Value>,
    findings: Vec<Finding>,
}

#[derive(Deserialize, Serialize)]
struct Finding {
    rule_id: String,
    fingerprint: String,
    message: String,
    severity: String,
    accepted: bool,
    low_confidence: bool,
    confidence: Option<f64>,
    #[serde(default)]
    derivations: Vec<String>,
    fragments: Vec<Fragment>,
}

#[derive(Deserialize, Serialize)]
struct Fragment {
    source: String,
    path: Option<String>,
    excerpt: String,
    line: usize,
    column: usize,
    context_occurrences: usize,
    evidence: Value,
}

impl Run {
    fn read(path: &Path) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let run: Self = serde_json::from_slice(&bytes)
            .map_err(|e| format!("{}: expected --save-run JSON: {e}", path.display()))?;
        if run.version != 4
            || run.schema != 1
            || run.tool_version.is_empty()
            || run.planned
            || !matches!(run.command.outcome.as_str(), "succeeded" | "failed")
            || !matches!(
                (run.completion.as_str(), run.gate.as_str()),
                ("complete", "clean" | "findings") | ("partial", "error")
            )
            || run.artifacts.iter().any(|a| {
                a.path.is_empty()
                    || a.completed.iter().any(|r| !a.selected.contains(r))
                    || a.findings.iter().any(|f| {
                        f.fragments.is_empty() || f.fingerprint.is_empty() || f.rule_id.is_empty()
                    })
            })
        {
            return Err(format!(
                "{}: invalid or incompatible saved run",
                path.display()
            ));
        }
        Ok(run)
    }

    fn status(&self) -> Value {
        json!({"command":self.command,"completion":self.completion,"gate":self.gate,"tool_version":self.tool_version})
    }

    fn paths(&self) -> BTreeMap<&str, Vec<&Artifact>> {
        let mut paths = BTreeMap::<_, Vec<_>>::new();
        for a in &self.artifacts {
            paths.entry(a.path.as_str()).or_default().push(a);
        }
        paths
    }
}

#[derive(Serialize, PartialEq)]
struct Scope<'a> {
    completed: bool,
    identity: Option<&'a String>,
    inputs: Option<&'a BTreeMap<String, Value>>,
    file_set: bool,
    format_override: &'a Value,
    extraction: Value,
    gaps: Vec<&'static str>,
}

fn scopes<'a>(run: &'a Run, artifacts: &[&'a Artifact], rule: &str) -> Vec<Scope<'a>> {
    artifacts
        .iter()
        .filter(|a| a.selected.iter().any(|r| r == rule))
        .map(|a| {
            let mut gaps = Vec::new();
            if !a.local_rules.iter().any(|id| id == rule) {
                gaps.push("dependency scope extends beyond this artifact or is unknown");
            }
            if !a.snapshot["digest"].is_string() {
                gaps.push("missing snapshot");
            }
            if a.has_directives {
                gaps.push("inline directives");
            }
            if !a.unread.is_empty() {
                gaps.push("unread text");
            }
            if !a.failures.is_empty() || !a.outcomes.is_empty() || !a.execution_errors.is_empty() {
                gaps.push("artifact incomplete");
            }
            if a.skipped.iter().any(|s| s["rule"] == rule) {
                gaps.push("skipped");
            }
            let inputs = a.inputs.get(rule);
            if inputs.is_some_and(|map| {
                map.values()
                    .any(|i| !i["error"].is_null() || i["snapshot"].is_null())
            }) {
                gaps.push("missing dependency");
            }
            let file_set = run.file_sets.iter().any(|s| s["rule"] == rule);
            if file_set {
                gaps.push("file set requires project context");
            }
            let extraction = if a.revision.is_null() {
                Value::Null
            } else {
                let evaluations = &a.revision["evaluations"];
                if !a.revision["failures"].as_array().is_some_and(Vec::is_empty)
                    || !evaluations.as_array().is_some_and(|es| {
                        !es.is_empty()
                            && es
                                .iter()
                                .all(|e| e["complete"] == true && e["absence_complete"] == true)
                    })
                {
                    gaps.push("incomplete extraction");
                }
                evaluations.clone()
            };
            Scope {
                completed: a.completed.iter().any(|r| r == rule),
                identity: a.evaluation_identities.get(rule),
                inputs,
                file_set,
                format_override: &run.format_override,
                extraction,
                gaps,
            }
        })
        .collect()
}

fn scope_changes(old: &[Scope<'_>], new: &[Scope<'_>]) -> BTreeSet<&'static str> {
    let mut reasons = BTreeSet::new();
    if let ([a], [b]) = (old, new) {
        if a.format_override != b.format_override {
            reasons.insert("input format override changed");
        }
        if a.identity != b.identity {
            reasons.insert("evaluation identity changed");
        }
        if a.inputs != b.inputs {
            reasons.insert("dependencies changed");
        }
        if a.extraction != b.extraction {
            reasons.insert("extraction changed");
        }
        if !a.completed {
            reasons.insert("old incomplete");
        }
        if !b.completed {
            reasons.insert("new incomplete");
        }
    } else if old.len() > 1 || new.len() > 1 {
        reasons.insert("multiple routes");
    }
    for scope in old.iter().chain(new) {
        reasons.extend(scope.gaps.iter().copied());
        if scope.identity.is_none() {
            reasons.insert("missing evaluation identity");
        }
    }
    reasons
}

fn gaps(artifacts: &[&Artifact]) -> Vec<Value> {
    let mut issues = Vec::new();
    for a in artifacts {
        if a.has_directives {
            issues.push(json!({"inline_directives":true}));
        }
        for (kind, items) in [
            ("skipped", &a.skipped),
            ("unread", &a.unread),
            ("failure", &a.failures),
            ("outcome", &a.outcomes),
            ("execution_error", &a.execution_errors),
        ] {
            issues.extend(items.iter().map(|item| json!({kind:item})));
        }
    }
    issues
}

#[derive(Default, Serialize)]
struct Counts {
    new: usize,
    resolved: usize,
    changed: usize,
    unchanged: usize,
    uncertain: usize,
}

#[derive(Default, Serialize)]
struct Diff {
    version: u32,
    old: Value,
    new: Value,
    counts: Counts,
    coverage: Vec<Value>,
    findings: Vec<Value>,
}

fn groups<'a>(artifacts: &[&'a Artifact], rule: &str) -> BTreeMap<String, Vec<&'a Finding>> {
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for f in artifacts
        .iter()
        .flat_map(|a| &a.findings)
        .filter(|f| f.rule_id == rule)
    {
        let roles: Vec<_> = f
            .fragments
            .iter()
            .map(|frag| (&frag.path, &frag.source))
            .collect();
        let key = json!([f.fingerprint, f.derivations, roles]).to_string();
        groups.entry(key).or_default().push(f);
    }
    groups
}

impl Diff {
    fn compare(old: &Run, new: &Run) -> Self {
        let mut diff = Self {
            version: 1,
            old: old.status(),
            new: new.status(),
            ..Self::default()
        };
        if old.file_sets != new.file_sets || !new.file_sets.is_empty() {
            diff.coverage
                .push(json!({"kind":"file_sets","old":old.file_sets,"new":new.file_sets}));
        }
        let left = old.paths();
        let right = new.paths();
        for path in left.keys().chain(right.keys()).collect::<BTreeSet<_>>() {
            let a = left.get(path).map_or(&[][..], Vec::as_slice);
            let b = right.get(path).map_or(&[][..], Vec::as_slice);
            let before = gaps(a);
            let after = gaps(b);
            if a.is_empty()
                || b.is_empty()
                || !before.is_empty()
                || !after.is_empty()
                || a.len() != b.len()
            {
                let kind = if a.is_empty() {
                    "artifact_added"
                } else if b.is_empty() {
                    "artifact_removed"
                } else {
                    "artifact_scope"
                };
                diff.coverage.push(json!({"kind":kind,"path":path,"old":before,"new":after,"routes":[a.len(),b.len()]}));
            }
            let rules: BTreeSet<_> = a
                .iter()
                .chain(b)
                .flat_map(|item| {
                    item.selected
                        .iter()
                        .chain(item.findings.iter().map(|f| &f.rule_id))
                })
                .collect();
            for rule in rules {
                let prev = scopes(old, a, rule);
                let next = scopes(new, b, rule);
                let comparable = old.tool_version == new.tool_version
                    && prev == next
                    && matches!(next.as_slice(),[s] if s.completed && s.gaps.is_empty() && s.identity.is_some_and(|id|!id.is_empty()));
                if prev != next
                    || next.iter().any(|s| {
                        !s.completed
                            || s.identity.is_none()
                            || s.gaps.contains(&"missing dependency")
                    })
                    || next.len() > 1
                {
                    let kind = if prev.is_empty() {
                        "rule_added"
                    } else if next.is_empty() {
                        "rule_removed"
                    } else {
                        "rule_scope"
                    };
                    let reasons = scope_changes(&prev, &next);
                    diff.coverage.push(json!({"kind":kind,"path":path,"rule":rule,"old":prev,"new":next,"reasons":reasons}));
                }
                diff.match_rule(path, groups(a, rule), groups(b, rule), comparable);
            }
        }
        diff
    }

    fn match_rule(
        &mut self,
        path: &str,
        old: BTreeMap<String, Vec<&Finding>>,
        mut new: BTreeMap<String, Vec<&Finding>>,
        comparable: bool,
    ) {
        for (key, prior) in old {
            let current = new.remove(&key).unwrap_or_default();
            let state = match (prior.as_slice(), current.as_slice()) {
                (_, [])
                    if comparable
                        && prior.iter().flat_map(|f| &f.fragments).all(|frag| {
                            frag.evidence["representation"]["kind"] == "Source"
                                || frag.context_occurrences == 1
                        }) =>
                {
                    self.counts.resolved += prior.len();
                    "resolved"
                }
                ([a], [b])
                    if a.fragments
                        .iter()
                        .chain(&b.fragments)
                        .all(|f| f.context_occurrences == 1) =>
                {
                    if a.message == b.message
                        && a.severity == b.severity
                        && a.accepted == b.accepted
                        && a.confidence == b.confidence
                        && a.low_confidence == b.low_confidence
                    {
                        self.counts.unchanged += 1;
                        continue;
                    }
                    self.counts.changed += 1;
                    "changed"
                }
                _ => {
                    self.counts.uncertain += prior.len();
                    "uncertain"
                }
            };
            self.findings.push(json!({"path":path,"state":state,"old":prior,"new":current,"comparable":comparable}));
        }
        for current in new.into_values() {
            self.counts.new += current.len();
            self.findings.push(
                json!({"path":path,"state":"new","old":[],"new":current,"comparable":comparable}),
            );
        }
    }
}

fn render(diff: &Diff) -> String {
    use std::fmt::Write as _;
    let c = &diff.counts;
    let mut text = format!(
        "{} new, {} resolved, {} changed, {} unchanged, {} uncertain\n",
        c.new, c.resolved, c.changed, c.unchanged, c.uncertain
    );
    for (side, status) in [("old", &diff.old), ("new", &diff.new)] {
        let _ = writeln!(
            text,
            "{side} {}: command {}, {}, gate {}",
            status["tool_version"],
            status["command"]["outcome"],
            status["completion"],
            status["gate"]
        );
        for note in status["command"]["notifications"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let _ = writeln!(text, "  {}", note["message"]);
        }
    }
    for entry in &diff.coverage {
        if let Some(reasons) = entry.get("reasons") {
            let _ = writeln!(
                text,
                "{} {} {} {}",
                entry["kind"], entry["path"], entry["rule"], reasons
            );
            continue;
        }
        let _ = writeln!(
            text,
            "{} {} {}: {} -> {}",
            entry["kind"].as_str().unwrap_or_default(),
            entry["path"],
            entry["rule"].as_str().unwrap_or_default(),
            entry["old"],
            entry["new"]
        );
    }
    for group in &diff.findings {
        for side in ["old", "new"] {
            for f in group[side].as_array().into_iter().flatten() {
                let frag = &f["fragments"][0];
                let _ = writeln!(
                    text,
                    "{} {side} {}:{}:{} {} {} {} {} accepted={} low_confidence={} confidence={}",
                    group["state"].as_str().unwrap_or_default(),
                    group["path"],
                    frag["line"],
                    frag["column"],
                    f["rule_id"],
                    f["severity"],
                    f["message"],
                    frag["excerpt"],
                    f["accepted"],
                    f["low_confidence"],
                    f["confidence"]
                );
            }
        }
    }
    text
}

pub(crate) fn run(options: &Options) -> Result<u8, String> {
    let result =
        Run::read(&options.old).and_then(|old| Ok(Diff::compare(&old, &Run::read(&options.new)?)));
    let (output, status) = match (result, options.output_format.as_str()) {
        (Ok(diff), "json") => (serde_json::to_string(&diff).map_err(|e| e.to_string())?, 0),
        (Ok(diff), _) => (render(&diff), 0),
        (Err(error), "json") => (json!({"version":1,"error":error}).to_string(), 2),
        (Err(error), _) => return Err(error),
    };
    writeln!(std::io::stdout().lock(), "{}", output.trim_end()).map_err(|e| e.to_string())?;
    Ok(status)
}
