//! Compare unfiltered evaluations without loading a project or running its rules.
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::Write;
use std::path::{Path, PathBuf};

use omnicaliber_core::execution::run_results::{LinkCheck, LinkChecks, LinkOutcome, RunReport};
use omnicaliber_core::finding_management::baseline::diagnostic_digest;
use omnicaliber_core::references::ArtifactRef;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(clap::Args)]
pub(crate) struct Options {
    /// Earlier --save-run report.
    old: PathBuf,
    /// Later --save-run report.
    new: PathBuf,
    /// Choose the output format for the report.
    #[arg(long, value_parser = ["text", "json"], default_value = "text")]
    output_format: String,
}

const UNSUPPORTED: &str = "saved runs cannot verify this rule's dependency scope";
const LINK_GAP: &str = "missing or inconsistent link lookup evidence";
const REFERENCES: &str = "omnicaliber/references-exist";

pub(crate) fn save(
    path: &Path,
    report: &RunReport,
    args: &super::Arguments,
    coverage: &crate::rule_coverage::Summary,
) -> Result<(), String> {
    let mut document = serde_json::to_value(report).map_err(|e| e.to_string())?;
    let registry = crate::composition::registry()?;
    document["requested"] = json!(args.files);
    document["format_override"] = json!(args.format);
    document["rule_coverage"] = json!(coverage);
    document["saved_run"] = json!(1);
    document["tool_version"] = json!(env!("CARGO_PKG_VERSION"));
    let cwd = std::env::current_dir().map_err(|error| error.to_string())?;
    for (index, artifact) in report.artifacts().iter().enumerate() {
        let record = &mut document["artifacts"][index];
        // Workers receive absolute paths even when the CLI reports relative paths.
        for (id, inputs) in artifact.inputs() {
            if let Some(primary) = inputs.get("primary")
                && primary
                    .evaluation
                    .as_ref()
                    .is_some_and(|e| e.get("document_rule").is_some())
                && (cwd.join(artifact.path()) == Path::new(&primary.path)
                    || crate::baseline::file_key(&cwd, Path::new(&primary.path))
                        .is_ok_and(|key| key == *artifact.path()))
            {
                record["inputs"][id]["primary"]["path"] = json!(artifact.path());
            }
        }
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
        if let [checks] = artifact.link_checks()
            && artifact
                .completed()
                .iter()
                .any(|id| id.as_str() == REFERENCES)
        {
            record["links"] = json!(checks);
        }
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
    links: Option<LinkChecks>,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    subject: Option<String>,
    #[serde(skip_serializing, rename = "finding_code")]
    code: Option<String>,
    #[serde(skip_serializing)]
    reference_type: Option<String>,
    #[serde(skip_serializing)]
    related: Vec<Value>,
    rule_id: String,
    fingerprint: String,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    model_explanation: Option<String>,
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
    #[serde(skip_serializing)]
    structured: Option<Value>,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    worker: Option<&'a Value>,
    file_set: bool,
    format_override: &'a Value,
    extraction: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    project: Option<(&'a str, &'a ArtifactRef)>,
    gaps: Vec<&'static str>,
}

fn link_checks(artifact: &Artifact) -> Option<&LinkChecks> {
    let links = artifact.links.as_ref()?;
    (links.count == links.occurrences.len()
        && !links.configuration.is_empty()
        && !links.snapshot.is_empty()
        && artifact.snapshot["digest"] == links.snapshot
        && !links.from.project.is_empty()
        && !links.from.path.is_empty()
        && !links.from.revision.is_empty())
    .then_some(links)
}

struct LinkIndex<'a> {
    checks: &'a LinkChecks,
    spans: BTreeMap<(usize, usize), &'a LinkCheck>,
    destinations: BTreeMap<&'a str, Vec<&'a LinkCheck>>,
}

impl<'a> LinkIndex<'a> {
    fn new(checks: &'a LinkChecks) -> Self {
        let mut spans = BTreeMap::new();
        let mut destinations = BTreeMap::<_, Vec<_>>::new();
        for link in &checks.occurrences {
            spans.insert((link.span.start, link.span.end), link);
            destinations
                .entry(link.destination.as_str())
                .or_default()
                .push(link);
        }
        Self {
            checks,
            spans,
            destinations,
        }
    }

