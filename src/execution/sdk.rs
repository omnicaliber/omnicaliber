//! Capture synchronous SDK callbacks and apply the shared Rust result policy.
use super::run_results::{ArtifactAccumulator, Diagnostic, InputSource};
use crate::artifacts::evidence::Snapshot;
use crate::finding_management::baseline::Baseline;
use crate::severity::Severity;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CapturedRun {
    path: String,
    source: String,
    checks: Vec<Check>,
    #[serde(default = "default_semantics")]
    semantics: String,
    #[serde(default)]
    revision: Option<crate::artifacts::revisions::Revision>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Check {
    id: String,
    findings: Vec<serde_json::Value>,
    failures: Vec<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceFinding {
    message: String,
    spans: Vec<Range<usize>>,
    #[serde(default)]
    finding_code: Option<String>,
    #[serde(default)]
    severity: Option<Severity>,
    #[serde(default)]
    confidence: Option<f64>,
    #[serde(default)]
    fix: Option<super::fix::Fix>,
    #[serde(default)]
    frequency: Option<SourceFrequency>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceFrequency {
    count: usize,
    words: usize,
    rate: f64,
    per: f64,
    maximum: f64,
}

impl SourceFrequency {
    fn capture(self, spans: usize) -> Result<super::run_results::Frequency, String> {
        crate::artifacts::prose::FrequencyPolicy::new(self.per, self.maximum)
            .map_err(|error| error.to_string())?;
        if !self.rate.is_finite() || self.rate < 0.0 || self.count != spans {
            return Err("invalid frequency measurements or supporting occurrence count".into());
        }
        Ok(super::run_results::Frequency {
            count: self.count,
            occurrences: None,
            words: self.words,
            rate: self.rate,
            per: self.per,
            maximum: self.maximum,
            exceeded: self.words > 0 && self.rate > self.maximum,
        })
    }
}

fn default_semantics() -> String {
    "source-check-v1".into()
}

/// Ground SDK callback results and apply the same baseline and gate as native runs.
/// The JSON boundary belongs to the language binding, not the worker protocol.
///
/// # Errors
/// Rejects malformed callback envelopes, unqualified/duplicate rule IDs, invalid
/// baselines. Incomplete baseline generation returns the report with `baseline_error`.
pub fn finish_json(
    request: &str,
    baseline: Option<&str>,
    generate: bool,
) -> Result<String, String> {
    let request: CapturedRun = serde_json::from_str(request).map_err(|error| error.to_string())?;
    finish_captured(request, &[], baseline, generate)
}

fn finish_captured(
    request: CapturedRun,
    builtins: &[crate::rules::Rule],
    baseline: Option<&str>,
    generate: bool,
) -> Result<String, String> {
    if baseline.is_some() && generate {
        return Err("baseline matching and generation are mutually exclusive".into());
    }
    if request.path.is_empty() {
        return Err("an artifact path is required".into());
    }
    let mut selected = Vec::new();
    let mut seen = BTreeSet::new();
    for id in request
        .checks
        .iter()
        .map(|check| check.id.as_str())
        .chain(builtins.iter().map(crate::rules::Rule::id))
    {
        match crate::rule_id::RuleId::new(id) {
            Ok(id) if seen.insert(id.clone()) => selected.push(id),
            _ => return Err(format!("invalid or duplicate qualified rule identity {id}")),
        }
    }
    let snapshot = Snapshot::new(request.source.as_bytes());
    let primary = InputSource {
        evaluation: None,
        source: "primary".into(),
        path: request.path.clone(),
        snapshot: Some(snapshot.clone()),
        error: None,
    };
    let inputs = selected
        .iter()
        .map(|id| {
            (
                id.to_string(),
                BTreeMap::from([("primary".into(), primary.clone())]),
            )
        })
        .collect();
    let mut artifact = ArtifactAccumulator::new(request.path.clone(), &request.semantics, selected)
        .with_identities(super::evaluation_identities(builtins));
    if let Some(revision) = request.revision {
        artifact.capture_revision(revision);
    }
    artifact.capture_snapshot(snapshot);
    let fragments = super::capture::Fragments::new(&request.source);
    for check in request.checks {
        let id = crate::rule_id::RuleId::new(&check.id)?;
        let failures = check.failures.into_iter().map(Err);
        let findings = check.findings.into_iter().map(|finding| {
            serde_json::from_value(finding)
                .map_err(|error| error.to_string())
                .and_then(|finding| capture(&fragments, &id, finding))
        });
        artifact.record(&id, failures.chain(findings));
    }
    if !builtins.is_empty() {
        record_builtins(&mut artifact, &request.source, builtins);
    }
    artifact.set_dependencies(inputs, Vec::new());
    let report = super::run_results::RunReport::new(vec![artifact.finish()], false);
    let result = finish_report(report, baseline, generate)?;
    serde_json::to_string(&result).map_err(|error| error.to_string())
}

/// Markdown prose without inline suppression directives, matching the callback
/// rules evaluated beside it.
struct SdkProse<'a> {
    source: &'a str,
    prose: crate::artifacts::markdown::ProseView,
}

impl crate::artifacts::text::TextSource for SdkProse<'_> {
    fn source(&self) -> &str {
        self.source
    }

    fn resolve_evidence(
        &self,
        span: Range<usize>,
    ) -> Result<crate::artifacts::evidence::Evidence, String> {
        <str as crate::artifacts::text::TextSource>::resolve_evidence(self.source, span)
    }
}

impl crate::artifacts::text::ProseArtifact for SdkProse<'_> {
    fn prose(&self) -> crate::artifacts::markdown::ProseView {
        self.prose.clone()
    }

    fn comments(&self) -> Vec<crate::artifacts::text::SourceComment> {
        Vec::new()
    }
}

