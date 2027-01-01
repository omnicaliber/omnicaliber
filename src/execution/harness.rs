//! Author-facing rule-testing harness (ADR 0012). Drives a worker's `check`
//! through the real adapter and compares findings to a sidecar case table.
//! Language-agnostic by construction: it drives the process `check` seam, so one
//! harness tests a rule written in any worker language.
use crate::execution::fix;
use crate::execution::run::{
    self, FixHost, FixedFile, Network, PlanRequest, Reject, Run, RunPlan, RunServices, RunSettings,
    read_log::ReadLog, reference_inputs::ReferenceInputs,
};
use crate::execution::run_input::RunInput;
use crate::execution::run_results::{
    ArtifactReport, Completion, Diagnostic, FileSetMember, FileSetRecord, OutcomeStatus, RunReport,
};
use crate::plugins::{Cancellation, Host};
use crate::rule_services::{RuleService, RuleServices};
use crate::texts::Texts;
use serde::Deserialize;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A single expected interruption. The suite still checks all surviving findings.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExpectedStop {
    /// Rule whose evaluation must stop.
    pub rule: String,
    status: StopStatus,
    reason_contains: String,
    set: Option<String>,
    member: Option<PathBuf>,
    input: Option<String>,
    target: Option<String>,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum StopStatus {
    Incomplete,
    Failed,
    Inconclusive,
}

fn member_errors(record: &FileSetRecord) -> impl Iterator<Item = (&str, &FileSetMember, &str)> {
    record.sets.iter().flat_map(|(name, set)| {
        set.members
            .iter()
            .chain(&set.unlisted)
            .filter_map(move |member| {
                member
                    .error
                    .as_deref()
                    .map(|reason| (name.as_str(), member, reason))
            })
    })
}

/// Stop assertions and the rules whose surviving findings can be assessed.
#[derive(Default)]
pub struct StopComparison {
    /// Differences between expected and observed stops.
    pub errors: Vec<String>,
    /// Rules with a complete pairing, even if another rule failed.
    pub matched_rules: BTreeSet<String>,
}

impl ExpectedStop {
    /// Check the scope before starting any workers.
    ///
    /// # Errors
    /// Rejects empty causes and incompatible scopes.
    pub fn validate(&self) -> Result<(), String> {
        if self.rule.trim().is_empty() || self.reason_contains.trim().is_empty() {
            return Err("stop requires a rule and nonblank reason_contains".into());
        }
        if self.status == StopStatus::Incomplete {
            if self.set.is_some() != self.member.is_some()
                || self.set.as_ref().is_some_and(|s| s.trim().is_empty())
                || self.member.as_deref().is_some_and(|p| !is_below(p))
                || self.input.is_some()
                || self.target.is_some()
            {
                return Err(
                    "incomplete takes both set and relative member for collection or neither for comparison, without input or target".into(),
                );
            }
        } else if self.set.is_some()
            || self.member.is_some()
            || self.input.is_some() != self.target.is_some()
            || self
                .input
                .iter()
                .chain(&self.target)
                .any(|s| s.trim().is_empty())
        {
            return Err("failed and inconclusive use the fixture, optionally with both input and target, without set or member".into());
        }
        Ok(())
    }

    fn description(&self) -> String {
        let scope = match (&self.set, &self.member, &self.input, &self.target) {
            (Some(set), Some(path), _, _) => format!(" set {set} member {}", path.display()),
            (_, _, Some(input), Some(target)) => format!(" input {input} target {target}"),
            _ if self.status == StopStatus::Incomplete => " comparison".into(),
            _ => String::new(),
        };
        format!(
            "expected {} {:?}{scope} with reason containing {:?}",
            self.rule, self.status, self.reason_contains
        )
    }

    fn accepts(&self, actual: &Interruption<'_>) -> bool {
        self.rule == actual.rule
            && self.status == actual.status
            && self
                .set
                .as_deref()
                .zip(self.member.as_deref().map(member_path))
                == actual.member
            && self.input.as_deref().zip(self.target.as_deref()) == actual.target
            && actual.reason.contains(&self.reason_contains)
    }

    /// Report unmatched expectations and interruptions, including errors outside the fixture.
    #[must_use]
    pub fn compare(
        expected: &[Self],
        report: &RunReport,
        fixture: Option<&Path>,
    ) -> StopComparison {
        if expected.is_empty() {
            return StopComparison::default();
        }
        let mut errors = Vec::new();
        let mut actual = Vec::new();
        let mut matched_rules: BTreeSet<_> =
            expected.iter().map(|stop| stop.rule.clone()).collect();
        collect_sets(report, &mut actual, &mut errors, &mut matched_rules);
        for file in report.artifacts().iter().filter(|f| !f.is_complete()) {
            let start = actual.len();
            if fixture == Some(Path::new(file.path())) {
                collect_file(file, &mut actual, &mut errors, &mut matched_rules);
            } else if !file.failures().is_empty() || !file.outcomes().is_empty() {
                errors.push(format!(
                    "unexpected failure outside fixture: {}",
                    file.path()
                ));
            }
            for (rule, inputs) in file.inputs() {
                for reason in inputs.values().filter_map(|input| input.error.as_ref()) {
                    matched_rules.remove(rule);
                    errors.push(format!("unexpected input error: {reason}"));
                }
            }
            for id in file
                .selected()
                .iter()
                .filter(|id| !file.completed().contains(id))
            {
                if !actual[start..].iter().any(|a| a.rule == id.as_str())
                    && !report
                        .file_sets()
                        .iter()
                        .any(|r| &r.rule == id && !r.failures.is_empty())
                {
                    matched_rules.remove(id.as_str());
                    errors.push(format!("unexpected unfinished {id} on {}", file.path()));
                }
            }
        }
        let mut owners = vec![None; actual.len()];
        for (index, stop) in expected.iter().enumerate() {
            if !assign(index, &mut owners, |i, j| expected[i].accepts(&actual[j])) {
                matched_rules.remove(&stop.rule);
                errors.push(stop.description());
            }
        }
        if !errors.is_empty() || owners.contains(&None) {
            for (stop, owner) in actual.iter().zip(owners) {
                if owner.is_none() {
                    matched_rules.remove(stop.rule);
                    errors.push(format!("unexpected stop: {stop}"));
                } else {
                    errors.push(format!("matched stop: {stop}"));
                }
            }
            errors.push(format!("run completion: {:?}", report.completion()));
        }
        StopComparison {
            errors,
            matched_rules,
        }
    }
}

struct Interruption<'a> {
    rule: &'a str,
    status: StopStatus,
    reason: &'a str,
    member: Option<(&'a str, &'a Path)>,
    target: Option<(&'a str, &'a str)>,
}