    fn occurrence(&self, finding: &Finding) -> Option<&'a LinkCheck> {
        let [fragment] = finding.fragments.as_slice() else {
            return None;
        };
        if finding.reference_type.is_some()
            || !finding.derivations.is_empty()
            || fragment.evidence["representation"]["kind"] != "Source"
            || fragment.evidence["representation"]["original"]["digest"] != self.checks.snapshot
        {
            return None;
        }
        let span = &fragment.evidence["span"];
        let start = usize::try_from(span["start"].as_u64()?).ok()?;
        let end = usize::try_from(span["end"].as_u64()?).ok()?;
        self.spans.get(&(start, end)).copied()
    }

    fn resolution(&self, new: &Self, finding: &Finding) -> Option<&'static str> {
        let link = self.occurrence(finding)?;
        if finding.fragments[0].context_occurrences != 1
            || self.destinations.get(link.destination.as_str())?.len() != 1
            || !matches!(
                (&link.outcome, finding.code.as_deref()),
                (LinkOutcome::Missing, Some("missing"))
                    | (LinkOutcome::MissingFragment, Some("missing-fragment"))
            )
        {
            return None;
        }
        match new
            .destinations
            .get(link.destination.as_str())
            .map(Vec::as_slice)
        {
            None if self.checks.snapshot != new.checks.snapshot => Some("removed"),
            Some(
                [
                    LinkCheck {
                        image,
                        outcome: LinkOutcome::Verified(target),
                        ..
                    },
                ],
            ) if *image == link.image
                && target.project == new.checks.from.project
                && !target.path.is_empty()
                && !target.revision.is_empty() =>
            {
                Some("target_verified")
            }
            _ => None,
        }
    }
}

fn comparable_links<'a>(
    old: &[&'a Artifact],
    new: &[&'a Artifact],
    rule: &str,
    reasons: &mut BTreeSet<&'static str>,
) -> Option<(LinkIndex<'a>, LinkIndex<'a>)> {
    if rule != REFERENCES || !reasons.is_empty() {
        return None;
    }
    let ([left], [right]) = (old, new) else {
        reasons.insert("multiple source routes");
        return None;
    };
    let Some((a, b)) = link_checks(left).zip(link_checks(right)) else {
        reasons.insert(LINK_GAP);
        return None;
    };
    Some((LinkIndex::new(a), LinkIndex::new(b)))
}

fn declaration_gap(declaration: &Value, missing: &'static str) -> Option<&'static str> {
    let Some(values) = declaration["values"].as_object() else {
        return Some(missing);
    };
    values
        .iter()
        .any(|(name, value)| name.is_empty() || !value.is_string())
        .then_some("unknown worker dependency value")
}

fn document_evidence<'a>(
    artifact: &'a Artifact,
    inputs: Option<&'a BTreeMap<String, Value>>,
    gaps: &mut Vec<&'static str>,
) -> Option<&'a Value> {
    let inputs = inputs?;
    let primary = inputs.get("primary")?;
    let evidence = &primary["evaluation"];
    let declaration = evidence.get("document_rule")?;
    if inputs.len() != 1
        || primary["source"] != "primary"
        || primary["path"] != artifact.path
        || !primary["error"].is_null()
        || primary["snapshot"] != artifact.snapshot
        || artifact.snapshot["digest"]
            .as_str()
            .is_none_or(str::is_empty)
        || !artifact.snapshot["byte_length"].is_u64()
    {
        gaps.push("invalid worker primary input");
    }
    gaps.extend(declaration_gap(
        declaration,
        "missing worker dependency declaration",
    ));
    let producer = &evidence["producer"];
    if producer != "host" {
        if producer["id"].as_str().is_none_or(str::is_empty) {
            gaps.push("missing worker adapter identity");
        }
        gaps.extend(declaration_gap(
            &producer["dependencies"],
            "missing adapter dependency declaration",
        ));
    }
    Some(evidence)
}

fn missing_input(input: &Value) -> bool {
    !input["error"].is_null() || input["snapshot"].is_null()
}

