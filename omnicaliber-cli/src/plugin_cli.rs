//! CLI host for explicitly configured worker extensions.
mod watch;
use omnicaliber_core::execution::fix;
use omnicaliber_core::execution::harness::Suite;
use omnicaliber_core::plugins::{Cancellation, Host};
use std::{io::Write, path::PathBuf};

#[derive(clap::Subcommand)]
pub(crate) enum Command {
    /// Generate budgeted model suggestions for review without changing source files.
    Suggest(crate::suggest::Options),
    /// Review additions and removals between two baseline files.
    BaselineDiff(crate::baseline_diff::Options),
    /// Run repository-local rule, adapter, and reporter workers.
    Plugins(Options),
    /// Serve a local stdio MCP server exposing read-only lint tools to AI agents.
    Mcp(crate::mcp::Options),
    /// Report the effective ruleset for files or globs, for agents (ADR 0024).
    Describe(crate::describe_cli::Options),
    /// Serve a local stdio LSP server for in-editor diagnostics (ADR 0027).
    Server(crate::lsp::Options),
}
#[derive(clap::Args)]
#[allow(clippy::struct_excessive_bools, reason = "independent CLI flags")]
pub(crate) struct Options {
    /// Rebuild all declared inputs on changes; uses native report rendering.
    #[arg(long, conflicts_with_all = ["inspect", "plan", "test", "fix", "fix_dry_run", "baseline", "write_baseline", "accounting_report"])]
    watch: bool,
    /// Idle refresh interval for provider changes without filesystem events.
    #[arg(long, requires = "watch", default_value = "30", value_parser = clap::value_parser!(u64).range(1..=86400))]
    watch_refresh_seconds: u64,
    /// Price assumptions and optional shared spending limit for model calls.
    #[arg(long)]
    budget: Option<PathBuf>,
    /// Write host-managed model attempts, usage, and reuse as JSON.
    #[arg(long, requires = "budget", conflicts_with_all = ["plan", "inspect", "test"])]
    accounting_report: Option<PathBuf>,
    /// Display findings at or above this severity; does not change the gate or baseline.
    #[arg(long, value_parser = ["info", "warning", "error"], default_value = "info")]
    min_severity: String,
    /// Hide finding details while retaining failures and the gate summary.
    #[arg(long)]
    quiet: bool,
    /// Compare findings against an explicitly supplied baseline.
    #[arg(long, conflicts_with_all = ["write_baseline", "plan", "inspect", "test"])]
    baseline: Option<PathBuf>,
    /// Record all findings after a complete run.
    #[arg(long, conflicts_with_all = ["baseline", "plan", "inspect", "test", "fix_dry_run"])]
    write_baseline: Option<PathBuf>,
    /// Render the captured run as text, JSON, or SARIF.
    #[arg(long, value_enum, default_value_t = crate::output_format::OutputFormat::Text)]
    output_format: crate::output_format::OutputFormat,
    /// Show execution attribution for visible findings.
    #[arg(long)]
    verbose: bool,

    /// Explicit version-1 plugin policy (JSON). A suite carries its own in `--test`.
    #[arg(long, required_unless_present = "test")]
    config: Option<PathBuf>,
    /// Inspect versions, effective options, and applicability without executing code.
    #[arg(long)]
    inspect: bool,
    /// Resolve rules for the live-page host without launching a browser or workers.
    #[arg(long, conflicts_with_all = ["inspect", "plan", "test", "watch", "fix", "fix_dry_run", "baseline", "write_baseline", "accounting_report"])]
    browser_plan: bool,
    /// Return planned coverage without reading inputs or evaluating checks.
    #[arg(long, conflicts_with = "inspect")]
    plan: bool,
    /// Run author rule-test suites; FILES are case files, not artifacts (ADR 0012).
    #[arg(long, conflicts_with_all = ["inspect", "plan", "config"])]
    test: bool,
    /// Apply safe fixes in place and re-check, rewriting changed files (ADR 0019).
    #[arg(long, conflicts_with_all = ["inspect", "plan", "test"])]
    fix: bool,
    /// Compute fixes and print a diff without writing any file.
    #[arg(long, conflicts_with_all = ["inspect", "plan", "test", "fix"])]
    fix_dry_run: bool,
    /// Also apply unsafe-tier fixes; requires --fix or --fix-dry-run.
    #[arg(long, conflicts_with = "watch")]
    unsafe_fixes: bool,
    /// Select a subset of explicitly enabled plugin rules.
    #[arg(long = "rule", value_delimiter = ',')]
    selected: Vec<String>,
    /// Use text output even when the policy selects a plugin reporter.
    #[arg(long)]
    text: bool,
    /// Artifact paths; custom suffixes require a configured adapter.
    #[arg(required_unless_present = "inspect")]
    files: Vec<PathBuf>,
}
fn inspect_policy(options: &Options, host: &Host) -> Result<bool, String> {
    let inspection = if options.browser_plan {
        if options.files.len() != 1 {
            return Err("--browser-plan requires one capture HTML path".into());
        }
        host.browser_plan(&options.files[0], &options.selected)?
    } else if options.inspect {
        host.inspect(&options.files, &options.selected)?
    } else {
        return Ok(false);
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&inspection).map_err(|e| e.to_string())?
    );
    Ok(true)
}