impl std::fmt::Display for Interruption<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "actual {} {:?}", self.rule, self.status)?;
        if let Some((set, path)) = self.member {
            write!(f, " set {set} member {}", path.display())?;
        } else if let Some((input, target)) = self.target {
            write!(f, " input {input} target {target}")?;
        } else if self.status == StopStatus::Incomplete {
            write!(f, " comparison")?;
        }
        write!(f, " with reason {:?}", self.reason)
    }
}

fn collect_sets<'a>(
    report: &'a RunReport,
    actual: &mut Vec<Interruption<'a>>,
    errors: &mut Vec<String>,
    matched_rules: &mut BTreeSet<String>,
) {
    for record in report.file_sets().iter().filter(|r| !r.failures.is_empty()) {
        let rule = record.rule.as_str();
        let mut collection = false;
        for (name, member, reason) in member_errors(record) {
            collection = true;
            if member.collection_errors.is_empty() {
                matched_rules.remove(rule);
                errors.push(format!(
                    "unexpected {rule} set {name} member {}: {reason}",
                    member.path
                ));
            }
            for reason in &member.collection_errors {
                actual.push(Interruption {
                    rule,
                    status: StopStatus::Incomplete,
                    reason,
                    member: Some((name, member_path(Path::new(&member.path)))),
                    target: None,
                });
            }
        }
        // The report summarizes all collection gaps in one failure.
        if record.failures.len() != usize::from(collection) + record.comparison_errors.len()
            || (!collection && record.sets.values().any(|set| !set.complete))
        {
            matched_rules.remove(rule);
            errors.push(format!(
                "unexpected {rule} failures: {}",
                record.failures.join("; ")
            ));
        }
        for reason in &record.comparison_errors {
            actual.push(Interruption {
                rule,
                status: StopStatus::Incomplete,
                reason,
                member: None,
                target: None,
            });
        }
    }
}

fn collect_file<'a>(
    file: &'a ArtifactReport,
    actual: &mut Vec<Interruption<'a>>,
    errors: &mut Vec<String>,
    matched_rules: &mut BTreeSet<String>,
) {
    let status = |value| match value {
        OutcomeStatus::Failed => StopStatus::Failed,
        OutcomeStatus::Inconclusive => StopStatus::Inconclusive,
    };
    let mut failures: Vec<_> = file.failures().iter().collect();
    for outcome in file.outcomes() {
        // A fact worker repeats each target outcome as a rule failure.
        let message = format!("{}: {}: {}", outcome.target, outcome.status, outcome.reason);
        if let Some(index) = failures.iter().position(|f| {
            !f.returned
                && f.rule_id() == Some(&outcome.rule)
                && f.status == outcome.status
                && f.message == message
        }) {
            failures.remove(index);
        }
        actual.push(Interruption {
            rule: outcome.rule.as_str(),
            status: status(outcome.status),
            reason: &outcome.reason,
            member: None,
            target: Some((&outcome.input, &outcome.target)),
        });
    }
    for failure in failures {
        if let Some(rule) = failure.rule_id()
            && (failure.returned || rule.as_str().starts_with("omnicaliber/"))
        {
            actual.push(Interruption {
                rule: rule.as_str(),
                status: status(failure.status),
                reason: &failure.message,
                member: None,
                target: None,
            });
        } else {
            if let Some(rule) = failure.rule_id() {
                matched_rules.remove(rule.as_str());
            }
            errors.push(format!(
                "unexpected {}: {}",
                failure.subject, failure.message
            ));
        }
    }
}

/// Effective policy for a fixture before format and target selection.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RuleScope {
    /// Neither defaults nor matching settings select this rule.
    OutOfScope,
    /// The effective settings turn the rule off.
    Disabled,
    /// The rule is enabled even if it cannot check the fixture.
    Enabled,
}

/// Resolve a project assertion against the same policy as the run.
///
/// # Errors
/// Rejects unknown rule identifiers and invalid paths.
pub fn rule_scope(host: &Host, path: &Path, rule: &str) -> Result<RuleScope, String> {
    if host.registry.get(rule).is_none() && host.configuration().plugins().rule(rule).is_err() {
        return Err(format!("unknown rule {rule}"));
    }
    Ok(match host.file_settings(Some(path))?.rules.get(rule) {
        None => RuleScope::OutOfScope,
        Some(setting) if setting.enabled => RuleScope::Enabled,
        Some(_) => RuleScope::Disabled,
    })
}

/// One expected finding, identified by rule and primary location.
#[derive(Debug, Deserialize)]
#[serde(try_from = "RawExpectation")]
pub struct Expectation {
    /// Qualified `plugin-id/rule-name` the finding must carry.
    pub finding: String,
    /// Exact effective level, when the case checks severity.
    pub severity: Option<crate::Severity>,
    /// Primary evidence required for this finding.
    pub location: ExpectedLocation,
    /// Exact rule-local diagnostic identifier.
    pub code: Option<String>,
    /// Exact wording for deterministic validators.
    pub message: Option<String>,
    /// Primary file for a finding in an inline file set.
    pub path: Option<PathBuf>,
}