fn scopes<'a>(run: &'a Run, artifacts: &[&'a Artifact], rule: &str) -> Vec<Scope<'a>> {
    artifacts
        .iter()
        .filter(|a| a.selected.iter().any(|r| r == rule))
        .map(|a| {
            let mut gaps = Vec::new();
            let project = if rule == REFERENCES {
                link_checks(a).map(|links| (links.configuration.as_str(), &links.from))
            } else {
                None
            };
            let mut inputs = a.inputs.get(rule);
            let worker = document_evidence(a, inputs, &mut gaps);
            if worker.is_some() {
                // Each primary snapshot matches its own run. Only external inputs must stay fixed.
                inputs = None;
            }
            if rule == REFERENCES {
                if project.is_none() {
                    gaps.push(LINK_GAP);
                }
            } else if worker.is_none() && !a.local_rules.iter().any(|id| id == rule) {
                gaps.push(UNSUPPORTED);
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
            if inputs.is_some_and(|map| map.values().any(missing_input)) {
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
                worker,
                file_set,
                format_override: &run.format_override,
                extraction,
                project,
                gaps,
            }
        })
        .collect()
}

fn scope_changes(old: &[Scope<'_>], new: &[Scope<'_>]) -> (BTreeSet<&'static str>, bool) {
    let mut changed = false;
    let mut reasons = BTreeSet::new();
    if let ([a], [b]) = (old, new) {
        if a.format_override != b.format_override {
            reasons.insert("input format override changed");
        }
        if a.identity != b.identity {
            reasons.insert("evaluation identity changed");
        }
        if a.project != b.project {
            reasons.insert("project or source identity changed");
        }
        if a.worker != b.worker {
            reasons.insert("worker dependency declaration or value changed");
        }
        if a.inputs != b.inputs {
            reasons.insert("dependencies changed");
        }
        if a.extraction != b.extraction {
            reasons.insert("extraction changed");
        }
        changed = !reasons.is_empty();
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
    (reasons, changed)
}

fn selection_gaps(
    prev: &[Scope<'_>],
    next: &[Scope<'_>],
    b: &[&Artifact],
    rule: &str,
    reasons: &mut BTreeSet<&'static str>,
) {
    for (selection, missing) in [
        (prev, "old rule selection missing"),
        (next, "new rule selection missing"),
    ] {
        if selection.is_empty() {
            reasons.insert(missing);
        }
        if selection
            .iter()
            .any(|s| s.identity.is_some_and(String::is_empty))
        {
            reasons.insert("empty evaluation identity");
        }
    }
    if next.is_empty()
        && b.iter()
            .any(|artifact| artifact.skipped.iter().any(|skip| skip["rule"] == rule))
    {
        reasons.insert("skipped");
    }
}

struct Comparison<'a> {
    rule: &'a str,
    reasons: &'a BTreeSet<&'static str>,
    old: &'a [Scope<'a>],
    new: &'a [Scope<'a>],
    changed: bool,
    artifacts: &'a [&'a Artifact],
    clean: bool,
}

impl Comparison<'_> {
    fn absence_reason(&self, path: &str) -> String {
        let reasons = self.reasons;
        let mut reason = format!(
            "cannot confirm absence ({})",
            reasons.iter().copied().collect::<Vec<_>>().join(", ")
        );
        if reasons.contains("missing dependency") {
            for (side, scopes) in [("old", self.old), ("new", self.new)] {
                for (name, input) in scopes.iter().filter_map(|s| s.inputs).flatten() {
                    if missing_input(input) {
                        let _ = write!(reason, ". Missing {side} input {}", json!(name));
                        if let Some(file) = input["path"].as_str().filter(|p| !p.is_empty()) {
                            let _ = write!(reason, " at {}", json!(file));
                        }
                    }
                }
            }
        }
        if reasons.contains(UNSUPPORTED) {
            if self.rule == "omnicaliber/link-text-matches-destination" {
                reason.push_str(
                    ". Saved lookups verify only the target. Adding files cannot verify a label repair.",
                );
            } else {
                reason
                    .push_str(". Adding files alone cannot establish which inputs this rule used.");
            }
        } else if reasons.contains(LINK_GAP) {
            reason.push_str(". Save both checks again with --save-run and complete project link lookups for this source.");
        } else if reasons.contains("missing dependency") {
            reason.push_str(
                ". Restore the missing input and repeat the affected check with --save-run.",
            );
        } else if reasons.contains("new rule selection missing") {
            if self
                .artifacts
                .iter()
                .any(|a| !a.failures.is_empty() || !a.execution_errors.is_empty())
            {
                reason.push_str(". Address the reported failures and repeat the new check with --save-run for this path and rule.");
            } else {
                let action = if self.artifacts.is_empty() {
                    "include"
                } else {
                    "ensure this rule runs on"
                };
                let _ = write!(
                    reason,
                    ". If the path still exists, {action} {} in the new check and save it with --save-run under the original policy.",
                    json!(path)
                );
            }
        } else if reasons.contains("missing worker dependency declaration")
            || reasons.contains("missing adapter dependency declaration")
            || reasons.contains("unknown worker dependency value")
        {
            reason.push_str(". The worker and any adapter must declare all dependency values before a recheck can verify a repair.");
        } else if reasons.contains("old incomplete") || reasons.contains("new incomplete") {
            reason.push_str(". Inspect the reported coverage gaps and repeat the incomplete check with --save-run for this path and rule.");
        }
        if self.changed && !reasons.contains(UNSUPPORTED) {
            if !reason.ends_with('.') {
                reason.push('.');
            }
            reason.push_str(" Save both revisions with --save-run using the same tool, format, policy and external inputs.");
        }
        reason
    }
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
    findings: Vec<FindingGroup>,
}