/// Evaluate configured first-party rules natively and record them in the SDK artifact.
fn record_builtins(artifact: &mut ArtifactAccumulator, source: &str, rules: &[crate::rules::Rule]) {
    let document = SdkProse {
        source,
        prose: crate::artifacts::markdown::Document::parse(source).prose(),
    };
    let report = super::lint_prose_sync(&document, rules);
    let mut results: BTreeMap<&crate::rule_id::RuleId, Vec<Result<Diagnostic, String>>> = rules
        .iter()
        .map(|rule| (rule.rule_id(), Vec::new()))
        .collect();
    for evaluated in report.artifacts() {
        artifact.extend_unread(evaluated.unread().iter().cloned());
        for finding in evaluated.findings() {
            match results.get_mut(&finding.rule_id) {
                Some(entries) => entries.push(Ok(finding.clone())),
                None => artifact.fail(super::run_results::Failure::rule(
                    finding.rule_id.clone(),
                    "unselected built-in finding",
                )),
            }
        }
        for failure in evaluated.failures() {
            match failure.rule_id().and_then(|id| results.get_mut(id)) {
                Some(entries) => entries.push(Err(failure.message.clone())),
                None => artifact.fail(failure.clone()),
            }
        }
    }
    // Judge completion once across every artifact, so an empty report cannot
    // turn the selection into silent successes.
    for (id, entries) in &mut results {
        let completed = report
            .artifacts()
            .iter()
            .any(|evaluated| evaluated.completed().iter().any(|done| done == *id));
        if !completed && entries.iter().all(Result::is_ok) {
            entries.push(Err("built-in rule did not complete".into()));
        }
    }
    for (id, entries) in results {
        artifact.record(id, entries);
    }
}

/// Finalize SDK results, evaluating configured first-party definitions natively.
///
/// `builtin_rules` maps qualified IDs to options. Rust evaluates those rules against
/// `source` and records them beside the callback `checks` in one artifact; an ID
/// may not appear in both. The caller's `semantics` applies only to the callback
/// `checks`; each built-in rule identifies itself.
///
/// # Errors
/// Rejects invalid built-in configuration or callback envelopes.
pub fn finish_json_with_registry(
    registry: &crate::rule_definition::Registry,
    request: &str,
    baseline: Option<&str>,
    generate: bool,
) -> Result<String, String> {
    let mut envelope: serde_json::Value =
        serde_json::from_str(request).map_err(|error| error.to_string())?;
    let object = envelope
        .as_object_mut()
        .ok_or("expected a callback object")?;
    let configured: BTreeMap<String, serde_json::Value> = object
        .remove("builtin_rules")
        .map(serde_json::from_value)
        .transpose()
        .map_err(|error| error.to_string())?
        .unwrap_or_default();
    let rules = configured
        .into_iter()
        .map(|(id, options)| registry.configure(&id, options))
        .collect::<Result<Vec<_>, _>>()?;
    let request: CapturedRun =
        serde_json::from_value(envelope).map_err(|error| error.to_string())?;
    finish_captured(request, &rules, baseline, generate)
}