/// How the rule located its finding.
#[derive(Debug)]
pub enum ExpectedLocation {
    /// A span whose source excerpts contain this text.
    Substring(String),
    /// The file itself, even when a span would cover all its text.
    WholeFile,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawExpectation {
    #[serde(default, deserialize_with = "present")]
    severity: Option<crate::Severity>,
    finding: String,
    path: Option<PathBuf>,
    #[serde(default, deserialize_with = "present")]
    substring: Option<String>,
    #[serde(default, deserialize_with = "present")]
    whole_file: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    code: Option<String>,
    #[serde(default, deserialize_with = "present")]
    message: Option<String>,
}

// Reject explicit nulls so they cannot hide a second assertion.
fn present<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

impl TryFrom<RawExpectation> for Expectation {
    type Error = String;

    fn try_from(raw: RawExpectation) -> Result<Self, Self::Error> {
        let location = match (raw.substring, raw.whole_file) {
            (Some(text), None) if !text.is_empty() => ExpectedLocation::Substring(text),
            (None, Some(true)) => ExpectedLocation::WholeFile,
            _ => {
                return Err(
                    "specify exactly one of a nonempty `substring` or `whole_file: true`".into(),
                );
            }
        };
        if let Some(code) = &raw.code {
            crate::plugins::validate_finding_code(code)?;
        }
        Ok(Self {
            finding: raw.finding,
            severity: raw.severity,
            code: raw.code,
            message: raw.message,
            path: raw.path,
            location,
        })
    }
}

/// Validate the logical path of a project fixture.
///
/// # Errors
/// Rejects directories, absolute paths and traversal.
pub fn validate_path(path: &Path) -> Result<(), String> {
    if path.file_name().is_none()
        || path.to_string_lossy().ends_with(std::path::is_separator)
        || !path
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    {
        return Err("expected a project-relative file path".into());
    }
    Ok(())
}

/// Check the source of a text fixture in either suite format.
///
/// # Errors
/// Requires inline text or one suite-relative file.
pub fn validate_fixture(text: Option<&str>, fixture: Option<&Path>) -> Result<(), String> {
    match (text, fixture) {
        (Some(_), None) => Ok(()),
        (None, Some(path)) => {
            validate_path(path).map_err(|_| "expected a suite-relative fixture path".into())
        }
        _ => Err("expected exactly one of text or fixture".into()),
    }
}

/// One member of an inline file set.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InlineFile {
    /// Name relative to the configuration directory.
    pub path: PathBuf,
    /// Complete source for this member.
    #[serde(default, deserialize_with = "present")]
    pub text: Option<String>,
    /// Suite-relative source file for this member.
    #[serde(default, deserialize_with = "present")]
    pub fixture: Option<PathBuf>,
}

/// One rule and the complete set of findings it must yield.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Case {
    /// Qualified rule to run in isolation.
    pub rule: String,
    /// Complete input for file-set discovery, excluding disk files.
    pub files: Option<Vec<InlineFile>>,
    /// Human-readable case name for diagnostics.
    pub name: String,
    /// Fixture artifact path relative to the suite file; excludes `text`.
    #[serde(default)]
    pub fixture: Option<PathBuf>,
    /// Inline fixture text; requires `path` or `format`, and excludes `fixture`.
    #[serde(default)]
    pub text: Option<String>,
    /// Check the content as if it were this file, relative to the configuration's
    /// directory. The file needn't exist, and is never read or written.
    #[serde(default)]
    pub path: Option<PathBuf>,
    /// Suffix (no dot) selecting the adapter for inline `text`, e.g. `md`. Beside
    /// `path`, it replaces the one that the path's extension selects.
    #[serde(default)]
    pub format: Option<String>,
    /// Complete expected findings. An empty list asserts silence.
    #[serde(default)]
    pub expect: Vec<Expectation>,
    /// The only interruption allowed in this case.
    #[serde(default, deserialize_with = "plugin_stop")]
    pub stop: Option<ExpectedStop>,
    /// Expected source after applying the rule's fixes to a fixed point (ADR 0012).
    /// When set, the harness applies fixes (safe and unsafe), asserts the result
    /// equals this text, that it converged, and that no finding survives on it.
    #[serde(default)]
    pub fixed: Option<String>,
}

fn plugin_stop<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<ExpectedStop>, D::Error> {
    use serde::de::{MapAccess, Visitor, value::MapAccessDeserializer};

    struct PluginStop;

    impl<'de> Visitor<'de> for PluginStop {
        type Value = ExpectedStop;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("one stop object for a plugin case. Only project tests accept a stop array")
        }

        fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<ExpectedStop, A::Error> {
            ExpectedStop::deserialize(MapAccessDeserializer::new(map))
        }
    }

    d.deserialize_map(PluginStop).map(Some)
}

/// Parse the process plugin IDs shared by both suite formats.
///
/// # Errors
/// Reject anything other than a list of strings.
pub fn reuse_workers<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeSet<String>, D::Error> {
    use serde::de::{DeserializeSeed, SeqAccess, Visitor};
    use std::fmt;

    const EXAMPLE: &str = r#""reuse_workers": ["phrases"]"#;

    struct PluginIds;

    impl<'de> Visitor<'de> for PluginIds {
        type Value = BTreeSet<String>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "a list of plugin IDs, for example {EXAMPLE}")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut ids = BTreeSet::new();
            while let Some(id) = seq.next_element_seed(PluginId)? {
                ids.insert(id);
            }
            Ok(ids)
        }
    }

    struct PluginId;

    impl<'de> DeserializeSeed<'de> for PluginId {
        type Value = String;

        fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<String, D::Error> {
            d.deserialize_str(self)
        }
    }

    impl Visitor<'_> for PluginId {
        type Value = String;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "a plugin ID string, for example {EXAMPLE}")
        }

        fn visit_str<E>(self, id: &str) -> Result<String, E> {
            Ok(id.to_owned())
        }
    }

    d.deserialize_seq(PluginIds)
}

/// Cases that share a configuration.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Suite {
    /// Configuration enabling the rules under test, relative to the suite file.
    pub config: PathBuf,
    /// Process plugins whose exports handle independent requests across cases.
    #[serde(default, deserialize_with = "reuse_workers")]
    pub reuse_workers: BTreeSet<String>,
    /// Each rule needs at least one silent case.
    pub cases: Vec<Case>,
    /// Directory the suite loaded from; resolves `config` and each `fixture`.
    #[serde(skip)]
    root: PathBuf,
}