#[derive(Serialize)]
struct FindingGroup {
    #[serde(flatten)]
    evidence: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
}

type Groups<'a> = BTreeMap<String, Vec<&'a Finding>>;

fn unique_context(findings: &[&Finding]) -> bool {
    matches!(findings, [f] if f.fragments.iter().all(|frag| frag.context_occurrences == 1))
}

fn excerpt_key(f: &Finding, links: Option<&LinkIndex<'_>>) -> Option<String> {
    if f.fragments.iter().any(|frag| frag.excerpt.is_empty()) {
        return None;
    }
    let destination = if f.rule_id == REFERENCES {
        Some(&links?.occurrence(f)?.destination)
    } else {
        None
    };
    let fragments: Vec<_> = f
        .fragments
        .iter()
        .map(|frag| {
            (
                &frag.path,
                &frag.source,
                &frag.structured,
                &frag.evidence["representation"]["kind"],
                &frag.excerpt,
            )
        })
        .collect();
    let targets: Vec<_> = f
        .related
        .iter()
        .filter_map(|location| location.get("CrossArtifact"))
        .collect();
    Some(
        json!([
            f.subject,
            f.code,
            f.reference_type,
            f.derivations,
            fragments,
            targets,
            destination
        ])
        .to_string(),
    )
}

fn regroup<'a>(
    groups: Groups<'a>,
    exact: &BTreeSet<String>,
    links: Option<&LinkIndex<'_>>,
    use_excerpt: impl Fn(&str) -> bool,
) -> Groups<'a> {
    let mut result = Groups::new();
    for (key, findings) in groups {
        if exact.contains(&key) {
            result.insert(key, findings);
            continue;
        }
        for finding in findings {
            let candidate = excerpt_key(finding, links)
                .filter(|candidate| use_excerpt(candidate))
                .unwrap_or_else(|| key.clone());
            result.entry(candidate).or_default().push(finding);
        }
    }
    result
}

fn groups<'a>(artifacts: &[&'a Artifact], rule: &str, links: Option<&LinkIndex<'_>>) -> Groups<'a> {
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
        // A reference definition can change outside the usage line's fingerprint.
        let destination = links
            .and_then(|index| index.occurrence(f))
            .map(|link| &link.destination);
        let key = json!([f.subject, f.fingerprint, f.derivations, roles, destination]).to_string();
        groups.entry(key).or_default().push(f);
    }
    groups
}

fn declaration(value: &Value, stage: &str) -> Result<(), String> {
    let values = value["values"]
        .as_object()
        .ok_or_else(|| format!("{stage} dependency declaration missing"))?;
    for (key, revision) in values {
        if key.trim().is_empty() || revision.as_str().is_none_or(str::is_empty) {
            return Err(format!("{stage} dependency unknown: {key}"));
        }
    }
    Ok(())
}

type Paths<'a> = BTreeMap<&'a str, Vec<&'a Artifact>>;

struct SetScope<'a> {
    snapshots: BTreeMap<&'a str, &'a Value>,
    record: &'a Value,
    members: BTreeMap<(&'a str, &'a str), &'a Value>,
    subjects: Option<BTreeSet<&'a str>>,
}