pub(crate) async fn run(
    options: Options,
    urls: std::sync::Arc<omnicaliber_core::url_fetch::UrlRetrieval>,
) -> Result<u8, String> {
    if options.watch {
        return watch::run(&options, urls).await;
    }
    if options.test {
        return run_tests(&options.files, urls).await;
    }
    if options.unsafe_fixes && !(options.fix || options.fix_dry_run) {
        return Err("--unsafe-fixes requires --fix or --fix-dry-run".into());
    }
    if (options.fix || options.fix_dry_run) && options.output_format.is_aggregate() {
        return Err("fix output requires text format".into());
    }
    if let Some(target) = &options.write_baseline {
        let target = crate::baseline::file_key(target)?;
        for path in &options.files {
            if crate::baseline::file_key(path)? == target {
                return Err("baseline output must not overwrite an input".into());
            }
        }
    }
    let baseline = options
        .baseline
        .as_deref()
        .map(crate::baseline::read)
        .transpose()?;
    if options.baseline.is_some() || options.write_baseline.is_some() {
        for path in &options.files {
            crate::baseline::file_key(path)?;
        }
    }
    let config = options
        .config
        .as_ref()
        .ok_or("--config is required unless --test is given")?;
    let mut host = Host::load(&crate::composition::registry()?, config)?.with_url_retrieval(urls);
    if inspect_policy(&options, &host)? {
        return Ok(0);
    }
    let mut account = None;
    if !options.plan && host.needs_models(&options.files, &options.selected)? {
        let budget = options
            .budget
            .as_deref()
            .ok_or("selected model checks require --budget with price assumptions")?;
        let (provider, shared) = crate::build_budget_provider(
            &std::env::current_dir().map_err(|e| e.to_string())?,
            budget,
        )
        .await?;
        host = host.with_models(omnicaliber_core::execution::model_calls::ModelService::new(
            provider,
        )?);
        account = Some(shared);
    }
    let mut report = if options.fix || options.fix_dry_run {
        run_fix(&options, &host).await?
    } else {
        let cancellation = Cancellation::default();
        let execution = host.run(
            &options.files,
            &options.selected,
            options.plan,
            &cancellation,
        );
        tokio::pin!(execution);
        tokio::select! {
            report = &mut execution => report?,
            signal = tokio::signal::ctrl_c() => {
                signal.map_err(|error| format!("cannot listen for cancellation: {error}"))?;
                cancellation.cancel();
                execution.await?
            }
        }
    };
    if options.baseline.is_some() || options.write_baseline.is_some() {
        report.map_paths(|path| crate::baseline::file_key(std::path::Path::new(path)))?;
    }
    if let Some(baseline) = baseline {
        omnicaliber_core::execution::sdk::apply_baseline(&mut report, &baseline)?;
    }
    let mut baseline_error = None;
    if let Some(path) = &options.write_baseline {
        match omnicaliber_core::finding_management::baseline::Baseline::from_report(&report) {
            Ok(baseline) => baseline_error = crate::baseline::write(&baseline, path).err(),
            Err(error) => baseline_error = Some(error),
        }
    }
    write_account(options.accounting_report.as_deref(), account.as_ref())?;
    render(&options, &host, report, baseline_error).await
}