/// One suite's pinned configuration and the processes allowed between cases.
pub struct SuiteWorkers<'a> {
    host: Box<Host>,
    ids: &'a BTreeSet<String>,
}

impl<'a> SuiteWorkers<'a> {
    /// # Errors
    /// Rejects names that do not identify configured process plugins.
    pub fn new(host: Host, ids: &'a BTreeSet<String>) -> Result<Self, String> {
        host.validate_workers(ids)?;
        Ok(Self {
            host: Box::new(host),
            ids,
        })
    }

    /// Start a fresh host for the next case.
    ///
    /// # Errors
    /// Returns an error if the configured extractors cannot start.
    pub fn case_host(&self) -> Result<Host, String> {
        self.host.case_host(!self.ids.is_empty())
    }

    /// Keep selected processes only after a complete evaluation and passing assertions.
    pub fn finish_case(&self, passed_and_complete: bool, cancellation: &Cancellation) {
        if passed_and_complete && !cancellation.cancelled() {
            self.host.finish_case(self.ids);
        } else {
            self.host.finish_case(&BTreeSet::new());
        }
    }
}

/// Outcome of one case: `failure` is `None` on success.
#[derive(Debug)]
pub struct CaseOutcome {
    /// The rule under test.
    pub rule: String,
    /// The case name, echoed from the suite.
    pub name: String,
    /// A human-readable reason when the case failed, otherwise `None`.
    pub failure: Option<String>,
    /// Evaluation errors remain visible even when expected.
    pub evaluation: Option<String>,
}

/// Outcome of a whole suite, one entry per case in declared order.
#[derive(Debug)]
pub struct SuiteOutcome {
    /// Per-case outcomes.
    pub cases: Vec<CaseOutcome>,
}

impl SuiteOutcome {
    /// True when every case passed.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.cases.iter().all(|case| case.failure.is_none())
    }
}

impl Case {
    fn expectation_error(&self, case: usize, index: usize, reason: &str) -> String {
        let context = case_context(Some(&self.name), Some(&self.rule));
        format!("{context}cases[{case}].expect[{index}]: {reason}")
    }

    fn validate_files(&self, files: &[InlineFile], case_index: usize) -> Result<(), String> {
        if files.is_empty()
            || self.text.is_some()
            || self.fixture.is_some()
            || self.path.is_some()
            || self.format.is_some()
            || self.fixed.is_some()
        {
            return Err(format!(
                "case {:?} needs nonempty files without fixture, text, path, format or fixed",
                self.name
            ));
        }
        let mut paths = BTreeSet::new();
        for file in files {
            validate_fixture(file.text.as_deref(), file.fixture.as_deref()).map_err(|error| {
                format!("case {:?} ({}): {error}", self.name, file.path.display())
            })?;
            if !is_below(&file.path) || !paths.insert(member_path(&file.path)) {
                return Err(format!(
                    "case {:?} has an invalid or duplicate path {}",
                    self.name,
                    file.path.display()
                ));
            }
        }
        for (index, want) in self.expect.iter().enumerate() {
            if !want
                .path
                .as_ref()
                .is_some_and(|path| is_below(path) && paths.contains(member_path(path)))
            {
                return Err(self.expectation_error(case_index, index, "must name a path in files"));
            }
        }
        Ok(())
    }
}

fn suite_error(text: &str, error: &serde_path_to_error::Error<serde_json::Error>) -> String {
    use serde_path_to_error::Segment;

    let Ok(root) = serde_json::from_str::<serde_json::Value>(text) else {
        return error.to_string();
    };
    let mut message = error.to_string();
    let mut path = error.path().iter();
    if matches!(path.next(), Some(Segment::Map { key }) if key == "cases")
        && let Some(Segment::Seq { index }) = path.next()
    {
        let case = &root["cases"][*index];
        let context = case_context(case["name"].as_str(), case["rule"].as_str());
        message = format!("{context}{message}");
    }
    if root.get("rule").is_some() {
        message
            .push_str(". Move the root-level `rule` into each case and keep `config` at the root.");
    }
    message
}

fn case_context(name: Option<&str>, rule: Option<&str>) -> String {
    match (name.filter(|name| !name.trim().is_empty()), rule) {
        (Some(name), Some(rule)) => format!("case {name:?}, rule {rule}, "),
        (Some(name), None) => format!("case {name:?}, "),
        (None, Some(rule)) => format!("rule {rule}, "),
        (None, None) => String::new(),
    }
}