fn member_evidence<'a>(
    paths: &Paths<'_>,
    rule: &str,
    identity: &str,
    member: &'a Value,
) -> Result<&'a Value, String> {
    let path = member["path"].as_str().ok_or("missing member path")?;
    let artifacts = paths.get(path).map_or(&[][..], Vec::as_slice);
    let mut routes = artifacts
        .iter()
        .filter(|a| a.selected.iter().any(|r| r == rule));
    // Clean members with no document rules have only their collection record.
    if let Some(artifact) = routes.next()
        && (routes.next().is_some()
            || !artifact.completed.iter().any(|r| r == rule)
            || artifact.skipped.iter().any(|skip| skip["rule"] == rule)
            || artifact.evaluation_identities.get(rule).map(String::as_str) != Some(identity))
    {
        return Err(format!("conflicting or incomplete selection: {path}"));
    }
    let snapshot = &member["snapshot"];
    if !member["error"].is_null()
        || snapshot["digest"]
            .as_str()
            .is_none_or(|d| d.len() != 64 || !d.bytes().all(|b| b.is_ascii_hexdigit()))
        || !snapshot["byte_length"].is_u64()
        || artifacts
            .iter()
            .any(|a| a.snapshot != *snapshot || a.skipped.iter().any(|s| s["rule"] == rule))
    {
        return Err(format!("missing or conflicting snapshot: {path}"));
    }
    let evidence = &member["collection"];
    if evidence["directives"] != false
        || evidence["policy"]["enabled"] != true
        || !evidence["views"].is_object()
        || !evidence["adapter"].is_boolean()
    {
        return Err(format!("missing coverage or suppression: {path}"));
    }
    if evidence["views"]["references"] == true && !evidence["references"].is_string() {
        return Err(format!("missing reference evidence: {path}"));
    }
    declaration(&evidence["dependencies"], "collect")?;
    if evidence["adapter"] == true {
        declaration(&evidence["adapter_dependencies"], "adapter")?;
    }
    Ok(evidence)
}

fn set_scope<'a>(run: &'a Run, paths: &Paths<'_>, rule: &str) -> Result<SetScope<'a>, String> {
    let mut records = run.file_sets.iter().filter(|s| s["rule"] == rule);
    let record = records.next().ok_or("file-set evaluation missing")?;
    if records.next().is_some() {
        return Err("multiple file-set evaluations".into());
    }
    let identity = record["identity"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or("missing evaluation identity")?;
    if !record["failures"].as_array().is_some_and(Vec::is_empty)
        || record["suppressed"] != 0
        || record["withheld"] != 0
    {
        return Err("incomplete, suppressed or withheld comparison".into());
    }
    declaration(&record["comparison"]["dependencies"], "compare")?;
    if record["comparison"].get("subject_dependencies").is_none() {
        return Err("missing subject dependency scope".into());
    }
    let subjects = match record["comparison"]
        .get("subjects")
        .ok_or("missing comparison scope")?
    {
        Value::Null => None,
        Value::Array(keys) => {
            let mut checked = BTreeSet::new();
            for key in keys {
                let name = key
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .ok_or("empty subject")?;
                if !checked.insert(name) {
                    return Err(format!("ambiguous subject: {name}"));
                }
            }
            Some(checked)
        }
        _ => return Err("invalid subject coverage".into()),
    };
    for finding in run
        .artifacts
        .iter()
        .flat_map(|a| &a.findings)
        .filter(|f| f.rule_id == rule)
    {
        match (&subjects, finding.subject.as_deref()) {
            (None, None) => {}
            (Some(keys), Some(key)) if keys.contains(key) => {}
            _ => return Err("finding conflicts with subject coverage".into()),
        }
    }
    if let Some(count) = record.get("worker_targets") {
        let count = count.as_u64().ok_or("invalid worker target count")?;
        if count == 0 {
            return Err("worker examined zero targets".into());
        }
        if subjects
            .as_ref()
            .is_some_and(|keys| keys.len() as u64 != count)
        {
            return Err("worker count conflicts with subject coverage".into());
        }
    }
    let mut members = BTreeMap::new();
    let mut snapshots = BTreeMap::new();
    for (name, set) in record["sets"].as_object().ok_or("missing sets")? {
        if set["complete"] != true || !set["files"].is_array() || !set["unlisted"].is_null() {
            return Err(format!("incomplete set: {name}"));
        }
        for member in set["members"].as_array().ok_or("missing membership")? {
            let path = member["path"].as_str().ok_or("missing member path")?;
            let evidence = member_evidence(paths, rule, identity, member)?;
            if snapshots
                .insert(path, &member["snapshot"])
                .is_some_and(|other| other != &member["snapshot"])
            {
                return Err(format!("conflicting snapshot: {path}"));
            }
            if members.insert((name.as_str(), path), evidence).is_some() {
                return Err(format!("duplicate member: {path}"));
            }
        }
    }
    if members.is_empty() {
        return Err("no members examined".into());
    }
    Ok(SetScope {
        snapshots,
        record,
        members,
        subjects,
    })
}

// A repair can move the evidence. Running fewer rules can change who collected it.
fn collection_inputs(evidence: &Value) -> Value {
    let mut inputs = evidence.clone();
    if let Some(view) = inputs
        .get_mut("semantic_view")
        .and_then(Value::as_object_mut)
    {
        view.remove("spans");
        view.remove("reused");
    }
    inputs
}

type VerifiedSets<'a> = Result<(SetScope<'a>, SetScope<'a>), String>;

fn verify_sets<'a>(
    old: &'a Run,
    new: &'a Run,
    left: &Paths<'_>,
    right: &Paths<'_>,
    rule: &str,
) -> VerifiedSets<'a> {
    if old.tool_version != new.tool_version {
        return Err("tool version changed".into());
    }
    if old.format_override != new.format_override {
        return Err("input format override changed".into());
    }
    let a = set_scope(old, left, rule)?;
    let b = set_scope(new, right, rule)?;
    for (key, before) in &a.members {
        let after = b
            .members
            .get(key)
            .ok_or_else(|| format!("member removed: {}", key.1))?;
        if before != after && collection_inputs(before) != collection_inputs(after) {
            return Err(format!(
                "collection inputs, policy or dependencies changed: {}",
                key.1
            ));
        }
    }
    if b.members.len() != a.members.len() {
        return Err("member added".into());
    }
    if a.record["identity"] != b.record["identity"] {
        return Err("evaluation identity changed".into());
    }
    if a.record["sets"].as_object().map(serde_json::Map::len)
        != b.record["sets"].as_object().map(serde_json::Map::len)
    {
        return Err("set definition changed".into());
    }
    for (name, set) in a.record["sets"].as_object().ok_or("missing sets")? {
        let other = &b.record["sets"][name];
        if set["files"] != other["files"] || set["exclude"] != other["exclude"] {
            return Err(format!("set definition changed: {name}"));
        }
    }
    if a.record["comparison"]["dependencies"] != b.record["comparison"]["dependencies"] {
        return Err("compare dependency changed".into());
    }
    Ok((a, b))
}