/// Shared finalization result, retaining failed baseline generation beside the run.
#[derive(serde::Serialize)]
pub struct FinalizedRun {
    /// Captured diagnostics after baseline matching.
    pub report: super::run_results::RunReport,
    /// Newly generated baseline, when requested and coverage is complete.
    pub baseline: Option<Baseline>,
    /// Reason baseline generation could not complete.
    pub baseline_error: Option<String>,
}

/// Name a report after its file, and apply the file's severity and confidence
/// `policy`, then the `baseline`. A baseline that can't be compared fails the report
/// and keeps its findings.
pub fn resolve_report(
    report: &mut super::run_results::RunReport,
    key: &str,
    policy: &crate::finding_management::FindingPolicy,
    baseline: Option<&Baseline>,
) {
    use super::run_results::{Failure, FailureSubject};
    report.identify(key);
    report.apply_policy(policy);
    if let Some(baseline) = baseline
        && let Err(message) = apply_baseline(report, baseline)
    {
        report.fail(Failure::stage(FailureSubject::Baseline, message));
    }
}

/// Preserve comparisons, accepting findings only on fully evaluated artifacts.
/// # Errors
/// Rejects invalid evidence or incompatible explicit revision records.
pub fn apply_baseline(
    report: &mut super::run_results::RunReport,
    baseline: &Baseline,
) -> Result<(), String> {
    baseline.apply(report)
}

impl FinalizedRun {
    /// Baseline generation succeeds independently of whether the captured run has findings.
    #[must_use]
    pub fn exit_code(&self) -> u8 {
        if self.baseline_error.is_some() || self.report.command_failed() {
            2
        } else if self.baseline.is_some() {
            0
        } else {
            self.report.exit_code()
        }
    }
}

/// Apply baseline policy to a captured run without executing checks again.
/// # Errors
/// Rejects conflicting baseline options and invalid baseline data.
pub fn finish_report(
    mut report: super::run_results::RunReport,
    baseline: Option<&str>,
    generate: bool,
) -> Result<FinalizedRun, String> {
    if baseline.is_some() && generate {
        return Err("baseline matching and generation are mutually exclusive".into());
    }
    if let Some(baseline) = baseline {
        apply_baseline(&mut report, &Baseline::from_json(baseline)?)?;
    }
    let (baseline, baseline_error) = if generate {
        match Baseline::from_report(&report) {
            Ok(baseline) => (Some(baseline), None),
            Err(error) => (None, Some(error)),
        }
    } else {
        (None, None)
    };
    Ok(FinalizedRun {
        report,
        baseline,
        baseline_error,
    })
}

fn capture(
    source: &super::capture::Fragments<'_>,
    id: &crate::rule_id::RuleId,
    finding: SourceFinding,
) -> Result<Diagnostic, String> {
    if finding.spans.is_empty() {
        return Err("finding requires original evidence".into());
    }
    if finding
        .confidence
        .is_some_and(|value| !value.is_finite() || !(0.0..=1.0).contains(&value))
    {
        return Err("confidence must be in 0..=1".into());
    }
    let frequency = finding
        .frequency
        .map(|frequency| frequency.capture(finding.spans.len()))
        .transpose()?;
    let fragments = finding
        .spans
        .into_iter()
        .map(|span| source.capture(span))
        .collect::<Result<Vec<_>, _>>()?;
    let mut diagnostic = Diagnostic::new(
        super::run_results::Producer::Sdk,
        id.clone(),
        finding.message,
        fragments,
    )?
    .with_severity(finding.severity.unwrap_or(Severity::Error));
    diagnostic.finding_code = finding.finding_code;
    diagnostic.confidence = finding.confidence;
    diagnostic.frequency = frequency;
    diagnostic.fix = finding.fix;
    Ok(diagnostic)
}

/// One file for [`check_file_json`]: its bytes, format, and configuration.
#[cfg(not(target_arch = "wasm32"))]
pub struct FileCheck<'a> {
    /// The file's content.
    pub data: &'a [u8],
    /// Format name, such as `pdf` or `docx`; see
    /// [`crate::config::ScopedConfig::format`]. `None` infers it from the
    /// extension of `path` as `check` does, and rejects an unknown one.
    pub format: Option<&'a str>,
    /// Configuration JSON with the same schema `check` reads.
    pub config: &'a str,
    /// Absolute directory that override globs and extractor commands resolve
    /// against, like the directory of a configuration file.
    pub config_dir: &'a std::path::Path,
    /// The file's path, relative to `config_dir` or absolute. It selects path
    /// overrides and names the artifact in the report.
    pub path: &'a str,
    /// Whether to run programs that `config` names.
    pub programs: crate::extractors::ConfiguredPrograms,
}