impl Suite {
    /// Load and validate a case suite from a JSON file.
    ///
    /// # Errors
    /// Rejects invalid inputs, ambiguous expectations and rules without a silent case.
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = fs::read_to_string(path)
            .map_err(|e| format!("cannot read case file {}: {e}", path.display()))?;
        let invalid = |reason: String| format!("invalid case file {}: {reason}", path.display());
        let mut json = serde_json::Deserializer::from_str(&text);
        let mut suite: Self = serde_path_to_error::deserialize(&mut json)
            .map_err(|error| invalid(suite_error(&text, &error)))?;
        json.end().map_err(|error| invalid(error.to_string()))?;
        suite.root = path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        suite.validate().map_err(invalid)?;
        Ok(suite)
    }

    fn validate(&self) -> Result<(), String> {
        if self.cases.is_empty() {
            return Err("case suite must declare at least one case".into());
        }
        let silent: BTreeSet<_> = self
            .cases
            .iter()
            .filter(|case| case.expect.is_empty() && case.stop.is_none())
            .map(|case| &case.rule)
            .collect();
        for (case_index, case) in self.cases.iter().enumerate() {
            if case.rule.trim().is_empty() {
                return Err(format!("case {:?} must name a rule", case.name));
            }
            if let Some(stop) = &case.stop {
                stop.validate()
                    .map_err(|e| format!("case {:?}: {e}", case.name))?;
                if stop.rule != case.rule || case.fixed.is_some() {
                    return Err(format!(
                        "case {:?}: stop must name the case rule and cannot accompany fixed",
                        case.name
                    ));
                }
                if let Some(files) = &case.files
                    && !(stop.status == StopStatus::Incomplete && stop.member.is_none())
                    && !files.iter().any(|f| {
                        Some(member_path(&f.path)) == stop.member.as_deref().map(member_path)
                    })
                {
                    return Err(format!(
                        "case {:?}: stop must name a member of files",
                        case.name
                    ));
                }
            }
            if !silent.contains(&case.rule) {
                return Err(format!(
                    "rule {} must declare at least one negative (silent) case",
                    case.rule
                ));
            }
            for (index, want) in case.expect.iter().enumerate() {
                if want.finding != case.rule {
                    return Err(case.expectation_error(
                        case_index,
                        index,
                        "expects a finding from another rule",
                    ));
                }
                if case.files.is_none() && want.path.is_some() {
                    return Err(case.expectation_error(
                        case_index,
                        index,
                        "requires files to specify an expected path",
                    ));
                }
            }
            if let Some(files) = &case.files {
                case.validate_files(files, case_index)?;
                continue;
            }
            match (&case.fixture, &case.text) {
                (Some(_), Some(_)) => {
                    return Err(format!("case {:?} sets both fixture and text", case.name));
                }
                (None, None) => {
                    return Err(format!(
                        "case {:?} sets neither fixture nor text",
                        case.name
                    ));
                }
                // Without `path`, a fixture's own extension selects its adapter, so
                // `format` is meaningless beside it; reject it rather than ignore it.
                (Some(_), None) if case.format.is_some() && case.path.is_none() => {
                    return Err(format!(
                        "case {:?} sets format, which applies to inline text or a path, not a fixture",
                        case.name
                    ));
                }
                (None, Some(_)) if case.format.is_none() && case.path.is_none() => {
                    return Err(format!(
                        "case {:?} inline text requires a path or a format",
                        case.name
                    ));
                }
                _ => {}
            }
            // The format becomes a temp-file suffix; keep it a bare suffix so it
            // cannot escape the temp directory.
            if let Some(format) = case.format.as_ref().filter(|format| !is_suffix(format)) {
                return Err(format!(
                    "case {:?} has an invalid format {format:?}; use a bare suffix like \"md\"",
                    case.name
                ));
            }
            if let Some(path) = case.path.as_ref().filter(|path| !is_below(path)) {
                return Err(format!(
                    "case {:?} has an invalid path \"{}\"; name a file below the \
                     configuration's directory, relative to it and without `..`",
                    case.name,
                    path.display()
                ));
            }
        }
        Ok(())
    }

    /// Plan and run each case as the command line does (ADR 0065), and report its
    /// outcome. Nothing connects a decision model.
    ///
    /// # Errors
    /// Returns an error if the suite's configuration cannot be loaded. Per-case
    /// failures are carried in the returned outcome, not raised here.
    pub async fn run(
        &self,
        registry: &crate::rule_definition::Registry,
        network: Option<Network>,
        cancellation: &Cancellation,
    ) -> Result<SuiteOutcome, String> {
        let config = self.root.join(&self.config);
        let suite = SuiteWorkers::new(Host::load(registry, &config)?, &self.reuse_workers)?;
        let root = suite.host.configuration().root();
        let project_validation = OnceLock::new();
        let mut cases = Vec::with_capacity(self.cases.len());
        for case in &self.cases {
            let prepare = |fixtures: &[Materialized]| {
                let host = if case.fixed.is_some() {
                    suite.host.case_host(false)?
                } else {
                    suite.case_host()?
                };
                Self::prepare(
                    host,
                    case,
                    fixtures,
                    network.clone(),
                    cancellation,
                    &project_validation,
                )
            };
            let mut evaluation = None;
            let failure = self
                .run_case(root, case, prepare, &mut evaluation)
                .await
                .err();
            suite.finish_case(failure.is_none() && evaluation.is_none(), cancellation);
            cases.push(CaseOutcome {
                rule: case.rule.clone(),
                name: case.name.clone(),
                failure,
                evaluation,
            });
        }
        Ok(SuiteOutcome { cases })
    }

    /// Plan a run on one case, with the case's content instead of any file there.
    fn prepare(
        host: Host,
        case: &Case,
        fixtures: &[Materialized],
        network: Option<Network>,
        cancel: &Cancellation,
        project_validation: &OnceLock<Result<(), String>>,
    ) -> Result<Run, String> {
        // A host reads every file in the format that it's given.
        let named = case.path.as_ref().and(case.format.as_deref());
        let host = host.with_format(named);
        let base = host.configuration().root().to_path_buf();
        let inputs: Vec<_> = fixtures
            .iter()
            .map(|file| RunInput::file(&base, &file.path))
            .collect();
        let sources = fixtures
            .iter()
            .map(|file| (base.join(&file.path), file.content.clone()));
        let texts = if case.files.is_some() {
            Texts::inline(sources)
        } else {
            Texts::new(sources)
        };
        let arguments = run::named(&inputs);
        let host = host.with_texts(texts.clone());
        let request = PlanRequest {
            inputs,
            arguments: Some(&arguments),
            selected: std::slice::from_ref(&case.rule),
            offered: RuleServices::of(&RuleService::ALL),
            shows_skips: true,
            reject: Reject::Plan,
        };
        let plan = if case.files.is_some() {
            const OUTSIDE: &str = "outside the selected file sets. Correct the fixture path or change the set pattern to include it";
            let due = host.due_with_proposed(&arguments, request.selected, &[], true)?;
            if let Some(rule) = due.skipped.first() {
                let paths = fixtures
                    .iter()
                    .map(|file| file.path.display().to_string())
                    .collect::<Vec<_>>();
                return Err(format!(
                    "{rule}: {}; {}: {OUTSIDE}",
                    super::file_sets::NO_MEMBERS,
                    paths.join(", ")
                ));
            }
            let incomplete = due
                .rules
                .iter()
                .any(|rule| rule.inventory_error().is_some());
            let mut plan = RunPlan::plan_with_sets(host, request, due, None)?;
            if plan.file_sets().rules.is_empty() {
                return Err(format!("{}: files requires a file-set rule", case.rule));
            }
            // The planner keeps members without a format separate from unreadable inputs.
            plan.explain_unrecognized_inputs(if incomplete {
                "could not confirm file-set membership because discovery was incomplete"
            } else {
                OUTSIDE
            });
            plan
        } else {
            RunPlan::new(host, request)?
        };
        let config = plan.host().configuration();
        let mut project_inputs = config.project_inputs();
        if let Some(path) = &project_inputs
            && case.fixed.is_none()
            && plan.file_sets().rules.is_empty()
            && plan.selections().all(|selection| {
                selection.workers.is_empty()
                    && selection
                        .builtin
                        .iter()
                        .all(|rule| !rule.metadata().needs(RuleService::ProjectFiles))
            })
        {
            // Invalid project inputs fail even local cases. Share only the validation
            // result within this suite. A reference check needs its own fixture text.
            project_validation
                .get_or_init(|| {
                    ReferenceInputs::read(path, config, &ReadLog::default(), &Texts::default())
                        .map(drop)
                })
                .clone()?;
            project_inputs = None;
        }
        let services = RunServices {
            network,
            ..RunServices::default()
        };
        let settings = RunSettings {
            project_inputs,
            linked_base: None,
            linked_format: None,
            texts,
            reads: ReadLog::default(),
            planning: false,
            reuse: None,
            baseline: None,
            cancel: cancel.clone(),
            base,
        };
        Run::new(plan, services, settings)
    }

    async fn run_case(
        &self,
        root: &Path,
        case: &Case,
        prepare: impl Fn(&[Materialized]) -> Result<Run, String>,
        evaluation: &mut Option<String>,
    ) -> Result<(), String> {
        let fixtures = match &case.files {
            Some(files) => files
                .iter()
                .map(|file| {
                    let content = match (&file.text, &file.fixture) {
                        (Some(text), None) => text.as_bytes().to_vec(),
                        (None, Some(relative)) => {
                            let path = self.root.join(relative);
                            fs::read_to_string(&path)
                                .map_err(|error| {
                                    format!(
                                        "{}: cannot read fixture {}: {error}",
                                        file.path.display(),
                                        path.display()
                                    )
                                })?
                                .into_bytes()
                        }
                        _ => return Err("expected exactly one of text or fixture".to_owned()),
                    };
                    Ok(Materialized {
                        path: member_path(&file.path).to_owned(),
                        content,
                        _temp: None,
                    })
                })
                .collect::<Result<Vec<_>, String>>()?,
            None => vec![self.materialize(root, case)?],
        };
        let run = prepare(&fixtures)?;
        let outcome = run.check(|_, _| Ok(())).await?;
        *evaluation = require_complete(&outcome.report).err();
        if let Some(stop) = &case.stop {
            let comparison = ExpectedStop::compare(
                std::slice::from_ref(stop),
                &outcome.report,
                case.files.is_none().then_some(fixtures[0].path.as_path()),
            );
            if !comparison.errors.is_empty() {
                return Err(comparison.errors.join("; "));
            }
            if let Some(detail) = evaluation {
                *detail = format!("expected stop: {detail}");
            }
        } else if let Some(error) = evaluation {
            return Err(error.clone());
        }
        // A rule that didn't run finds nothing, which a negative case would accept.
        if let Some(skip) = outcome.skips.groups(&outcome.report).first() {
            let rules = skip.rules.join(", ");
            return Err(format!("{rules} didn't run: {}", skip.reason));
        }
        // An override can turn the rule off for the case's path. One that compares files
        // still runs, as it does when a command names that path.
        let artifacts = outcome.report.artifacts();
        let mut selected = artifacts.iter().flat_map(ArtifactReport::selected);
        if outcome.report.file_sets().is_empty() && !selected.any(|rule| rule.as_str() == case.rule)
        {
            return Err(format!("{} didn't run: it's off for this path", case.rule));
        }
        compare(
            &case.expect,
            findings(&outcome.report),
            case.files.is_none().then_some(fixtures[0].path.as_path()),
        )?;
        match &case.fixed {
            Some(expected) => assert_fixed(prepare(&fixtures)?, &fixtures[0], expected).await,
            None => Ok(()),
        }
    }

    fn materialize(&self, root: &Path, case: &Case) -> Result<Materialized, String> {
        let (source, content) = match (&case.fixture, &case.text) {
            (Some(relative), _) => {
                // The case's configuration can be in another directory, so a path relative to
                // the current one would name a different file there.
                let source = std::path::absolute(self.root.join(relative))
                    .map_err(|error| format!("cannot resolve a fixture's path: {error}"))?;
                let content = fs::read(&source)
                    .map_err(|e| format!("cannot read fixture {}: {e}", source.display()))?;
                (Some(source), content)
            }
            (None, Some(text)) => (None, text.clone().into_bytes()),
            (None, None) => return Err("case has no fixture or text".into()),
        };
        let stated = case.path.as_ref().map(|path| root.join(path));
        if let Some(path) = stated.or(source) {
            return Ok(Materialized {
                path,
                content,
                _temp: None,
            });
        }
        let format = case
            .format
            .as_ref()
            .ok_or("inline text requires a path or a format")?;
        let temp = TempDir::new()?;
        let path = temp.0.join(format!("inline.{format}"));
        fs::write(&path, &content).map_err(|e| format!("cannot write inline fixture: {e}"))?;
        Ok(Materialized {
            path,
            content,
            _temp: Some(temp),
        })
    }
}