fn verify_subject(a: &SetScope<'_>, b: &SetScope<'_>, subject: Option<&str>) -> Result<(), String> {
    let left = &a.record["comparison"]["subject_dependencies"];
    let right = &b.record["comparison"]["subject_dependencies"];
    let key = match (&a.subjects, &b.subjects, subject) {
        (None, None, None) if left.is_null() && right.is_null() => return Ok(()),
        (Some(old), Some(new), Some(key)) if old.contains(key) && new.contains(key) => key,
        _ => return Err("subject coverage missing or changed".into()),
    };
    if left.is_null() && right.is_null() {
        return Ok(());
    }
    let before = &left[key];
    let after = &right[key];
    let stage = format!("subject {key}");
    declaration(before, &stage)?;
    declaration(after, &stage)?;
    if before != after {
        return Err(format!("{stage} dependencies changed"));
    }
    Ok(())
}

fn verify_finding(sets: &VerifiedSets<'_>, path: &str, finding: &Finding) -> Result<(), String> {
    let (a, b) = sets.as_ref().map_err(Clone::clone)?;
    for fragment in &finding.fragments {
        let source = fragment.path.as_deref().unwrap_or(path);
        let snapshot = &fragment.evidence["representation"]["original"];
        if a.snapshots.get(source).copied() != Some(snapshot) {
            return Err(format!("finding snapshot conflicts with member: {source}"));
        }
    }
    verify_subject(a, b, finding.subject.as_deref())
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
        let verified: BTreeMap<_, _> = old
            .file_sets
            .iter()
            .filter_map(|record| record["rule"].as_str())
            .map(|rule| (rule, verify_sets(old, new, &left, &right, rule)))
            .collect();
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
                let (mut reasons, changed) = scope_changes(&prev, &next);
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
                    diff.coverage.push(json!({"kind":kind,"path":path,"rule":rule,"old":prev,"new":next,"reasons":reasons}));
                }
                if old.tool_version != new.tool_version {
                    reasons.insert("tool version changed");
                }
                selection_gaps(&prev, &next, b, rule, &mut reasons);
                let links = comparable_links(a, b, rule, &mut reasons);
                diff.match_rule(
                    path,
                    groups(a, rule, links.as_ref().map(|(old, _)| old)),
                    groups(b, rule, links.as_ref().map(|(_, new)| new)),
                    &Comparison {
                        rule,
                        reasons: &reasons,
                        old: &prev,
                        new: &next,
                        changed: changed || old.tool_version != new.tool_version,
                        artifacts: b,
                        clean: new.gate == "clean",
                    },
                    links.as_ref(),
                    verified.get(rule.as_str()),
                );
            }
        }
        diff
    }

    fn match_rule(
        &mut self,
        path: &str,
        old: Groups<'_>,
        new: Groups<'_>,
        comparison: &Comparison<'_>,
        links: Option<&(LinkIndex<'_>, LinkIndex<'_>)>,
        sets: Option<&VerifiedSets<'_>>,
    ) {
        let local = comparison.reasons.is_empty() && links.is_none();
        // Reserve unique contexts before considering excerpts shared by several findings.
        let exact = old
            .iter()
            .filter(|(key, prior)| {
                unique_context(prior)
                    && new.get(*key).is_some_and(|current| unique_context(current))
            })
            .map(|(key, _)| key.clone())
            .collect();
        let mut new = regroup(new, &exact, links.map(|(_, b)| b), |_| true);
        let old = regroup(old, &exact, links.map(|(a, _)| a), |candidate| {
            new.contains_key(candidate)
        });
        for (key, prior) in old {
            let current = new.remove(&key).unwrap_or_default();
            let resolution = match (links, prior.as_slice(), current.is_empty()) {
                (Some((a, b)), [finding], true) => a.resolution(b, finding),
                _ => None,
            };
            let verified = match (sets, prior.as_slice(), current.is_empty()) {
                (Some(scope), [finding], true) => Some(verify_finding(scope, path, finding)),
                _ => None,
            };
            let comparable = local || resolution.is_some() || matches!(verified, Some(Ok(())));
            let (state, reason) = match (prior.as_slice(), current.as_slice()) {
                (_, [])
                    if comparable
                        && prior.iter().flat_map(|f| &f.fragments).all(|frag| {
                            frag.evidence["representation"]["kind"] == "Source"
                                || frag.context_occurrences == 1
                        }) =>
                {
                    self.counts.resolved += prior.len();
                    ("resolved", None)
                }
                ([a], [b])
                    if unique_context(&prior)
                        && unique_context(&current)
                        && (exact.contains(&key)
                            || a.fragments
                                .iter()
                                .zip(&b.fragments)
                                .all(|(x, y)| x.line == y.line)) =>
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
                    ("changed", None)
                }
                _ => {
                    self.counts.uncertain += prior.len();
                    let mut reason = if !current.is_empty() {
                        format!(
                            "ambiguous match ({} old, {} new, no unique correspondence)",
                            prior.len(),
                            current.len()
                        )
                    } else if let Some(Err(reason)) = verified {
                        format!("cannot confirm absence ({reason})")
                    } else if links.is_some() {
                        "cannot confirm removal or repair of a unique link".to_owned()
                    } else if comparable {
                        "derived fragment lacks unique context".to_owned()
                    } else {
                        comparison.absence_reason(path)
                    };
                    if current.is_empty() && comparison.clean {
                        reason.push_str(
                            " The new gate found no blocking findings in the checks it ran.",
                        );
                    }
                    ("uncertain", Some(reason))
                }
            };
            let mut group = json!({"path":path,"state":state,"old":prior,"new":current,"comparable":comparable});
            if let Some(reason) = resolution {
                group["resolution"] = json!(reason);
            }
            self.findings.push(FindingGroup {
                evidence: group,
                reason,
            });
        }
        for current in new.into_values() {
            self.counts.new += current.len();
            self.findings.push(FindingGroup {
                reason: None,
                evidence: json!({"path":path,"state":"new","old":[],"new":current,"comparable":local}),
            });
        }
    }
}