/// Check one file's bytes the way `check` does and finalize the run like
/// [`finish_report`] (ADR 0055). The configuration's rules, overrides,
/// severity policy, and extractors apply. Linked-source rules need a checkout and
/// worker rules need a plugin host, so each fails by name. No model provider, URL
/// retrieval, or project inventory is available, so rules that need them fail or
/// plan. A [default rule](crate::rules::Rule::unrequested) that can't check the
/// format is skipped, and the report lists it.
///
/// # Errors
/// Rejects an unknown format or file extension, invalid configuration, both `baseline` and
/// `generate`, a relative `config_dir`,
/// rules that `config` names and no route from the format reaches, and text input that can't be
/// decoded or parsed when no source-text or linked-source rule is selected.
/// Other failures stay in the report.
#[cfg(not(target_arch = "wasm32"))]
pub fn check_file_json(
    registry: &crate::rule_definition::Registry,
    file: &FileCheck<'_>,
    baseline: Option<&str>,
    generate: bool,
) -> Result<String, String> {
    use super::{
        run_results::Failure,
        views::{self, FileInput, FileRequest, HostServices, lint_file},
    };
    if baseline.is_some() && generate {
        return Err("baseline matching and generation are mutually exclusive".into());
    }
    let config: crate::config::Config =
        serde_json::from_str(file.config).map_err(|error| format!("configuration: {error}"))?;
    let scoped = config.compile(registry, file.config_dir)?;
    let target = file.config_dir.join(file.path);
    let target = Some(target.as_path());
    let format = scoped.format(file.format, Some(std::path::Path::new(file.path)))?;
    if format == crate::formats::Format::Website {
        return Err("website captures are directories, not file bytes".into());
    }
    let selected = scoped.select(target, &[])?;
    let plugin_rules: Vec<_> = selected
        .workers
        .iter()
        .chain(&selected.file_sets)
        .map(|rule| rule.id().clone())
        .collect();
    let mut left_out = selected.left_out;
    left_out.extend(plugin_rules.iter().cloned());
    let selection = scoped.structured(target)?;
    let (unrequested, mut rules): (Vec<_>, Vec<_>) = selected
        .builtin
        .into_iter()
        .partition(crate::rules::Rule::unrequested);
    let skipped = views::inapplicable(format, target, &unrequested, selection.has_fields())?;
    let runs = |rule: &crate::rules::Rule| skipped.iter().all(|skip| skip.rule != *rule.rule_id());
    rules.extend(unrequested.into_iter().filter(runs));
    views::validate(format, &rules, selection.has_fields())?;
    let extractors = scoped.extractors(file.programs)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?;
    let mut report = runtime.block_on(lint_file(
        FileRequest {
            format,
            input: FileInput::Bytes(file.data),
            rules: &rules,
            selection: &selection,
            types: Some(super::file_type::FileTypes {
                config: &scoped,
                path: target,
                gate: None,
            }),
            project: None,
            linked: Some(Err("linked-source rules run only in the CLI")),
            workers: None,
            file_sets: None,
            left_out: &left_out,
            unread_is_reported: false,
        },
        HostServices {
            extractors: Some(&extractors),
            ..HostServices::default()
        },
        &crate::cancellation::Cancellation::default(),
    ))?;
    report = report.combine(super::run_results::RunReport::not_run(
        "<input>",
        plugin_rules,
        "worker rules run only in the CLI",
    ));
    report.identify(file.path);
    report.record_skipped(file.path, skipped.into_iter().map(Into::into));
    report.apply_policy(&scoped.finding_policy(target)?);
    // As in `check`, a baseline that can't apply is a failure in the report,
    // not a lost run.
    if let Some(baseline) = baseline
        && let Err(message) = Baseline::from_json(baseline)
            .and_then(|baseline| apply_baseline(&mut report, &baseline))
    {
        report.fail(Failure::stage(
            super::run_results::FailureSubject::Baseline,
            message,
        ));
    }
    serde_json::to_string(&finish_report(report, None, generate)?)
        .map_err(|error| error.to_string())
}