/// Reject a report that holds a failure. A rule that compares files can fail in another
/// file than the case's.
fn require_complete(report: &RunReport) -> Result<(), String> {
    let failures: Vec<_> = report
        .artifacts()
        .iter()
        .flat_map(|file| {
            file.failures().iter().map(move |failure| {
                format!(
                    "{}: {} {}: {}",
                    file.path(),
                    failure.subject,
                    failure.status,
                    failure.message
                )
            })
        })
        .chain(
            report
                .artifacts()
                .iter()
                .flat_map(|file| file.unresolved().into_iter().map(|u| u.message)),
        )
        .chain(report.file_sets().iter().flat_map(|record| {
            let failures = record.failures.iter();
            failures.map(move |failure| format!("{}: {failure}", record.rule))
        }))
        .collect();
    if report.completion() == Completion::Complete {
        Ok(())
    } else if failures.is_empty() {
        Err("incomplete check".into())
    } else {
        Err(failures.join("; "))
    }
}

fn findings(report: &RunReport) -> Vec<(&Path, &Diagnostic)> {
    report
        .artifacts()
        .iter()
        .flat_map(|artifact| {
            artifact
                .findings()
                .iter()
                .map(move |finding| (Path::new(artifact.path()), finding))
        })
        .collect()
}

/// Keeps what the fixes of a case made of its content, without writing it.
struct CaseFix(Option<FixedFile>);

