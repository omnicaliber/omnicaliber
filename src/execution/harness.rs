//! Author-facing rule-testing harness (ADR 0012). Drives a worker's `check`
//! through the real adapter and compares findings to a sidecar case table.
//! Language-agnostic by construction: it drives the process `check` seam, so one
//! harness tests a rule written in any worker language.
use crate::execution::fix;
use crate::execution::run_results::Diagnostic;
use crate::plugins::{Cancellation, Host};
use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// One expected finding: a stable rule id and a substring its span must cover.
/// Message text is never asserted; it may contain model-generated prose.
#[derive(Debug, Deserialize)]
pub struct Expectation {
    /// Qualified `plugin-id/rule-name` the finding must carry.
    pub finding: String,
    /// Substring the finding's original source excerpts must contain.
    pub substring: String,
}

/// A single case: one fixture and the complete set of findings it must yield.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Case {
    /// Human-readable case name for diagnostics.
    pub name: String,
    /// Fixture artifact path relative to the suite file; excludes `text`.
    #[serde(default)]
    pub fixture: Option<PathBuf>,
    /// Inline fixture text; requires `format` and excludes `fixture`.
    #[serde(default)]
    pub text: Option<String>,
    /// Suffix (no dot) selecting the adapter for inline `text`, e.g. `md`.
    #[serde(default)]
    pub format: Option<String>,
    /// Complete expected findings. An empty list asserts silence.
    #[serde(default)]
    pub expect: Vec<Expectation>,
    /// Expected source after applying the rule's fixes to a fixed point (ADR 0012).
    /// When set, the harness applies fixes (safe and unsafe), asserts the result
    /// equals this text, that it converged, and that no finding survives on it.
    #[serde(default)]
    pub fixed: Option<String>,
}

/// A rule's declared cases plus the configuration that enables it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Suite {
    /// Configuration enabling the rule under test, relative to the suite file.
    pub config: PathBuf,
    /// Qualified `plugin-id/rule-name` under test; restricts the run selection.
    pub rule: String,
    /// Declared cases; at least one must be a negative (silent) case.
    pub cases: Vec<Case>,
    /// Directory the suite loaded from; resolves `config` and each `fixture`.
    #[serde(skip)]
    root: PathBuf,
}

/// Outcome of one case: `failure` is `None` on success.
#[derive(Debug)]
pub struct CaseOutcome {
    /// The case name, echoed from the suite.
    pub name: String,
    /// A human-readable reason when the case failed, otherwise `None`.
    pub failure: Option<String>,
}

/// Outcome of a whole suite, one entry per case in declared order.
#[derive(Debug)]
pub struct SuiteOutcome {
    /// The rule under test.
    pub rule: String,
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

impl Suite {
    /// Load and validate a case suite from a JSON file.
    ///
    /// # Errors
    /// Returns an error for unreadable or invalid JSON, a suite with no negative
    /// (silent) case, or a case that sets both or neither of `fixture`/`text` or
    /// inline `text` without a `format`.
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = fs::read_to_string(path)
            .map_err(|e| format!("cannot read case file {}: {e}", path.display()))?;
        let mut suite: Self = serde_json::from_str(&text)
            .map_err(|e| format!("invalid case file {}: {e}", path.display()))?;
        suite.root = path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        suite.validate()?;
        Ok(suite)
    }