async fn render(
    options: &Options,
    host: &Host,
    report: omnicaliber_core::execution::run_results::RunReport,
    baseline_error: Option<String>,
) -> Result<u8, String> {
    let minimum = match options.min_severity.as_str() {
        "warning" => omnicaliber_core::severity::Severity::Warning,
        "error" => omnicaliber_core::severity::Severity::Error,
        _ => omnicaliber_core::severity::Severity::Info,
    };
    let filter = omnicaliber_core::reporting::FindingFilter {
        minimum,
        quiet: options.quiet,
        ..Default::default()
    };
    if options.output_format.is_aggregate() {
        crate::output_format::write_run(
            options.output_format,
            &mut std::io::stdout().lock(),
            &report,
            filter,
        )
        .map_err(|error| error.to_string())?;
        if let Some(error) = baseline_error {
            return Err(error);
        }
        return Ok(if options.write_baseline.is_some() {
            0
        } else {
            report.exit_code()
        });
    }
    // Cancellation of checks still leaves one opportunity to render their results.
    // A new Ctrl-C during reporting cancels that worker and falls back to text.
    let projected = filter.project(&report).map_err(|error| error.to_string())?;
    let rendered = if options.text {
        Ok(None)
    } else {
        tokio::select! {
            rendered = host.render(&projected) => rendered,
            signal = tokio::signal::ctrl_c() => {
                signal.map_err(|e| format!("cannot listen for cancellation: {e}"))?;
                Err("reporter cancelled".into())
            }
        }
    };
    let mut output = std::io::stdout().lock();
    if options.verbose {
        crate::output_format::write_producers(&mut output, &report, filter)
            .map_err(|e| e.to_string())?;
    }
    match rendered {
        Ok(Some(text)) => output
            .write_all(text.as_bytes())
            .map_err(|e| e.to_string())?,
        Ok(None) => omnicaliber_core::reporting::write_run(&mut output, &report, filter)
            .map_err(|e| e.to_string())?,
        Err(error) => {
            omnicaliber_core::reporting::write_run(&mut output, &report, filter)
                .map_err(|e| e.to_string())?;
            return Err(format!("reporter failed: {error}"));
        }
    }
    if let Some(error) = baseline_error {
        return Err(error);
    }
    Ok(if options.write_baseline.is_some() {
        0
    } else {
        report.exit_code()
    })
}
/// Apply worker-declared fixes to each file at the requested tier (ADR 0019).
/// `--fix` rewrites changed files in place; `--fix-dry-run` prints a diff and
/// writes nothing. Exits 1 when any finding survives after fixing, 0 otherwise;
/// a fixed finding does not fail the run.
async fn run_fix(
    options: &Options,
    host: &Host,
) -> Result<omnicaliber_core::execution::run_results::RunReport, String> {
    if options.files.is_empty() {
        return Err("fix requires at least one artifact path".into());
    }
    let tier = if options.unsafe_fixes {
        fix::Tier::Unsafe
    } else {
        fix::Tier::Safe
    };
    let cancellation = Cancellation::default();
    let mut output = std::io::stdout().lock();
    let mut artifacts = Vec::new();
    host.inspect(&options.files, &options.selected)?;
    for path in &options.files {
        let snapshot = crate::fix_writeback::Snapshot::capture(path);
        let execution = host.fix(path, &options.selected, tier, &cancellation);
        tokio::pin!(execution);
        let result = tokio::select! {
            result = &mut execution => result,
            signal = tokio::signal::ctrl_c() => {
                signal.map_err(|error| format!("cannot listen for cancellation: {error}"))?;
                cancellation.cancel();
                execution.await
            }
        };
        let mut outcome = match result {
            Ok(outcome) => outcome,
            Err(message) => {
                let mut artifact =
                    omnicaliber_core::execution::run_results::ArtifactAccumulator::new(
                        path.display().to_string(),
                        "source-check-v1".into(),
                        host.selected_rules(path, &options.selected)?,
                    );
                artifact.fail(omnicaliber_core::execution::run_results::Failure {
                    extension: "input".into(),
                    message,
                });
                artifacts.push(artifact.finish());
                continue;
            }
        };
        let display = path.display();
        if outcome.changed() && outcome.report.failures().is_empty() {
            if options.fix_dry_run {
                write!(
                    output,
                    "{}",
                    unified_diff(&display.to_string(), &outcome.original, &outcome.fixed)
                )
                .map_err(|e| e.to_string())?;
            } else {
                if let Err(error) = snapshot.and_then(|snapshot| {
                    snapshot.write(&outcome.path, &outcome.original, &outcome.fixed)
                }) {
                    outcome.report = outcome.report.with_failure(
                        omnicaliber_core::execution::run_results::Failure {
                            extension: "output".into(),
                            message: error,
                        },
                    );
                    artifacts.push(outcome.report);
                    continue;
                }
                let passes = outcome.passes;
                let plural = if passes == 1 { "" } else { "es" };
                writeln!(output, "fixed {display} ({passes} pass{plural})")
                    .map_err(|e| e.to_string())?;
            }
        }
        artifacts.push(outcome.report);
    }
    Ok(omnicaliber_core::execution::run_results::RunReport::new(
        artifacts, false,
    ))
}