impl FixHost for CaseFix {
    fn before_read(&mut self, _: &RunInput) -> Result<(), String> {
        Ok(())
    }

    fn fixed(&mut self, _: &RunInput, file: FixedFile) -> Result<(), String> {
        self.0 = Some(file);
        Ok(())
    }

    fn writes(&self) -> bool {
        false
    }
}

/// Apply the rule's fixes to a fixed point and assert the result matches the
/// case's `fixed` text, converged, and left no surviving finding (ADR 0012).
/// Fixes are applied at the unsafe tier so a rule's declared fixes are tested
/// regardless of their safety label; no file is written.
async fn assert_fixed(run: Run, fixture: &Materialized, expected: &str) -> Result<(), String> {
    let mut host = CaseFix(None);
    let outcome = run.fix(fix::Tier::Unsafe, &mut host, |_, _| Ok(())).await?;
    require_complete(&outcome.report)?;
    let (fixed, stop) = match host.0 {
        Some(file) => (file.fixed, file.stop),
        // Only a rule that compares files reads this one, and it offers no fix.
        None => (
            String::from_utf8(fixture.content.clone()).map_err(|error| error.to_string())?,
            fix::Stop::Converged,
        ),
    };
    if fixed != expected {
        return Err(format!(
            "fixed output mismatch:\n--- expected\n{expected}\n--- actual\n{fixed}"
        ));
    }
    if !matches!(stop, fix::Stop::Converged) {
        return Err(format!("fixes did not converge: stopped as {stop:?}"));
    }
    let remaining = findings(&outcome.report).len();
    if remaining > 0 {
        return Err(format!("{remaining} finding(s) remain after fixing"));
    }
    Ok(())
}

/// A case's content and the file that it's checked as, with an optional temp
/// directory that outlives the run.
struct Materialized {
    path: PathBuf,
    content: Vec<u8>,
    _temp: Option<TempDir>,
}

/// A process-unique temp directory removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Result<Self, String> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "omnicaliber-harness-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).map_err(|e| format!("cannot create temp fixture dir: {e}"))?;
        Ok(Self(path))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Exact multiset comparison: every expectation matches a distinct finding and