    fn validate(&self) -> Result<(), String> {
        if self.rule.is_empty() {
            return Err("case suite must name a rule".into());
        }
        if self.cases.is_empty() {
            return Err("case suite must declare at least one case".into());
        }
        if !self.cases.iter().any(|case| case.expect.is_empty()) {
            return Err(format!(
                "rule {} must declare at least one negative (silent) case",
                self.rule
            ));
        }
        for case in &self.cases {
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
                // A fixture's adapter is chosen by its extension, so `format` is
                // meaningless beside one; reject it rather than ignore it.
                (Some(_), None) if case.format.is_some() => {
                    return Err(format!(
                        "case {:?} sets format, which applies to inline text, not a fixture",
                        case.name
                    ));
                }
                (None, Some(_)) => match &case.format {
                    None => {
                        return Err(format!(
                            "case {:?} inline text requires a format",
                            case.name
                        ));
                    }
                    // The format becomes a temp-file suffix; keep it a bare suffix
                    // so it cannot escape the temp directory.
                    Some(format) if !is_suffix(format) => {
                        return Err(format!(
                            "case {:?} has an invalid format {format:?}; use a bare suffix like \"md\"",
                            case.name
                        ));
                    }
                    Some(_) => {}
                },
                _ => {}
            }
        }
        Ok(())
    }

    /// Run every case against a freshly loaded host and report per-case outcomes.
    ///
    /// # Errors
    /// Returns an error if the suite's configuration cannot be loaded. Per-case
    /// failures are carried in the returned outcome, not raised here.
    pub async fn run(
        &self,
        registry: &crate::rule_definition::Registry,
        urls: Option<std::sync::Arc<crate::url_fetch::UrlRetrieval>>,
        cancellation: &Cancellation,
    ) -> Result<SuiteOutcome, String> {
        let host = Host::load(registry, &self.root.join(&self.config))?;
        let host = match urls {
            Some(urls) => host.with_url_retrieval(urls),
            None => host,
        };
        let selected = [self.rule.clone()];
        let mut cases = Vec::with_capacity(self.cases.len());
        for case in &self.cases {
            let failure = self
                .run_case(&host, case, &selected, cancellation)
                .await
                .err();
            cases.push(CaseOutcome {
                name: case.name.clone(),
                failure,
            });
        }
        Ok(SuiteOutcome {
            rule: self.rule.clone(),
            cases,
        })
    }

    async fn run_case(
        &self,
        host: &Host,
        case: &Case,
        selected: &[String],
        cancellation: &Cancellation,
    ) -> Result<(), String> {
        let fixture = self.materialize(case)?;
        let report = host
            .run(
                std::slice::from_ref(&fixture.path),
                selected,
                false,
                cancellation,
            )
            .await?;
        let artifact = report
            .artifacts()
            .first()
            .ok_or("the run produced no artifact")?;
        if !artifact.failures().is_empty() {
            let detail = artifact
                .failures()
                .iter()
                .map(|failure| format!("{}: {}", failure.subject, failure.message))
                .collect::<Vec<_>>()
                .join("; ");
            return Err(format!("fixture failed: {detail}"));
        }
        compare(&case.expect, artifact.findings())?;
        if let Some(expected) = &case.fixed {
            self.assert_fixed(host, &fixture.path, selected, expected, cancellation)
                .await?;
        }
        Ok(())
    }

    /// Apply the rule's fixes to a fixed point and assert the result matches the
    /// case's `fixed` text, converged, and left no surviving finding (ADR 0012).
    /// Fixes are applied at the unsafe tier so a rule's declared fixes are tested
    /// regardless of their safety label; the fixture file is never written.
    async fn assert_fixed(
        &self,
        host: &Host,
        fixture: &Path,
        selected: &[String],
        expected: &str,
        cancellation: &Cancellation,
    ) -> Result<(), String> {
        let outcome = host
            .fix(fixture, selected, fix::Tier::Unsafe, cancellation)
            .await?;
        if outcome.fixed != *expected {
            return Err(format!(
                "fixed output mismatch:\n--- expected\n{expected}\n--- actual\n{}",
                outcome.fixed
            ));
        }
        if !matches!(outcome.stop, fix::Stop::Converged) {
            return Err(format!(
                "fixes did not converge: stopped as {:?}",
                outcome.stop
            ));
        }
        let remaining: usize = outcome
            .report
            .artifacts()
            .iter()
            .map(|artifact| artifact.findings().len())
            .sum();
        if remaining > 0 {
            return Err(format!("{remaining} finding(s) remain after fixing"));
        }
        Ok(())
    }

    fn materialize(&self, case: &Case) -> Result<Materialized, String> {
        if let Some(relative) = &case.fixture {
            return Ok(Materialized {
                path: self.root.join(relative),
                _temp: None,
            });
        }
        let text = case.text.as_ref().ok_or("case has no fixture or text")?;
        let format = case
            .format
            .as_ref()
            .ok_or("inline text requires a format")?;
        let temp = TempDir::new()?;
        let path = temp.0.join(format!("inline.{format}"));
        fs::write(&path, text).map_err(|e| format!("cannot write inline fixture: {e}"))?;
        Ok(Materialized {
            path,
            _temp: Some(temp),
        })
    }
}

/// A fixture on disk, with an optional temp directory that outlives the run.
struct Materialized {
    path: PathBuf,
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
fn compare(expected: &[Expectation], actual: &[Diagnostic]) -> Result<(), String> {
    let mut remaining: Vec<&Diagnostic> = actual.iter().collect();
    super::order_findings(&mut remaining);
    let mut missing = Vec::new();
    for want in expected {
        if let Some(index) = remaining
            .iter()
            .position(|finding| finding_matches(finding, want))
        {
            remaining.remove(index);
        } else {
            missing.push(format!("{} ~ {:?}", want.finding, want.substring));
        }
    }
    if missing.is_empty() && remaining.is_empty() {
        return Ok(());
    }
    let mut parts = Vec::new();
    if !missing.is_empty() {
        parts.push(format!("missing [{}]", missing.join(", ")));
    }
    if !remaining.is_empty() {
        let extra = remaining
            .iter()
            .map(|finding| format!("{} ~ {:?}", finding.rule_id, excerpt(finding)))
            .collect::<Vec<_>>()
            .join(", ");
        parts.push(format!("unexpected [{extra}]"));
    }
    Err(parts.join("; "))
}

fn is_suffix(format: &str) -> bool {
    !format.is_empty() && format.chars().all(|c| c.is_ascii_alphanumeric())
}

fn finding_matches(finding: &Diagnostic, want: &Expectation) -> bool {
    finding.rule_id.as_str() == want.finding && excerpt(finding).contains(&want.substring)
}

/// The finding's original source evidence, joining fragments split across markup.
fn excerpt(finding: &Diagnostic) -> String {
    finding
        .fragments()
        .iter()
        .map(|fragment| fragment.excerpt.as_str())
        .collect()
}