fn changed_rows<'a>(
    old: &'a Value,
    new: &'a Value,
    key: &str,
) -> BTreeMap<&'a str, [&'a Value; 2]> {
    let mut rows = BTreeMap::new();
    for (side, list) in [old, new].into_iter().enumerate() {
        for row in list.as_array().into_iter().flatten() {
            if let Some(name) = row[key].as_str() {
                rows.entry(name).or_insert([&Value::Null; 2])[side] = row;
            }
        }
    }
    rows.retain(|_, [a, b]| a != b);
    rows
}

fn render_file_sets(text: &mut String, entry: &Value) {
    for (rule, [a, b]) in changed_rows(&entry["old"], &entry["new"], "rule") {
        if a.is_null() || b.is_null() {
            let action = if a.is_null() { "added" } else { "removed" };
            let _ = writeln!(text, "file set rule {} {action}", json!(rule));
        }
        if a["failures"] != b["failures"] {
            let _ = writeln!(
                text,
                "file set rule {} failures: {} -> {}",
                json!(rule),
                a["failures"],
                b["failures"]
            );
        }
        let names = [a, b]
            .into_iter()
            .filter_map(|v| v["sets"].as_object())
            .flat_map(|sets| sets.keys())
            .collect::<BTreeSet<_>>();
        for name in names {
            let left = &a["sets"][name];
            let right = &b["sets"][name];
            if left == right {
                continue;
            }
            let _ = writeln!(text, "file set {} {}", json!(rule), json!(name));
            for key in ["complete", "files", "exclude", "unlisted"] {
                if left[key] != right[key] {
                    let _ = writeln!(text, "  {key}: {} -> {}", left[key], right[key]);
                }
            }
            render_members(text, &left["members"], &right["members"]);
        }
    }
}