/// no finding is left over. Findings are canonicalized first so the message is
/// stable under the concurrent `--jobs` fan-out.
fn compare(
    expected: &[Expectation],
    mut remaining: Vec<(&Path, &Diagnostic)>,
    single_path: Option<&Path>,
) -> Result<(), String> {
    // Each artifact already orders its findings. Preserve that order within a path.
    remaining.sort_by_key(|(path, _)| *path);
    let describe = |path: Option<&Path>,
                    rule: &str,
                    location: &ExpectedLocation,
                    code: Option<&str>,
                    message: Option<&str>,
                    severity: Option<crate::Severity>| {
        let level = severity.map_or_else(String::new, |s| format!(" severity={s}"));
        let prefix = path.map_or_else(String::new, |p| format!("{}: ", p.display()));
        let code = code.map_or_else(String::new, |c| format!(" code={c:?}"));
        let message = message.map_or_else(String::new, |m| format!(" message={m:?}"));
        let place = match location {
            ExpectedLocation::Substring(text) => format!("~ {text:?}"),
            ExpectedLocation::WholeFile => "(whole file)".into(),
        };
        format!("{prefix}{rule} {place}{code}{message}{level}")
    };
    let locations: Vec<_> = remaining
        .iter()
        .map(|(_, f)| {
            if f.whole_file {
                ExpectedLocation::WholeFile
            } else {
                ExpectedLocation::Substring(excerpt(f))
            }
        })
        .collect();
    // Only a span can match another member of a checkout comparison.
    let paths: Vec<_> = expected
        .iter()
        .map(|want| match want.location {
            ExpectedLocation::WholeFile => want.path.as_deref().or(single_path),
            ExpectedLocation::Substring(_) => want.path.as_deref(),
        })
        .collect();
    let mut owners = vec![None; remaining.len()];
    let mut missing = Vec::new();
    for (index, want) in expected.iter().enumerate() {
        if !assign(index, &mut owners, |i, j| {
            let want = &expected[i];
            let (path, finding) = remaining[j];
            paths[i].is_none_or(|p| member_path(p) == path)
                && finding.rule_id.as_str() == want.finding
                && want.severity.is_none_or(|s| finding.severity() == s)
                && match (&want.location, &locations[j]) {
                    (ExpectedLocation::Substring(text), ExpectedLocation::Substring(actual)) => {
                        actual.contains(text)
                    }
                    (ExpectedLocation::WholeFile, ExpectedLocation::WholeFile) => true,
                    _ => false,
                }
                && want
                    .code
                    .as_ref()
                    .is_none_or(|code| finding.finding_code.as_ref() == Some(code))
                && want
                    .message
                    .as_ref()
                    .is_none_or(|message| &finding.message == message)
        }) {
            missing.push(describe(
                paths[index],
                &want.finding,
                &want.location,
                want.code.as_deref(),
                want.message.as_deref(),
                want.severity,
            ));
        }
    }
    if missing.is_empty() && owners.iter().all(Option::is_some) {
        return Ok(());
    }
    let mut parts = Vec::new();
    if !missing.is_empty() {
        parts.push(format!("missing [{}]", missing.join(", ")));
    }
    if owners.iter().any(Option::is_none) {
        let show_level = expected.iter().any(|want| want.severity.is_some());
        let show_message = expected.iter().any(|want| want.message.is_some());
        let extra = remaining
            .iter()
            .zip(&locations)
            .zip(owners)
            .filter_map(|(item, owner)| owner.is_none().then_some(item))
            .map(|((path, finding), location)| {
                describe(
                    Some(*path),
                    finding.rule_id.as_str(),
                    location,
                    finding.finding_code.as_deref(),
                    show_message.then_some(&finding.message),
                    show_level.then_some(finding.severity()),
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        parts.push(format!("unexpected [{extra}]"));
    }
    Err(parts.join("; "))
}

// A leading dot component disappears when the host joins the configuration root.
fn member_path(path: &Path) -> &Path {
    path.strip_prefix(".").unwrap_or(path)
}

fn is_suffix(format: &str) -> bool {
    !format.is_empty() && format.chars().all(|c| c.is_ascii_alphanumeric())
}

/// Whether a path names something below the directory that it's relative to,
/// without `..`, which the host can't resolve through a missing directory.
fn is_below(path: &Path) -> bool {
    let directory = path.to_string_lossy().ends_with(std::path::is_separator);
    !directory
        && path.file_name().is_some()
        && path
            .components()
            .all(|part| matches!(part, Component::CurDir | Component::Normal(_)))
}

// A broad expectation can take the only match for a later code or message.
// Search for a free match, then move earlier matches along that path.
fn assign(
    start: usize,
    owners: &mut [Option<usize>],
    matches: impl Fn(usize, usize) -> bool,
) -> bool {
    let mut queue = std::collections::VecDeque::from([(start, None)]);
    let mut via = vec![None; owners.len()];
    let mut unvisited = owners.len();
    while let Some((want, previous)) = queue.pop_front() {
        for index in 0..owners.len() {
            if via[index].is_some() || !matches(want, index) {
                continue;
            }
            via[index] = Some((want, previous));
            if let Some(owner) = owners[index] {
                unvisited -= 1;
                if unvisited == 0 {
                    return false;
                }
                queue.push_back((owner, Some(index)));
            } else {
                let mut i = index;
                while let Some((owner, previous)) = via[i] {
                    owners[i] = Some(owner);
                    let Some(parent) = previous else { break };
                    i = parent;
                }
                return true;
            }
        }
    }
    false
}

/// Only primary spans identify a finding. Related files can quote the same text.
fn excerpt(finding: &Diagnostic) -> String {
    let mut text = String::new();
    let mut separators = finding.prose_separators.iter().copied().peekable();
    for (index, fragment) in finding.identifying_fragments().iter().enumerate() {
        if separators.next_if_eq(&index).is_some() {
            text.push(' ');
        }
        text.push_str(&fragment.excerpt);
    }
    text
}

#[cfg(test)]
#[tokio::test(flavor = "current_thread")]
async fn local_cases_read_the_inventory_once_per_suite_run() -> Result<(), String> {
    use super::run::reference_inputs::INVENTORY_READS;
    use serde_json::json;

    let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
    let write = |name: &str, data: serde_json::Value| {
        fs::write(directory.path().join(name), data.to_string()).map_err(|error| error.to_string())
    };
    let registry = crate::rule_definition::Registry::new(crate::rules::suite())?;
    let rule = "omnicaliber/suppression-reason";
    write(
        "config.json",
        json!({"project":"refs.json","rules":{rule:{}}}),
    )?;
    let cases = ["one", "two"].map(|name| {
        json!({
            "rule": rule, "name": name, "path": "input.md", "text": "Hello", "expect": []
        })
    });
    write("suite.json", json!({"config":"config.json", "cases":cases}))?;
    let suite = Suite::load(&directory.path().join("suite.json"))?;
    for root in [".", "missing", "."] {
        write(
            "refs.json",
            json!({"projects":[{"name":"local","root":root,"revision":"test"}]}),
        )?;
        let before = INVENTORY_READS.get();
        let outcome = suite.run(&registry, None, &Cancellation::default()).await?;
        assert_eq!(outcome.cases.len(), 2);
        assert_eq!(outcome.passed(), root == ".", "{outcome:?}");
        assert_eq!(INVENTORY_READS.get() - before, 1, "{root}");
    }
    Ok(())
}

#[test]
fn an_unread_member_prevents_assessing_a_matched_collection_stop() {
    use crate::execution::run_results::FileSetMembers;
    let rule = crate::rule_id::RuleId::from_static("test/actions");
    let stop = ExpectedStop {
        rule: rule.to_string(),
        status: StopStatus::Incomplete,
        set: Some("jobs".into()),
        member: Some("a.yml".into()),
        reason_contains: "no version".into(),
        input: None,
        target: None,
    };
    let member = |path: &str, error: &str, returned: bool| FileSetMember {
        collection: None,
        path: path.into(),
        snapshot: None,
        error: Some(error.into()),
        collection_errors: if returned {
            vec![error.into()]
        } else {
            Vec::new()
        },
    };
    let jobs = FileSetMembers {
        files: vec!["*.yml".into()],
        exclude: vec![],
        complete: false,
        members: vec![
            member("a.yml", "no version", true),
            member("b.yml", "unreadable", false),
        ],
        unlisted: vec![],
    };
    let report = RunReport::of_file_sets(
        vec![FileSetRecord {
            rule,
            identity: "actions".into(),
            comparison: None,
            comparison_errors: vec![],
            withheld: 0,
            suppressed: 0,
            worker_targets: None,
            examined_files: std::collections::BTreeSet::new(),
            sets: [("jobs".into(), jobs)].into(),
            failures: vec!["incomplete collection".into()],
        }],
        false,
    );
    let comparison = ExpectedStop::compare(&[stop], &report, None);
    assert!(
        comparison
            .errors
            .iter()
            .any(|error| error.contains("unreadable"))
    );
    assert!(comparison.matched_rules.is_empty());
}