/// A compact unified-style diff of a single fixed file, trimming the common
/// leading and trailing lines so only the changed region is shown. Lines are
/// split inclusive of their newline so a change confined to the trailing newline
/// still produces a visible hunk rather than an empty one. Shared with the
/// built-in `check` surface's `--fix-dry-run` so both print the same diff.
pub(crate) fn unified_diff(path: &str, old: &str, new: &str) -> String {
    use std::fmt::Write as _;
    let before: Vec<&str> = old.split_inclusive('\n').collect();
    let after: Vec<&str> = new.split_inclusive('\n').collect();
    let mut prefix = 0;
    while prefix < before.len() && prefix < after.len() && before[prefix] == after[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < before.len() - prefix
        && suffix < after.len() - prefix
        && before[before.len() - 1 - suffix] == after[after.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let mut diff = String::new();
    let _ = writeln!(diff, "--- a/{path}");
    let _ = writeln!(diff, "+++ b/{path}");
    let _ = writeln!(
        diff,
        "@@ -{},{} +{},{} @@",
        prefix + 1,
        before.len() - prefix - suffix,
        prefix + 1,
        after.len() - prefix - suffix,
    );
    // Each segment carries its own newline; a final segment without one (no
    // trailing newline in the file) gets one added so the prefix stays readable.
    let mut emit = |sign: char, line: &str| {
        if line.ends_with('\n') {
            let _ = write!(diff, "{sign}{line}");
        } else {
            let _ = writeln!(diff, "{sign}{line}");
        }
    };
    for line in &before[prefix..before.len() - suffix] {
        emit('-', line);
    }
    for line in &after[prefix..after.len() - suffix] {
        emit('+', line);
    }
    diff
}

/// Run each case suite and print per-case results; exits 1 when any case fails.
async fn run_tests(
    files: &[PathBuf],
    urls: std::sync::Arc<omnicaliber_core::url_fetch::UrlRetrieval>,
) -> Result<u8, String> {
    if files.is_empty() {
        return Err("--test requires at least one case file".into());
    }
    let cancellation = Cancellation::default();
    let mut output = std::io::stdout().lock();
    let mut failed = false;
    for file in files {
        let suite = Suite::load(file)?;
        let outcome = suite
            .run(
                &crate::composition::registry()?,
                Some(urls.clone()),
                &cancellation,
            )
            .await?;
        for case in &outcome.cases {
            let status = if case.failure.is_none() { "ok" } else { "FAIL" };
            writeln!(output, "{status} {} :: {}", outcome.rule, case.name)
                .map_err(|e| e.to_string())?;
            if let Some(reason) = &case.failure {
                writeln!(output, "    {reason}").map_err(|e| e.to_string())?;
                failed = true;
            }
        }
    }
    Ok(u8::from(failed))
}

fn write_account(
    path: Option<&std::path::Path>,
    account: Option<&omnicaliber_core::accounting::Account>,
) -> Result<(), String> {
    if let Some(path) = path {
        let value = account
            .map(omnicaliber_core::accounting::Account::report)
            .transpose()?;
        std::fs::write(
            path,
            serde_json::to_vec_pretty(&value).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::unified_diff;

    #[test]
    fn diff_shows_a_trailing_newline_only_change() {
        // A fix that only removes the trailing newline still produces a visible
        // hunk rather than an empty one.
        let diff = unified_diff("f.md", "text\n", "text");
        assert!(diff.contains("-text\n"), "{diff}");
        assert!(diff.contains("+text\n"), "{diff}");
    }

    #[test]
    fn diff_trims_common_context_to_the_changed_line() {
        let diff = unified_diff("f.md", "keep\nutilise\nkeep\n", "keep\nuse\nkeep\n");
        assert!(diff.contains("-utilise\n"), "{diff}");
        assert!(diff.contains("+use\n"), "{diff}");
        assert!(
            !diff.contains("keep\nkeep"),
            "common lines should not repeat: {diff}"
        );
    }

    #[test]
    fn diff_handles_full_deletion_without_panicking() {
        let diff = unified_diff("f.md", "gone\n", "");
        assert!(diff.contains("-gone\n"), "{diff}");
    }
}