fn render_members(text: &mut String, before: &Value, after: &Value) {
    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut changed = Vec::new();
    for (path, [old, new]) in changed_rows(before, after, "path") {
        if old.is_null() {
            added.push(path);
        } else if new.is_null() {
            removed.push(path);
        } else {
            changed.push(path);
        }
        if old["error"] != new["error"] {
            let _ = writeln!(
                text,
                "  {} error: {} -> {}",
                json!(path),
                old["error"],
                new["error"]
            );
        }
    }
    for (action, paths) in [("added", added), ("removed", removed), ("changed", changed)] {
        const LIMIT: usize = 5;
        if paths.is_empty() {
            continue;
        }
        let _ = write!(text, "  {} {action}:", paths.len());
        for path in paths.iter().take(LIMIT) {
            let _ = write!(text, " {}", json!(path));
        }
        if paths.len() > LIMIT {
            let _ = write!(text, " ({} omitted)", paths.len() - LIMIT);
        }
        text.push('\n');
    }
}

fn render(diff: &Diff) -> String {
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
    for finding in &diff.findings {
        let group = &finding.evidence;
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
                if let Some(explanation) = f.get("model_explanation") {
                    let _ = writeln!(text, "  model output: {explanation}");
                }
                if let Some(resolution) = group["resolution"].as_str() {
                    let _ = writeln!(text, "  link resolution: {resolution}");
                }
                if let Some(reason) = &finding.reason {
                    let _ = writeln!(text, "  {reason}");
                }
            }
        }
    }
    render_coverage(&mut text, &diff.coverage);
    text
}

fn render_coverage(text: &mut String, coverage: &[Value]) {
    for entry in coverage {
        if entry["kind"] == "file_sets" {
            render_file_sets(text, entry);
            continue;
        }
        if let Some(routes) = entry.get("routes")
            && routes[0] != routes[1]
        {
            let _ = writeln!(
                text,
                "{} {} routes: {} -> {}",
                entry["kind"].as_str().unwrap_or_default(),
                entry["path"],
                routes[0],
                routes[1]
            );
        }
        if entry["old"] == entry["new"] {
            continue;
        }
        if let Some(reasons) = entry.get("reasons") {
            let _ = writeln!(
                text,
                "{} {} {} {}",
                entry["kind"].as_str().unwrap_or_default(),
                entry["path"],
                entry["rule"],
                reasons
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            continue;
        }
        for side in ["old", "new"] {
            for gap in entry[side].as_array().into_iter().flatten() {
                for (kind, detail) in gap.as_object().into_iter().flatten() {
                    let _ = write!(text, "{side} {} {kind}", entry["path"]);
                    if let Some(rule) = detail.get("rule").or_else(|| detail.get("extension")) {
                        let _ = write!(text, " {rule}");
                    }
                    for field in ["input", "target", "status"] {
                        if let Some(value) = detail.get(field) {
                            let _ = write!(text, " {field}={value}");
                        }
                    }
                    let message = detail
                        .get("reason")
                        .or_else(|| detail.get("message"))
                        .unwrap_or(detail);
                    let _ = writeln!(text, " {message}");
                }
            }
        }
    }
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
