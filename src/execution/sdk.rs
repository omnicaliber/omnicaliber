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
    check_id: Option<String>,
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
    if baseline.is_some() && generate {
        return Err("baseline matching and generation are mutually exclusive".into());
    }
    let request: CapturedRun = serde_json::from_str(request).map_err(|error| error.to_string())?;
    if request.path.is_empty() {
        return Err("an artifact path is required".into());
    }
    let mut seen = BTreeSet::new();
    let snapshot = Snapshot::new(request.source.as_bytes());
    let mut artifact = ArtifactAccumulator::new(
        request.path.clone(),
        request.semantics,
        request
            .checks
            .iter()
            .map(|check| check.id.clone())
            .collect(),
    );
    if let Some(revision) = request.revision {
        artifact.capture_revision(revision);
    }
    artifact.capture_snapshot(snapshot.clone());
    let mut inputs = BTreeMap::new();
    for check in request.checks {
        if crate::rule_id::RuleId::new(check.id.clone()).is_err() || !seen.insert(check.id.clone())
        {
            return Err(format!(
                "invalid or duplicate qualified rule identity {}",
                check.id
            ));
        }
        inputs.insert(
            check.id.clone(),
            BTreeMap::from([(
                "primary".into(),
                InputSource {
                    evaluation: None,
                    source: "primary".into(),
                    path: request.path.clone(),
                    snapshot: Some(snapshot.clone()),
                    error: None,
                },
            )]),
        );
        let failures = check.failures.into_iter().map(Err);
        let findings = check.findings.into_iter().map(|finding| {
            serde_json::from_value(finding)
                .map_err(|error| error.to_string())
                .and_then(|finding| capture(&request.source, &check.id, finding))
        });
        artifact.record(&check.id, failures.chain(findings));
    }
    artifact.set_dependencies(artifact.semantics().into(), inputs, Vec::new());
    let report = super::run_results::RunReport::new(vec![artifact.finish()], false);
    let result = finish_report(report, baseline, generate)?;
    serde_json::to_string(&result).map_err(|error| error.to_string())
}

/// Finalize SDK results with the configured built-in definitions in baseline identity.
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
    let semantics = object
        .get("semantics")
        .cloned()
        .unwrap_or_else(|| serde_json::Value::String(default_semantics()));
    let semantics = semantics.as_str().ok_or("semantics must be a string")?;
    let contract = serde_json::json!([semantics, super::evaluation_identity(&rules)]).to_string();
    object.insert(
        "semantics".into(),
        serde_json::Value::String(format!(
            "sdk-definitions-v1:{}",
            Snapshot::new(contract.as_bytes()).digest()
        )),
    );
    let request = serde_json::to_string(&envelope).map_err(|error| error.to_string())?;
    finish_json(&request, baseline, generate)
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
        if self.baseline_error.is_some() {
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

fn capture(source: &str, id: &str, finding: SourceFinding) -> Result<Diagnostic, String> {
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
        .map(|span| super::capture::fragment(source, span))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Diagnostic {
        producer: super::run_results::Producer::Sdk,
        rule_id: id.into(),
        check_id: finding.check_id,
        message: finding.message,
        severity: finding.severity.unwrap_or(Severity::Error),
        confidence: finding.confidence,
        accepted: false,
        low_confidence: false,
        origin: None,
        fragments,
        related: Vec::new(),
        frequency,
        fix: finding.fix,
    })
}
