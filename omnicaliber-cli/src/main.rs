//! Command-line runner for text documents and raster images.
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
    sync::Arc,
};

use clap::Parser;
#[cfg(test)]
use omnicaliber_core::Severity;
use omnicaliber_core::reporting::{escape_line, escape_lines};

mod composition;
mod config_file;
mod costs;
mod remote_cache;
mod worktree_cache;
use config_file::{Loaded, read_config_from};

#[cfg(test)]
#[path = "../../tests/common/mod.rs"]
mod test_common;

mod baseline;
mod baseline_diff;
mod dependencies;
mod describe_cli;
mod discovery;
mod file_sets;
mod fix_writeback;
mod image_extraction;
mod incoming;
mod inputs;
mod lsp;
mod mcp;
mod model_services;
mod output_args;
mod output_format;
mod packs;
mod plugin_cli;
#[cfg(test)]
mod project_checks;
mod project_tests;
mod rule_coverage;
mod run_diff;
mod sandbox;
mod server_context;
mod signals;
mod suggest;
mod unmatched_overrides;
mod url_progress;
mod watch;
use omnicaliber_core::cancellation::Cancellation;
use omnicaliber_core::execution::run::{
    PlanRequest, Reject, Reuse, Run, RunOutcome, RunPlan, RunSettings, git_plan, read_log::ReadLog,
};
#[cfg(test)]
use omnicaliber_core::ocr::OcrBackend;
use output_format::OutputFormat;

#[cfg(test)]
mod policy_tests;
mod rendering;
use omnicaliber_core::finding_management::baseline::Baseline;

use omnicaliber_core::{
    config::{Config, Selected},
    execution::{
        fix,
        run_input::RunInput,
        run_results::{
            ArtifactReport, Condition, Failure, FileSetRecord, Notification, NotificationLevel,
            OutcomeStatus, RunReport, SelectionFailure,
        },
        views::skips_media,
    },
    formats::Format,
    plugins::Host,
    reporting::FindingFilter,
    rule_services::{RuleService, RuleServices},
    rules::catalog::Analysis,
    texts::Texts,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
enum DiscoveryWarning {
    /// Any symlink skipped during directory or glob discovery, even if another path reaches its target.
    SkippedSymlink,
    /// An override pattern matches no eligible project path. With overrides, a focused check
    /// also walks the configuration directory. This can take time and report errors outside
    /// the requested files. --verbose shows the path count. The walk adds no lint or fix
    /// targets. Conflicts with --watch.
    UnmatchedOverride,
    /// A name-sets comparison names a missing file. Check paths even outside
    /// the selected inputs. Conflicts with --watch.
    MissingComparisonFile,
    /// Audit files and require every declared name-sets comparison to run,
    /// even with exclusions, disabled overrides or --rule. Conflicts with --watch.
    UnstartedComparison,
    /// Fail if a rule skips every input or no file-set member triggers it.
    /// Use on the repository root. Conflicts with --watch and --plan.
    IneligibleRule,
}

#[derive(Clone, Copy, Debug, clap::ValueEnum)]
enum Selection {
    /// Fail if any path disables or omits a requested rule (default).
    Strict,
    /// Report those paths as skips. Exit 2 if any rule has no eligible input.
    Configured,
}

/// Check documents, data, images, and audio with the configured rules.
#[derive(Parser)]
#[command(
    after_help = "Without --config, reads the nearest omnicaliber.json or omnicaliber.json5 in the current
directory or a parent, up to the root of the Git work tree. If one directory has both,
use --config to choose one.
Otherwise runs omnicaliber/front-matter-truncated-value, omnicaliber/no-em-dash,
omnicaliber/suppression-reason, and omnicaliber/unused-suppression. Frequency checking requires a configured limit.
A configuration can enable plugin rules, adapters, extractors, and a reporter. Each
runs a program that the configuration names, with your permissions and environment.
Findings carry a severity (error, warning, info); only error-severity findings
fail the run. Set a rule's severity in configuration to change what blocks.
Exit codes: 0 no error-severity findings, 1 error-severity findings, 2 input/configuration errors."
)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent CLI flags, not a state machine"
)]
struct Arguments {
    /// Reject command plugins, auxiliary sources and configured executable paths.
    #[arg(long)]
    sandbox_only: bool,
    /// Substitute one unsigned build for this invocation only.
    #[arg(long, value_name = "ID=manifest.json")]
    plugin_override: Option<String>,
    #[arg(skip)]
    installation: Option<sandbox::Installation>,
    #[arg(skip)]
    local_test: bool,
    #[arg(skip)]
    preview: Option<Config>,
    #[arg(skip)]
    adr_summary: Option<Box<packs::Summary>>,
    /// Read rule configuration from a JSON or JSON5 file.
    #[arg(long, value_name = "FILE.json")]
    config: Option<PathBuf>,
    /// Read JSON5 prices. Checks summarize requests and cost on stderr even with --quiet.
    #[arg(long, value_name = "FILE.json5")]
    budget: Option<PathBuf>,
    /// Estimate full base cost without host model calls. Warn over cap. Runs configured workers.
    /// Conflicts with --baseline, --write-baseline, --accounting-report.
    #[arg(long, requires = "budget", conflicts_with_all = ["baseline", "write_baseline", "accounting_report"])]
    plan: bool,
    /// Print compact base totals, price gaps and conditional stages. Omit --summary for the ledger.
    #[arg(long, requires = "plan")]
    summary: bool,
    /// Verify remote access and print JSON without checking files or calling providers.
    /// Conflicts with --plan, --cache-only, --watch, --files-from, --accounting-report.
    #[arg(long, value_parser = ["reader","publisher"], conflicts_with_all = ["plan","cache_only","enabled","files","files_from","accounting_report"])]
    cache_access: Option<String>,
    /// Reject local cache overrides and bypasses before provider work.
    /// Conflicts with --plan, --watch.
    #[arg(long, conflicts_with_all = ["plan","enabled"])]
    require_remote: bool,
    /// Look up remote decisions without provider requests. Save misses in the accounting report.
    /// Conflicts with --plan, --watch, --fix, --fix-dry-run, --write-baseline, --save-run, --decision-trace, --cache-diagnostics.
    #[arg(long, requires = "accounting_report", conflicts_with_all = ["plan","enabled","fix","fix_dry_run","write_baseline","save_run","study"])]
    cache_only: bool,
    #[arg(skip)]
    pending_accounting: remote_cache::Pending,
    /// With --plan, estimate savings from reusing files unchanged since this Git commit.
    #[arg(long, requires = "plan", value_name = "REF")]
    estimate_reuse_from: Option<String>,
    /// Report `omnicaliber-sync` blocks that changed since the merge-base of
    /// HEAD and this Git revision while their targets didn't (co-change).
    #[arg(long, value_name = "REF", value_parser = clap::builder::NonEmptyStringValueParser::new())]
    base: Option<String>,
    /// Also save the full JSON ledger on partial or complete runs. Requires --budget.
    /// Use a separate path from inputs and other outputs. The parent directory must exist.
    #[arg(long, requires = "budget", value_name = "FILE.json")]
    accounting_report: Option<PathBuf>,
    #[command(flatten)]
    host: HostArguments,
    /// Require these rules on every path by default. Repeat or separate IDs with commas.
    #[arg(long = "rule", value_name = "ID", value_delimiter = ',', value_parser = clap::builder::NonEmptyStringValueParser::new())]
    selected: Vec<String>,
    /// Choose how --rule handles disabled or unconfigured rules.
    #[arg(long, requires = "selected", value_enum, default_value_t = Selection::Strict)]
    selection: Selection,
    /// Load projects declared in this JSON file as the inventory for
    /// project-relationship rules, such as omnicaliber/references-exist.
    #[arg(long, value_name = "FILE.json")]
    project: Option<PathBuf>,
    /// Also report findings below their rule's confidence threshold. These are
    /// shown for review only and never affect the exit status.
    #[arg(long)]
    show_low_confidence: bool,
    #[command(flatten)]
    output: output_args::OutputArguments,
    /// Apply safe fixes in place and re-check, rewriting changed files.
    #[arg(long)]
    fix: bool,
    /// Compute fixes and print a unified diff without writing any file.
    /// Conflicts with --fix.
    #[arg(long, conflicts_with = "fix")]
    fix_dry_run: bool,
    /// Also apply unsafe-tier fixes; requires --fix or --fix-dry-run.
    #[arg(long)]
    unsafe_fixes: bool,
    /// Report only findings absent from this baseline.
    /// Conflicts with --write-baseline.
    #[arg(long, value_name = "FILE.json", conflicts_with = "write_baseline")]
    baseline: Option<PathBuf>,
    /// Record current unsuppressed findings and exit successfully if all files were checked.
    #[arg(long, value_name = "FILE.json")]
    write_baseline: Option<PathBuf>,
    #[arg(long, value_name = "FORMAT", help = inputs::format_help())]
    format: Option<String>,
    /// Serialization of the findings: text, json, or sarif. The default is the
    /// configuration's `reporter`, or text without one. A view only: it never
    /// changes which rules run, the baseline, or the exit status.
    #[arg(long, value_enum)]
    output_format: Option<OutputFormat>,
    /// Save the unfiltered evaluation for run-diff alongside normal output.
    /// Conflicts with --watch, --plan.
    #[arg(long, value_name = "FILE", conflicts_with_all = ["enabled", "plan"])]
    save_run: Option<PathBuf>,
    #[command(flatten)]
    dependencies: dependencies::Options,
    /// List skipped rules and symlinks on stderr, even with --quiet.
    /// Checks hide routine rule skips by default. In text output, also
    /// show each finding's runner and full evidence as JSON.
    #[arg(long)]
    verbose: bool,
    /// Summarize rule coverage for this run on stderr or in the JSON report.
    /// Conflicts with --watch, --plan.
    #[arg(long, conflicts_with_all = ["enabled", "plan"])]
    rule_coverage: bool,
    /// Require a completed document check on every selected input. Repeat for more rules.
    /// Conflicts with --watch and --plan.
    #[arg(long, value_name="ID", value_delimiter=',', value_parser=rule_coverage::parse_rule, conflicts_with_all=["enabled","plan"])]
    require_complete: Vec<omnicaliber_core::rule_id::RuleId>,
    /// Require a positive minimum worker-reported total across this run. Repeat for more rules.
    /// Conflicts with --watch and --plan.
    #[arg(long, value_name="ID=COUNT", value_parser=rule_coverage::minimum, conflicts_with_all=["enabled","plan"])]
    min_worker_targets: Vec<rule_coverage::Minimum>,
    /// When expanding directory and glob inputs, do not read .gitignore or
    /// .ignore files. Symlinks and version-control directories are still skipped.
    #[arg(long)]
    no_ignore: bool,
    /// Apply the configuration's `exclude` to files named directly, too. Use it
    /// in hooks that pass changed files by name.
    #[arg(long)]
    force_exclude: bool,
    /// Expand a staged root configuration to the hook's project inputs.
    #[arg(long, hide = true)]
    pre_commit: bool,
    /// Exit 2 for this discovery warning. Repeat to select several.
    ///
    /// Discovery can skip a link before checks run, so the gate can stay clean.
    /// In JSON, check command.outcome for "failed" and keep findings from checked files. See
    /// <https://www.omnicaliber.com/reference/command-line/#read-a-json-report-in-ci>
    #[arg(long, value_enum, value_name = "WARNING")]
    error_on: Vec<DiscoveryWarning>,
    /// Maximum files checked in parallel; defaults to available CPUs, capped at 8.
    #[arg(long, value_parser = clap::value_parser!(u16).range(1..=256))]
    jobs: Option<u16>,
    /// Share cached views, decisions and network observations across trusted Git worktrees.
    /// Conflicts with --cache-dir, --plugin-override.
    #[arg(long, value_name = "LABEL", conflicts_with_all = ["cache_dir", "plugin_override"], group = "worker_storage")]
    worktree_cache: Option<String>,
    /// Allow document workers to cache values in this private host directory.
    /// Conflicts with --no-cache, --plugin-override.
    #[arg(long, group = "worker_storage", requires = "worker_cache_scope", conflicts_with_all = ["no_cache", "plugin_override"])]
    worker_cache: Option<PathBuf>,
    /// Identify the trust context for local worker data.
    /// Conflicts with --no-cache, --plugin-override.
    #[arg(long, conflicts_with_all = ["no_cache", "plugin_override"], value_parser = clap::builder::NonEmptyStringValueParser::new())]
    worker_cache_scope: Option<String>,
    /// Record pseudonymous cache lookups in a new file for offline replay.
    /// Conflicts with --no-cache, --plan, --watch.
    #[arg(long, value_name="FILE", requires="trace_salt", conflicts_with_all=["no_cache","plan","enabled"])]
    #[arg(group = "study")]
    decision_trace: Option<PathBuf>,
    /// Write private diagnostics for rule evaluations, views and decisions.
    /// Conflicts with --plan, --watch, --fix, --fix-dry-run, --decision-trace.
    #[arg(long,value_name="FILE",requires="trace_salt",conflicts_with_all=["plan","enabled","fix","fix_dry_run","decision_trace"])]
    #[arg(group = "study")]
    cache_diagnostics: Option<PathBuf>,
    #[arg(skip)]
    diagnostics: Option<omnicaliber_core::cache_diagnostics::Diagnostics>,
    #[arg(skip)]
    charges: omnicaliber_core::accounting::Charges,
    /// File containing 32 random bytes shared across the traces being compared.
    #[arg(long, value_name = "FILE", requires = "study")]
    trace_salt: Option<PathBuf>,
    #[command(flatten)]
    watch: WatchArguments,
    /// Read literal file paths, one per line, from FILE or - for stdin.
    /// Conflicts with --watch.
    #[arg(long, value_name = "FILE", conflicts_with_all = ["files", "enabled"])]
    files_from: Option<PathBuf>,
    /// Separate paths in --files-from with NUL bytes instead of newlines.
    /// Conflicts with --watch.
    #[arg(long, requires = "files_from", conflicts_with_all = ["files", "enabled"])]
    null: bool,
    /// Markdown, MDX, JSON, JSONL, CSV, YAML, HTML, SVG, EML, PDF, DOCX, PNG, JPEG, or audio (WAV, MP3, M4A, FLAC, OGG) files; use - to read stdin once.
    #[arg(value_name = "FILE", required_unless_present_any = ["files_from","cache_access"])]
    files: Vec<PathBuf>,
}

#[derive(clap::Args)]
struct HostArguments {
    /// Read credentials from this dotenv file instead of .env; MCP paths use --root.
    /// Conflicts with --no-env-file.
    #[arg(long, conflicts_with = "no_env_file")]
    env_file: Option<PathBuf>,
    /// Ignore dotenv files; read credentials only from the process environment.
    #[arg(long)]
    no_env_file: bool,
    #[command(flatten)]
    cache: CacheArguments,
}

/// Controls for persisted remote judgments and URL observations.
#[derive(Clone, clap::Args)]
struct NetworkArguments {
    /// Bypass view, decision and URL caching, including concurrent request coalescing.
    #[arg(long)]
    no_cache: bool,
    /// Cache directory, relative to the working directory or the MCP workspace root.
    #[arg(long, env = "OMNICALIBER_CACHE_DIR", value_name = "DIR")]
    cache_dir: Option<PathBuf>,
    #[arg(skip)]
    shared: Option<Arc<worktree_cache::Shared>>,
}

#[derive(Clone, clap::Args)]
struct CacheArguments {
    #[arg(skip)]
    remote: Option<remote_cache::Lookup>,
    #[command(flatten)]
    network: NetworkArguments,
    /// Maximum age of cached views and decisions in seconds, up to one year.
    #[arg(long, default_value_t = 1_209_600, value_parser = clap::value_parser!(u64).range(1..=31_536_000))]
    cache_ttl_seconds: u64,
    /// Change this value to invalidate views and decisions.
    #[arg(long, env = "OMNICALIBER_CACHE_NAMESPACE", default_value = "default", value_parser = clap::builder::NonEmptyStringValueParser::new())]
    cache_namespace: String,
}

/// Controls for the re-run-on-change watch loop.
#[derive(clap::Args)]
struct WatchArguments {
    /// Re-run the per-file checks whenever an input, the config, or a file that it names changes.
    /// Conflicts with --plan, --accounting-report, --estimate-reuse-from, --write-baseline.
    #[arg(long = "watch", conflicts_with_all = ["plan", "accounting_report", "estimate_reuse_from", "write_baseline"])]
    enabled: bool,
    /// Coalesce a burst of filesystem events for this many milliseconds before re-running.
    #[arg(long = "watch-debounce-ms", requires = "enabled", default_value_t = 250, value_parser = clap::value_parser!(u64).range(0..=60_000))]
    debounce_ms: u64,
    /// Poll for changes instead of using native events, for Docker binds or network drives.
    #[arg(long = "watch-poll", requires = "enabled")]
    poll: bool,
    /// Also re-run after this many idle seconds when a check can depend on files
    /// that the session can't watch: with plugin rules, with rules that read
    /// project inputs, or after a directory can't be watched.
    #[arg(long = "watch-refresh-seconds", requires = "enabled", default_value_t = 30, value_parser = clap::value_parser!(u64).range(1..=86_400))]
    refresh_seconds: u64,
}

fn preview_references(
    file: &std::path::Path,
    config: Option<&std::path::Path>,
    project: Option<PathBuf>,
) -> Result<u8, String> {
    use omnicaliber_core::{
        artifacts::text::{SourceSnapshot, TextSource},
        execution::{file_sets::file_references, run::reference_inputs::ReferenceInputs},
    };
    let cwd = std::env::current_dir().map_err(|error| error.to_string())?;
    let loaded = read_config_from(config, &cwd)?;
    if let Some(notice) = loaded.notice {
        eprintln!("{notice}");
    }
    let (host, _) = compile_policy(loaded.config, &loaded.root)?;
    let project = project
        .or_else(|| host.configuration().project_inputs())
        .ok_or("preview requires --project or a configured project")?;
    let source = SourceSnapshot::new(
        std::fs::read_to_string(file).map_err(|error| format!("{}: {error}", file.display()))?,
    );
    let inputs = ReferenceInputs::read(
        &project,
        host.configuration(),
        &ReadLog::default(),
        &Texts::default(),
    )?;
    let (references, errors) = file_references(&host, &inputs, &cwd.join(file), source.source())?;
    let mut matches = Vec::new();
    for item in references.matches {
        let start = usize::try_from(item.span.start).map_err(|error| error.to_string())?;
        let position = source.position(start).ok_or("invalid reference offset")?;
        let mut row = serde_json::to_value(item).map_err(|error| error.to_string())?;
        row["line"] = position.line.into();
        row["column"] = position.column.into();
        matches.push(row);
    }
    println!(
        "{}",
        serde_json::json!({"origin": references.origin, "matches": matches, "errors": errors})
    );
    Ok(if errors.is_empty() { 0 } else { 2 })
}

fn print_builtin_rules() -> Result<(), String> {
    for descriptor in composition::registry()?.definitions() {
        println!("{}", descriptor.metadata().id());
    }
    Ok(())
}

/// Human-readable label for a rule's required artifact analysis.
fn analysis_label(analysis: Analysis) -> &'static str {
    match analysis {
        Analysis::Headings => "headings",
        Analysis::EmailAddresses => "email addresses",
        Analysis::Prose => "prose",
        Analysis::MarkdownMetadata => "markdown front matter",
        Analysis::MarkdownStructure => "markdown block and inline structure",
        Analysis::Structured => "structured data",
        Analysis::Html => "HTML",
        Analysis::Email => "email",
        Analysis::Pdf => "PDF",
        Analysis::Svg => "SVG markup",
        Analysis::SvgPixels => "rendered SVG",
        Analysis::ImagePixels => "raster image",
        Analysis::ImageAlt => "website image occurrences",
        Analysis::LinkedSource => "source declarations and linked files",
        Analysis::SourceText => "file text as written",
    }
}

/// Print a rule's documentation. Unknown IDs fail so the CLI exits with status 2.
fn print_rule_explanation(id: &str) -> Result<(), String> {
    let registry = composition::registry()?;
    let descriptor = registry
        .get(id)
        .ok_or_else(|| {
            format!(
                "unknown rule: {id}; run `omnicaliber rule list` to see the built-in IDs, or `omnicaliber \
                 describe` to see the plugin rules that a configuration enables"
            )
        })?;
    let rule = descriptor.metadata();
    let origin = descriptor.provenance();
    let docs = rule.docs();
    let mut facts = format!(
        "{} severity, {}",
        rule.default_severity().id(),
        analysis_label(rule.analysis()),
    );
    if rule.locality() == omnicaliber_core::rules::Locality::Project {
        facts.push_str(", can depend on other files");
    }
    if !rule.services().is_empty() {
        facts = format!("{facts}, needs {}", rule.services());
    }
    println!("{}", rule.id());
    println!("{facts}");
    let selection = if rule.on_by_default {
        "on by default"
    } else {
        "opt-in"
    };
    println!("{} suite, {}, {selection}", origin.suite, origin.maturity());
    println!(
        "Maintainer: {}. Attribution: {}.",
        origin.maintainer, origin.attribution
    );
    println!();
    println!("What it does:\n  {}", docs.summary);
    println!();
    println!("Why it matters:\n  {}", docs.rationale);
    println!();
    println!("How to fix:\n  {}", docs.fix);
    if !docs.limitations.is_empty() {
        println!();
        println!("Limitations:");
        for limitation in docs.limitations {
            println!("  - {limitation}");
        }
    }
    Ok(())
}

async fn run(command: plugin_cli::Command) -> Result<u8, String> {
    use plugin_cli::{Command, PluginCommand, ReferenceCommand};
    if !matches!(
        command,
        Command::Check(_)
            | Command::Plugin(PluginCommand::Component(_))
            | Command::Describe(_)
            | Command::Rule(_)
    ) && sandbox::external_only()?
    {
        return Err("subcommand unavailable under sandbox-only policy".into());
    }
    match command {
        Command::Reference(ReferenceCommand::Preview {
            file,
            config,
            project,
        }) => preview_references(&file, config.as_deref(), project)
            .map_err(|error| escape_lines(&error)),
        Command::Test {
            suite,
            budget,
            case,
            list,
            verbose,
            fresh_trials,
            trial_json,
            plan,
            summary,
            ledger_json,
        } => Box::pin(project_tests::run(
            &suite,
            budget,
            case.as_deref(),
            list,
            verbose,
            project_tests::Options {
                fresh_trials,
                trial_json,
                plan: plan.then_some(if summary {
                    project_tests::Plan::Summary
                } else {
                    project_tests::Plan::Ledger
                }),
                ledger_json,
            },
        ))
        .await
        .map_err(|error| escape_lines(&error)),
        Command::Pack(command) => packs::run(command).await,
        Command::Check(args) => check(*args, None).await,
        Command::Plugin(PluginCommand::Component(sandbox::Command::TestComponent {
            manifest,
            files,
            output_format,
        })) => {
            if files.iter().any(|file| !file.is_file()) {
                return Err("plugin test-component requires named fixture files".into());
            }
            // Use the same defaults as check. Fixtures are always literal paths.
            let mut args = Arguments::try_parse_from(
                ["check", "--no-env-file", "--"]
                    .into_iter()
                    .map(std::ffi::OsString::from)
                    .chain(files.into_iter().map(PathBuf::into_os_string)),
            )
            .map_err(|error| error.to_string())?;
            args.output_format = output_format;
            args.local_test = true;
            check(args, Some(manifest)).await
        }
        Command::Plugin(options) => Box::pin(plugin_cli::run(options)).await,
        Command::Rule(plugin_cli::RuleCommand::List) => print_builtin_rules().map(|()| 0),
        Command::Rule(plugin_cli::RuleCommand::Explain { id, files, config }) => {
            if files.is_empty() {
                print_rule_explanation(&id).map(|()| 0)
            } else {
                describe_cli::explain(&id, &files, config.as_deref())
            }
        }
        Command::ComponentHost => sandbox::serve().await,
        Command::RunDiff(options) => run_diff::run(&options),
        Command::BaselineDiff(options) => baseline_diff::run(&options),
        Command::Mcp(options) => mcp::run(options).await,
        Command::Describe(options) => describe_cli::run(options),
        Command::Suggest(options) => suggest::run(options).await,
        Command::Server(options) => lsp::run(options).await,
    }
}

impl Arguments {
    fn requires_coverage(&self) -> bool {
        self.error_on.contains(&DiscoveryWarning::IneligibleRule)
            || !self.require_complete.is_empty()
            || !self.min_worker_targets.is_empty()
    }

    fn resolve_git_baseline(&self) -> Result<Option<git_plan::GitBaseline>, String> {
        self.estimate_reuse_from
            .as_deref()
            .map(git_plan::GitBaseline::resolve)
            .transpose()
    }
}

async fn check(args: Arguments, test: Option<PathBuf>) -> Result<u8, String> {
    let pending = args.cache_only.then(|| args.pending_accounting.clone());
    let result = Box::pin(run_check(args, test)).await;
    if let Some(pending) = pending {
        return Ok(pending.print_lookup(result));
    }
    result
}

async fn run_check(mut args: Arguments, test: Option<PathBuf>) -> Result<u8, String> {
    if args.watch.enabled && args.error_on.contains(&DiscoveryWarning::UnmatchedOverride) {
        return Err("--error-on unmatched-override cannot be combined with --watch".into());
    }
    if args.watch.enabled
        && args
            .error_on
            .contains(&DiscoveryWarning::MissingComparisonFile)
    {
        return Err("--error-on missing-comparison-file cannot be combined with --watch".into());
    }
    if args.watch.enabled
        && args
            .error_on
            .contains(&DiscoveryWarning::UnstartedComparison)
    {
        return Err("--error-on unstarted-comparison cannot be combined with --watch".into());
    }
    if args.error_on.contains(&DiscoveryWarning::IneligibleRule)
        && (args.watch.enabled || args.plan)
    {
        return Err("--error-on ineligible-rule cannot be combined with --watch or --plan".into());
    }
    if args.cache_access.is_some() && args.requires_coverage() {
        return Err("--cache-access checks no files and cannot enforce rule coverage".into());
    }
    args.sandbox_only |=
        sandbox::external_only()? || args.local_test || args.plugin_override.is_some();
    args.installation = sandbox::resolve(test.as_deref(), args.plugin_override.as_deref())
        .map_err(|e| format!("{e:#}"))?;
    if args.watch.enabled && args.installation.as_ref().is_some_and(|i| !i.ocr_only()) {
        return Err("watch mode supports only the image-ocr component export".into());
    }
    if let Some(role) = &args.cache_access {
        return Ok(remote_cache::access(&args, role).await);
    }
    Box::pin(lint(args)).await
}

async fn lint(mut args: Arguments) -> Result<u8, String> {
    if let Some(path) = &args.accounting_report {
        // Drop the probe before input discovery so it cannot join a file set.
        stage_accounting(path)
            .inspect_err(|_| args.pending_accounting.fail("report_failed"))
            .map_err(|e| format!("cannot prepare accounting report {}: {e}", path.display()))?;
    }
    let cwd = std::env::current_dir().map_err(|error| error.to_string())?;
    let selected = prepare_check(&mut args, &cwd)?;
    Box::pin(lint_prepared(args, selected, cwd)).await
}

async fn lint_prepared(
    mut args: Arguments,
    mut selected: PreparedInputs,
    cwd: PathBuf,
) -> Result<u8, String> {
    validate_fix(&args, &selected.inputs)?;
    if args.watch.enabled {
        let network = network(&args)?;
        return Box::pin(watch::run(args, selected, cwd, network)).await;
    }
    if selected.loaded.is_none() {
        selected.loaded = Some(read_config(&args)?);
    }
    let (config, _) = selected.loaded.as_ref().ok_or("missing configuration")?;
    if args.require_remote || args.cache_only {
        remote_cache::required(&args, &config.cache)
            .inspect_err(|reason| args.pending_accounting.fail(reason))?;
    }
    if let Some(options) = worktree_cache::change(&args, &config.cache).await? {
        args.host.cache.network = options;
    }
    let remote = remote_cache::prepare(&mut args, &config.cache).await?;
    let pending = args.pending_accounting.clone();
    let cache_only = args.cache_only;
    let status = Box::pin(lint_cached(args, selected, cwd)).await;
    if let Some(remote) = remote {
        remote.finish(&pending, cache_only, &status).await?;
    }
    status
}

async fn lint_cached(
    mut args: Arguments,
    selected: PreparedInputs,
    cwd: PathBuf,
) -> Result<u8, String> {
    let network = network(&args)?;
    let Some(path) = &args.cache_diagnostics else {
        return Box::pin(lint_once(args, selected, cwd, network)).await;
    };
    let mut names: Vec<_> = selected.inputs.iter().map(RunInput::key).collect();
    names.sort_unstable();
    let scope = serde_json::json!(names).to_string();
    let salt = std::fs::read(args.trace_salt.as_ref().ok_or("missing trace salt")?)
        .map_err(|_| "cannot read trace salt")?
        .try_into()
        .map_err(|_| "trace salt must contain 32 bytes")?;
    let diagnostics = omnicaliber_core::cache_diagnostics::Diagnostics::new(salt, &scope);
    let mut options = std::fs::OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let path = path.clone();
    dependencies::validate_destination(
        &path,
        "cache diagnostics",
        &args,
        &selected.inputs,
        &cwd,
        None,
    )?;
    args.diagnostics = Some(diagnostics.clone());
    let result = Box::pin(lint_once(args, selected, cwd, network)).await;
    let written = options.open(path).and_then(|file| {
        serde_json::to_writer_pretty(file, &diagnostics.report()).map_err(std::io::Error::other)
    });
    if written.is_err() {
        return Err(match result {
            Err(error) => format!("{error}; cannot write cache diagnostics"),
            Ok(_) => "cannot write cache diagnostics".into(),
        });
    }
    result
}

fn expected_coverage(
    args: &Arguments,
    plan: &RunPlan,
) -> Result<Option<rule_coverage::Expected>, String> {
    let strict = args
        .error_on
        .contains(&DiscoveryWarning::UnstartedComparison);
    (strict || args.requires_coverage() || args.rule_coverage || args.save_run.is_some())
        .then(|| rule_coverage::Expected::new(plan))
        .transpose()
}

fn summarize_coverage(
    args: &Arguments,
    expected: Option<rule_coverage::Expected>,
    inputs: usize,
    report: &RunReport,
    discovery_notes: &mut DiscoveryNotes,
) -> Option<rule_coverage::Summary> {
    let coverage = expected.map(|expected| expected.summarize(report));
    if args
        .error_on
        .contains(&DiscoveryWarning::UnstartedComparison)
        && let Some(rows) = &coverage
    {
        for message in rule_coverage::unstarted(rows) {
            discovery_notes.error(message);
        }
    }
    if let Some(rows) = &coverage {
        rule_coverage::enforce(args, rows, inputs, discovery_notes);
    }
    coverage
}

async fn lint_once(
    args: Arguments,
    selected: PreparedInputs,
    cwd: PathBuf,
    network: Network,
) -> Result<u8, String> {
    let PreparedInputs {
        inputs,
        named_keys,
        loaded,
        override_inventory,
        whole_project,
        mut discovery_notes,
    } = selected;
    args.dependencies.validate_output(&args, &inputs, &cwd)?;
    let git_baseline = args.resolve_git_baseline()?;
    let account = read_account(&args)?;
    let cache = model_services::SharedCache::default();
    let prepared = prepare_run(&args, &inputs, loaded, account.as_ref(), &cache, None).await?;
    let plan = &prepared.plan;
    if let Some(path) = &args.accounting_report {
        validate_accounting_path(path, &args, plan, &cwd)
            .inspect_err(|_| args.pending_accounting.fail("report_failed"))?;
    }
    let dependencies = args.dependencies.prepare(plan, &cwd);
    let expected = expected_coverage(&args, plan)?;
    let unmatched = warn_unmatched_overrides(
        override_inventory.as_deref(),
        plan,
        &inputs,
        &mut discovery_notes,
    );
    audit_comparison_files(&args.error_on, plan, &cwd, &mut discovery_notes);
    if args.uses_baseline() {
        file_sets::require_baseline_paths(plan.file_sets(), &cwd)?;
    }
    let baseline = args.baseline.as_deref().map(baseline::read).transpose()?;
    let unpriced = unpriced_rules(&args, plan)?;
    let cancel = Cancellation::default();
    let presentation = Presentation::new(&args);
    let settings = RunSettings {
        project_inputs: project_inputs(&args, plan.host().configuration()),
        base: cwd,
        linked_base: args.base.clone(),
        linked_format: args.format.clone(),
        texts: Texts::default(),
        reads: ReadLog::default(),
        planning: args.plan,
        reuse: git_baseline
            .clone()
            .zip(account.clone())
            .map(|(baseline, account)| Reuse { baseline, account }),
        baseline,
        cancel: cancel.clone(),
    };
    let RunOutcome {
        mut report,
        skips,
        host,
    } = url_progress::during(
        network.urls.progress(),
        args.output.min_severity(),
        &cancel,
        fix_or_check(&args, prepared, network, settings, &presentation),
    )
    .await?;
    report_skips(&args, &skips, &mut report);
    discovery_notes.record_coverage(&named_keys, &report);
    // Checks without a cancellation point can finish after Ctrl-C.
    let interrupted = cancel.cancelled();
    let coverage = summarize_coverage(&args, expected, inputs.len(), &report, &mut discovery_notes);
    let finalized = finalize(&args, report, unmatched, interrupted, discovery_notes)?;
    if let Some(dependencies) = dependencies {
        dependencies.write(&host, &finalized.report)?;
    }

    if let (Some(path), Some(rows)) = (&args.save_run, &coverage) {
        run_diff::save(path, &finalized.report, &args, rows)?;
    }
    let reporter_ok = if let Some(summary) = &args.adr_summary {
        summary.print(&finalized.report)
    } else {
        args.plan
            || args.cache_only
            || write_aggregate(
                &presentation,
                Some(&host),
                &finalized.report,
                whole_project,
                coverage.as_ref().filter(|_| args.rule_coverage),
                args.installation.as_ref().map(|i| &i.provenance),
            )
            .await?
    };
    write_accounting(
        &args,
        account.as_ref(),
        &cache,
        AccountingOutput::check(&unpriced, &finalized.report, git_baseline.as_ref()),
        host.view_cache(),
    )
    .await?;
    finish_check(&args, &finalized, interrupted, reporter_ok)
}

fn finish_check(
    args: &Arguments,
    finalized: &omnicaliber_core::execution::sdk::FinalizedRun,
    interrupted: bool,
    reporter_ok: bool,
) -> Result<u8, String> {
    if let Some(message) = &finalized.baseline_error {
        eprintln!("baseline: {message}");
    }
    if let (Some(path), Some(generated)) = (&args.write_baseline, &finalized.baseline) {
        write_baseline(path, generated, interrupted)?;
    }
    let status = finalized.exit_code();
    Ok(if reporter_ok { status } else { 2 })
}

/// Write the run's findings as a baseline, unless the run has only some of them.
fn write_baseline(
    path: &std::path::Path,
    baseline: &Baseline,
    interrupted: bool,
) -> Result<(), String> {
    if interrupted {
        eprintln!("baseline: not written, because the run was interrupted");
        return Ok(());
    }
    baseline::write(baseline, path)
}

/// Whether the inputs leave anything to watch. `exclude` applies once, at startup.
fn can_watch(
    args: &Arguments,
    inputs: &[RunInput],
    loaded: Option<&(Config, PathBuf)>,
) -> Result<bool, String> {
    match loaded {
        Some((config, root)) if inputs.is_empty() => {
            let due = file_sets::reaches(config, root, &args.selected, &args.files)?;
            if !due && let Some(id) = args.selected.first() {
                return Err(format!("{id} can't check any input"));
            }
            Ok(due)
        }
        _ => Ok(true),
    }
}

/// What the report says about the command itself, not about one of its files.
fn command_notifications(
    unmatched: Vec<unmatched_overrides::StaleOverride>,
    error_on_unmatched: bool,
    interrupted: bool,
) -> Vec<Notification> {
    let level = if error_on_unmatched {
        NotificationLevel::Error
    } else {
        NotificationLevel::Warning
    };
    let mut notifications: Vec<_> = unmatched
        .into_iter()
        .flat_map(|entry| entry.notifications(level))
        .collect();
    if interrupted {
        notifications.push(Notification {
            level: NotificationLevel::Error,
            message: "the run was interrupted".into(),
            condition: Condition::Interrupted,
        });
    }
    notifications
}

/// Generate the baseline if asked, then record how the command ended.
fn finalize(
    args: &Arguments,
    report: RunReport,
    unmatched: Vec<unmatched_overrides::StaleOverride>,
    interrupted: bool,
    discovery_notes: DiscoveryNotes,
) -> Result<omnicaliber_core::execution::sdk::FinalizedRun, String> {
    discovery_notes.print(args, Some(&report));
    let generate_baseline = args.write_baseline.is_some();
    let mut notifications = command_notifications(
        unmatched,
        args.error_on.contains(&DiscoveryWarning::UnmatchedOverride),
        interrupted,
    );
    let incomplete = discovery_notes.failed();
    let coverage_failed = discovery_notes
        .notifications
        .iter()
        .any(|note| matches!(note.condition, Condition::RuleCoverage { .. }));
    notifications.extend(discovery_notes.notifications);
    let mut finalized = omnicaliber_core::execution::sdk::finish_report(
        report,
        None,
        generate_baseline && !incomplete,
    )?;
    if generate_baseline && incomplete {
        finalized.baseline_error = Some(if coverage_failed {
            "rule coverage requirements failed".into()
        } else {
            "input discovery was incomplete".into()
        });
    }
    if let Some(error) = &finalized.baseline_error {
        notifications.push(Notification {
            level: NotificationLevel::Error,
            message: format!("baseline: {error}"),
            condition: Condition::BaselineNotGenerated,
        });
    }
    finalized.report.set_command(notifications);
    Ok(finalized)
}

fn audit_comparison_files(
    warnings: &[DiscoveryWarning],
    plan: &RunPlan,
    cwd: &std::path::Path,
    notes: &mut DiscoveryNotes,
) {
    const ID: &str = "omnicaliber/name-sets";
    let all = warnings.contains(&DiscoveryWarning::UnstartedComparison);
    if !all && !warnings.contains(&DiscoveryWarning::MissingComparisonFile) {
        return;
    }
    let config = plan.host().configuration();
    let checkout = omnicaliber_core::execution::run::linked_files::Checkout::new(cwd.to_owned());
    let mut directories = std::collections::HashMap::new();
    for (source, options) in config.rule_option_sources(ID) {
        let prefix = source.map_or_else(String::new, |index| format!("overrides[{index}]."));
        let (limit, pairs) = match rules_engineering::comparison_paths(options) {
            Ok(pairs) => pairs,
            Err(error) => {
                notes.error(format!("{prefix}{ID}: {error}"));
                continue;
            }
        };
        let root = match checkout.root() {
            Ok(root) => root,
            Err(error) => {
                notes.error(error);
                return;
            }
        };
        for (index, pair) in pairs.iter().enumerate() {
            let pair = &pair.paths;
            let groups = pair
                .each_ref()
                .map(|pattern| checkout.audit_members(pattern));
            let mut active = all;
            for (pattern, paths) in pair.iter().zip(&groups) {
                if active {
                    break;
                }
                let Ok(paths) = paths else {
                    // The failed listing might contain the only applicable override.
                    active = true;
                    continue;
                };
                let candidates = if paths.is_empty() {
                    std::slice::from_ref(pattern)
                } else {
                    paths.as_slice()
                };
                for path in candidates {
                    match config.uses_rule_options(&root.join(path), ID, source) {
                        Ok(applies) => active |= applies,
                        Err(error) => notes.error(error),
                    }
                }
            }
            if active {
                for ((side, pattern), paths) in ["left", "right"].into_iter().zip(pair).zip(groups)
                {
                    let mut failure = |path: &str, error: String| {
                        notes.error(format!(
                            "{prefix}{ID} comparisons[{index}].{side}.file {path:?}: {error}"
                        ));
                    };
                    match paths {
                        Err(error) => failure(pattern, error),
                        Ok(paths) if paths.is_empty() => failure(pattern, "no files match".into()),
                        Ok(paths) if paths.len() > limit => {
                            failure(
                                pattern,
                                omnicaliber_core::execution::linked_source::comparison_overflow(
                                    pattern, limit, "files",
                                ),
                            );
                        }
                        Ok(paths) => {
                            for path in paths {
                                if let Err(error) =
                                    check_comparison_file(root, &path, &mut directories)
                                {
                                    failure(&path, error);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn check_comparison_file(
    root: &std::path::Path,
    path: &str,
    directories: &mut std::collections::HashMap<PathBuf, HashSet<std::ffi::OsString>>,
) -> Result<(), String> {
    let resolved = root
        .join(path)
        .canonicalize()
        .map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => "file does not exist".to_owned(),
            _ => error.to_string(),
        })?;
    if !resolved.starts_with(root) {
        return Err("file resolves outside the checkout".into());
    }
    if !resolved
        .metadata()
        .map_err(|error| error.to_string())?
        .is_file()
    {
        return Err("not a regular file".into());
    }
    // Discovery uses the spelling on disk even when lookup accepts another case.
    let mut parent = root.to_owned();
    for part in path.split('/') {
        let names = match directories.entry(parent.clone()) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let directory = parent.canonicalize().map_err(|error| error.to_string())?;
                if !directory.starts_with(root) {
                    return Err("directory resolves outside the checkout".into());
                }
                let names = std::fs::read_dir(directory)
                    .and_then(|entries| entries.map(|e| e.map(|file| file.file_name())).collect())
                    .map_err(|error| error.to_string())?;
                entry.insert(names)
            }
        };
        if !names.contains(std::ffi::OsStr::new(part)) {
            return Err(format!("no entry spelled {part:?}"));
        }
        parent.push(part);
    }
    Ok(())
}

/// Report stale patterns only after both discovery passes succeeded.
fn warn_unmatched_overrides(
    inventory: Option<&[PathBuf]>,
    plan: &RunPlan,
    inputs: &[RunInput],
    notes: &mut DiscoveryNotes,
) -> Vec<unmatched_overrides::StaleOverride> {
    let Some(inventory) = inventory else {
        return Vec::new();
    };
    for rule in plan.file_sets().inventory() {
        if let Some(error) = rule.inventory_error() {
            notes.error(format!("Incomplete override inventory: {error}"));
        }
    }
    if notes.traversal_failed() {
        return Vec::new();
    }
    let stale = unmatched_overrides::find(
        plan.host().configuration(),
        inputs,
        inventory,
        plan.file_sets().inventory(),
    );
    for entry in &stale {
        eprintln!("{}", entry.line());
    }
    stale
}

impl Arguments {
    const fn uses_baseline(&self) -> bool {
        self.baseline.is_some() || self.write_baseline.is_some()
    }

    /// The tier of fixes that the user asked for.
    const fn fix_tier(&self) -> fix::Tier {
        if self.unsafe_fixes {
            fix::Tier::Unsafe
        } else {
            fix::Tier::Safe
        }
    }
}

/// Run `work`, and cancel it on Ctrl-C so that it can report what it finished.
/// A second Ctrl-C ends the process, for work that has no cancellation point.
async fn interruptible<T>(
    cancel: &Cancellation,
    work: impl Future<Output = Result<T, String>>,
) -> Result<T, String> {
    tokio::pin!(work);
    tokio::select! {
        result = &mut work => return result,
        signal = tokio::signal::ctrl_c() => {
            signal.map_err(|error| format!("cannot listen for interrupt: {error}"))?;
        }
    }
    eprintln!("omnicaliber: stopping; press Ctrl-C again to exit at once");
    cancel.cancel();
    tokio::select! {
        result = &mut work => result,
        _ = tokio::signal::ctrl_c() => {
            omnicaliber_core::process_groups::stop_all();
            remote_cache::exit(2)
        }
    }
}

/// Do the run's work until it finishes or Ctrl-C stops it.
async fn fix_or_check(
    args: &Arguments,
    prepared: PreparedRun,
    network: Network,
    settings: RunSettings,
    presentation: &Presentation,
) -> Result<RunOutcome, String> {
    let cancel = settings.cancel.clone();
    if args.fix || args.fix_dry_run {
        interruptible(
            &cancel,
            fix_run(args, prepared, network, settings, presentation)?,
        )
        .await
    } else {
        interruptible(
            &cancel,
            check_run(args, prepared, network, settings, presentation)?,
        )
        .await
    }
}

/// Set up the check of each file, and return its work, which prints as it goes.
fn check_run(
    args: &Arguments,
    PreparedRun { plan, models }: PreparedRun,
    network: Network,
    settings: RunSettings,
    presentation: &Presentation,
) -> Result<impl Future<Output = Result<RunOutcome, String>>, String> {
    let streams = presentation.streams(plan.host());
    let evaluations = args
        .diagnostics
        .as_ref()
        .map(|d| d.evaluations(&plan, args.format.as_deref()));
    let planning = settings.planning;
    let cache_only = args.cache_only;
    let run = Run::new(plan, models.into_services(network), settings)?;
    Ok(Box::pin(async move {
        let mut groups = GroupedErrors::default();
        let result = if cache_only {
            run.check(|_, _| Ok(())).await
        } else {
            run.check(print_file(presentation, streams, planning, &mut groups))
                .await
        };
        groups.print(presentation.verbose);
        if let (Some(record), Ok(outcome)) = (evaluations, &result) {
            record(&outcome.report);
        }
        result
    }))
}

/// Set up the fixes and the check of each file, and return their work.
fn fix_run(
    args: &Arguments,
    PreparedRun { plan, models }: PreparedRun,
    network: Network,
    settings: RunSettings,
    presentation: &Presentation,
) -> Result<impl Future<Output = Result<RunOutcome, String>>, String> {
    let streams = presentation.streams(plan.host());
    let run = Run::new(plan, models.into_services(network), settings)?;
    let (tier, dry_run) = (args.fix_tier(), args.fix_dry_run);
    Ok(Box::pin(async move {
        let mut writer = fix_writeback::Writer::new(dry_run);
        let mut groups = GroupedErrors::default();
        let print = print_file(presentation, streams, false, &mut groups);
        let result = run.fix(tier, &mut writer, print).await;
        groups.print(presentation.verbose);
        result
    }))
}

/// Print each file's findings, if the output is text, as its check finishes.
fn print_file(
    presentation: &Presentation,
    streams: bool,
    planning: bool,
    groups: &mut GroupedErrors,
) -> impl FnMut(Option<&RunInput>, &mut RunReport) -> Result<(), String> {
    move |input, report| {
        let output = match input {
            Some(input) if streams => presentation.render(input, report),
            _ => Vec::new(),
        };
        print_result(report, &output, planning, groups)
    }
}

/// Combine skips known at planning time with those found after reading file
/// types. Record both even when the CLI omits the details.
fn report_skips(
    args: &Arguments,
    skips: &omnicaliber_core::execution::run::skips::Applicability,
    report: &mut RunReport,
) {
    if args.cache_only {
        skips.record(report);
        return;
    }
    for line in skip_summary(args, skips, report)
        .into_iter()
        .chain(unread_notes(report))
    {
        eprintln!("{}", escape_lines(&line));
    }
    skips.record(report);
}

fn named_input_keys(args: &Arguments, inputs: &[RunInput]) -> HashSet<String> {
    if args.plan {
        return HashSet::new();
    }
    let names: HashSet<_> = args.files.iter().map(PathBuf::as_path).collect();
    inputs
        .iter()
        .filter(|input| {
            input.path().is_some() && names.contains(std::path::Path::new(input.display()))
        })
        .map(|input| input.key().to_owned())
        .collect()
}

fn coverage_warnings(named_keys: &HashSet<String>, report: &RunReport) -> Vec<Notification> {
    if named_keys.is_empty() {
        return Vec::new();
    }
    let mut unchecked: HashSet<_> = named_keys.iter().collect();
    for artifact in report.artifacts() {
        if !artifact.is_complete()
            || artifact.selected().iter().any(|id| {
                !matches!(
                    id.as_str(),
                    "omnicaliber/unused-suppression" | "omnicaliber/suppression-reason"
                )
            })
        {
            unchecked.remove(artifact.path());
        }
    }

    report.artifacts().iter()
        .filter(|artifact| unchecked.remove(artifact.path()))
        .map(|artifact| {
            let path = artifact.path().clone();
            Notification {
                level: NotificationLevel::Warning,
                message: format!(
                    "{}: no content rule applies. Check override patterns or enable a rule for this file format.",
                    omnicaliber_core::reporting::escape_line(&path)
                ),
                condition: Condition::NoApplicableRule { path },
            }
        })
        .collect()
}

fn skip_summary(
    args: &Arguments,
    skips: &omnicaliber_core::execution::run::skips::Applicability,
    report: &RunReport,
) -> Vec<String> {
    if !args.verbose && !args.plan {
        return Vec::new();
    }
    let mut lines = skips.summary();
    for artifact in report.artifacts() {
        lines.extend(artifact.skipped().iter().map(|skip| {
            format!(
                "{}: skipped {}: {}",
                artifact.path(),
                skip.rule,
                skip.reason
            )
        }));
    }
    lines
}

fn unread_notes(report: &RunReport) -> impl Iterator<Item = String> + '_ {
    report.artifacts().iter().flat_map(|artifact| {
        artifact
            .unread()
            .iter()
            .map(|unread| unread.describe(artifact.path()))
    })
}

/// Render the combined captured run as one document, with the configured
/// reporter or in a machine-readable format. `host` runs the reporter. Returns
/// false when the reporter failed and text replaced its output.
async fn write_aggregate(
    presentation: &Presentation,
    host: Option<&Host>,
    report: &RunReport,
    whole_project: bool,
    coverage: Option<&rule_coverage::Summary>,
    component: Option<&serde_json::Value>,
) -> Result<bool, String> {
    if presentation.format.unwrap_or_default() == OutputFormat::Text
        && let Some(notices) = report.baseline_usage()
    {
        use omnicaliber_core::execution::run_results::{BaselineNotice, BaselineUsage};
        let mut unchecked = 0;
        for notice in notices {
            if !whole_project && !presentation.verbose && notice.reason == BaselineNotice::UNCHECKED
            {
                unchecked += 1;
                continue;
            }
            let state = match notice.state {
                BaselineUsage::Unused => "unused",
                BaselineUsage::Unassessed => "unassessed",
            };
            eprintln!(
                "baseline {state}: {}: {} [{}]: {} ({})",
                escape_line(&notice.path),
                escape_line(&notice.rule),
                escape_line(&notice.occurrence),
                escape_line(&notice.message),
                notice.reason
            );
        }
        if unchecked > 0 {
            let noun = if unchecked == 1 { "entry" } else { "entries" };
            eprintln!(
                "baseline unassessed: {unchecked} {noun} on unchecked paths. Use --verbose to list them."
            );
        }
    }
    if let Some(rows) = coverage
        && presentation.format != Some(OutputFormat::Json)
    {
        rule_coverage::print(rows, report);
    }
    if let Some(reporter) = host.filter(|host| presentation.uses_reporter(host)) {
        let filter = presentation.filter();
        let projected = filter.project(report).map_err(|error| error.to_string())?;
        let rendered = tokio::select! {
            rendered = reporter.render(&projected) => rendered,
            _ = tokio::signal::ctrl_c() => Err("cancelled".into()),
        };
        let mut output = io::stdout().lock();
        if presentation.verbose {
            output_format::write_producers(&mut output, report, filter)
                .map_err(|error| error.to_string())?;
        }
        return match rendered {
            Ok(text) => output
                .write_all(text.unwrap_or_default().as_bytes())
                .map(|()| true)
                .map_err(|error| error.to_string()),
            Err(error) => {
                eprintln!("reporter failed: {}", escape_lines(&error));
                omnicaliber_core::reporting::write_run(
                    &mut output,
                    report,
                    filter,
                    output_format::detail(presentation.verbose),
                )
                .map(|()| false)
                .map_err(|error| error.to_string())
            }
        };
    }
    if let Some(format) = presentation.format.filter(|format| format.is_aggregate()) {
        output_format::write_run(
            format,
            &mut io::stdout().lock(),
            report,
            presentation.filter(),
            component,
            coverage,
        )
        .map_err(|error| error.to_string())?;
    }
    Ok(true)
}

/// How many files to check at once.
fn worker_count(jobs: Option<u16>) -> usize {
    jobs.map_or_else(
        || std::thread::available_parallelism().map_or(1, |count| count.get().min(8)),
        usize::from,
    )
}

fn read_account(args: &Arguments) -> Result<Option<omnicaliber_core::accounting::Account>, String> {
    let account = args
        .budget
        .as_ref()
        .map(|path| {
            let source =
                std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
            omnicaliber_core::accounting::Account::new(
                omnicaliber_core::accounting::Assumptions::parse(&source)?,
                args.plan,
            )
        })
        .transpose()?;
    Ok(account.map(|a| if args.cache_only { a.cache_only() } else { a }))
}

/// Under `--plan`, the worker rules that would call models, with how many files
/// each would check. A worker decides its own requests, so nothing can price
/// them without running it.
fn unpriced_rules(
    args: &Arguments,
    plan: &RunPlan,
) -> Result<std::collections::BTreeMap<String, usize>, String> {
    let mut files = std::collections::BTreeMap::new();
    for rule in plan
        .selections()
        .filter(|_| args.plan)
        .flat_map(|rules| &rules.workers)
    {
        if plan.host().calls_models(rule)? {
            *files.entry(rule.id().to_string()).or_default() += 1;
        }
    }
    Ok(files)
}

/// List worker rules whose cost is unknown, and blank the totals that would
/// otherwise count them as free.
fn mark_unpriced(
    report: &mut serde_json::Value,
    unpriced: &std::collections::BTreeMap<String, usize>,
) {
    report["unpriced_worker_rules"] = unpriced
        .iter()
        .map(|(rule, files)| serde_json::json!({"rule": rule, "files": files, "estimated_usd": null}))
        .collect();
    report["priced_estimated_usd"] = report["estimated_usd"].take();
    for total in [
        "full_estimated_usd",
        "optimized_estimated_usd",
        "savings_percent",
    ] {
        if let Some(value) = report["optimization"].get_mut(total) {
            value.take();
        }
    }
}

async fn report_cache(
    cache: &model_services::SharedCache,
    accounting: Option<&omnicaliber_core::accounting::Report>,
    show_summary: bool,
    verbose: bool,
) -> Result<Option<omnicaliber_core::decision_cache::CacheUtilization>, String> {
    let cache = cache.lock().await;
    let Some(cache) = cache.as_ref() else {
        return Ok(None);
    };
    let utilization = cache.utilization()?;
    if show_summary {
        let stats = match accounting {
            Some(report) => report.cache_savings,
            None => cache.savings()?,
        };
        eprintln!("{}", cache_summary(stats));
        if verbose && let Some(usage) = utilization {
            let percent = usage
                .utilization_percent
                .map_or_else(String::new, |v| format!(" ({v:.1}%)"));
            eprintln!(
                "Cache utilization across all namespaces: {} of {} starting entries reused{percent}",
                usage.reused_entries, usage.starting_entries
            );
        }
    }
    Ok(utilization)
}

fn cache_units(hits: usize, misses: usize) -> (&'static str, &'static str) {
    (
        if hits == 1 { "hit" } else { "hits" },
        if misses == 1 { "miss" } else { "misses" },
    )
}

fn cache_summary(stats: omnicaliber_core::accounting::CacheSavings) -> String {
    let (noun, miss) = cache_units(stats.hits, stats.misses);
    let rate = stats
        .hit_rate_percent
        .map_or_else(String::new, |v| format!(" ({v:.1}% hit rate)"));
    let hits = format!("{} cache {noun}, {} {miss}{rate}", stats.hits, stats.misses);
    let reduction = stats
        .savings_percent
        .map_or_else(String::new, |v| format!(" ({v:.1}% reduction)"));
    match stats.estimated_savings_usd {
        None if stats.hits == 0 => format!("{hits}, estimated savings $0{reduction}"),
        None => format!("{hits}, estimated savings unknown"),
        Some(cost) => {
            let amount = dollars(cost);
            let summary = format!("{hits}, estimated savings {amount}{reduction}");
            if stats.unpriced_hits == 0 {
                summary
            } else {
                format!("{summary} ({} unpriced)", stats.unpriced_hits)
            }
        }
    }
}

fn dollars(cost: f64) -> String {
    if cost == 0.0 {
        return "$0".to_owned();
    }
    if cost < 1e-8 {
        return "<$0.00000001".to_owned();
    }
    let amount = format!("{cost:.8}");
    format!("${}", amount.trim_end_matches('0').trim_end_matches('.'))
}

fn cost_summary(report: &omnicaliber_core::accounting::Report) -> String {
    let requests = report.entries.len();
    let retries = report
        .entries
        .iter()
        .filter(|entry| entry.attempt > 0)
        .count();
    let mut summary = format!("{requests} request{}", if requests == 1 { "" } else { "s" });
    if retries > 0 {
        let noun = if retries == 1 { "retry" } else { "retries" };
        summary = format!("{summary} ({retries} {noun})");
    }
    if report.budget_skipped > 0 {
        summary = format!("{summary}, {} skipped by budget", report.budget_skipped);
    }
    let total = dollars(report.accounted_usd);
    if requests == 0 {
        return format!("{summary}, cost {total}");
    }
    let mut unknown = 0;
    let mut estimate = 0.0;
    for entry in &report.entries {
        if entry.reported_usd.is_none() {
            unknown += 1;
            estimate += entry.estimated_usd;
        }
    }
    if unknown == 0 {
        return format!("{summary}, cost {total} reported");
    }
    let charges = if unknown == 1 { "charge" } else { "charges" };
    let missing = format!("{unknown} unknown {charges}");
    if unknown == requests {
        return format!("{summary}, cost {total} estimated ({missing})");
    }
    format!(
        "{summary}, cost {total} ({} reported + {} estimated for {missing})",
        dollars(report.reported_usd),
        dollars(estimate)
    )
}

enum AccountingOutput<'a> {
    SessionLedger,
    Suite {
        plan: &'a costs::SuitePlan,
        ledger: bool,
        trials: Option<&'a [serde_json::Value]>,
    },
    Check {
        unpriced: &'a std::collections::BTreeMap<String, usize>,
        run: &'a RunReport,
        git_baseline: Option<&'a git_plan::GitBaseline>,
    },
}

impl<'a> AccountingOutput<'a> {
    fn check(
        unpriced: &'a std::collections::BTreeMap<String, usize>,
        report: &'a RunReport,
        git_baseline: Option<&'a git_plan::GitBaseline>,
    ) -> Self {
        Self::Check {
            unpriced,
            run: report,
            git_baseline,
        }
    }
}

fn validate_accounting_path(
    path: &std::path::Path,
    args: &Arguments,
    plan: &RunPlan,
    cwd: &std::path::Path,
) -> Result<(), String> {
    let policy = config_file::find(args.config.as_deref(), cwd)?.path;
    let project = project_inputs(args, plan.host().configuration());
    let env = (!args.host.no_env_file).then(|| {
        args.host
            .env_file
            .as_deref()
            .unwrap_or(std::path::Path::new(".env"))
    });
    let paths = [
        policy.as_deref(),
        project.as_deref(),
        env,
        args.budget.as_deref(),
        args.files_from
            .as_deref()
            .filter(|p| *p != std::path::Path::new("-")),
        args.trace_salt.as_deref(),
        args.baseline.as_deref(),
        args.write_baseline.as_deref(),
        args.save_run.as_deref(),
        args.dependencies.report.as_deref(),
        args.decision_trace.as_deref(),
        args.cache_diagnostics.as_deref(),
    ];
    let inputs = plan
        .inputs()
        .iter()
        .filter_map(|selected| selected.input.path());
    let members = plan
        .file_sets()
        .rules
        .iter()
        .flat_map(omnicaliber_core::plugins::FileSetRule::members);
    // Probe the exact name after discovery so the filesystem resolves case and dangling aliases.
    let probe = if path.try_exists().map_err(|e| e.to_string())? {
        None
    } else {
        Some(
            tempfile::Builder::new()
                .prefix(
                    path.file_name()
                        .ok_or("expected an accounting report filename")?,
                )
                .rand_bytes(0)
                .tempfile_in(path.parent().unwrap_or(cwd))
                .map_err(|e| format!("cannot prepare accounting report {}: {e}", path.display()))?,
        )
    };
    let result = dependencies::protect_accounting_inputs(
        path,
        paths.into_iter().flatten().chain(inputs).chain(members),
    );
    if let Some(probe) = probe {
        probe
            .close()
            .map_err(|e| format!("cannot remove accounting probe {}: {e}", path.display()))?;
    }
    result
}

fn stage_accounting(path: &std::path::Path) -> io::Result<tempfile::NamedTempFile> {
    if !path.file_name().is_some_and(|name| {
        path.as_os_str()
            .as_encoded_bytes()
            .ends_with(name.as_encoded_bytes())
    }) {
        return Err(io::Error::other("expected a file name"));
    }
    match path.symlink_metadata() {
        Ok(metadata) if !metadata.is_file() => {
            return Err(io::Error::other("expected a regular file"));
        }
        Ok(_) => {
            std::fs::OpenOptions::new().write(true).open(path)?;
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let parent = path.parent().unwrap_or_else(|| std::path::Path::new("."));
    tempfile::NamedTempFile::new_in(parent)
}

fn save_accounting(path: &std::path::Path, report: &str) -> io::Result<()> {
    let mut file = stage_accounting(path)?;
    file.write_all(report.as_bytes())?;
    file.persist(path)?;
    Ok(())
}

fn encode_accounting(
    report: &serde_json::Value,
    accounting: &omnicaliber_core::accounting::Report,
    summary: bool,
) -> Result<String, String> {
    if summary {
        let workers = report
            .get("unpriced_worker_rules")
            .cloned()
            .unwrap_or_else(|| serde_json::json!([]));
        let mut compact = serde_json::json!({
            "summary": report["summary"],
            "missing_prices": accounting.missing_prices,
            "unpriced_worker_rules": workers,
            "conditional_stages": report["conditional_stages"],
            "detail": "Remove --summary for the full ledger"
        });
        if let Some(cases) = report.get("cases") {
            compact["cases"] = cases.clone();
            compact["rounds"] = report["rounds"].clone();
        }
        if let Some(baseline) = report.get("git_baseline") {
            compact["git_baseline"] = baseline.clone();
            compact["optimization"] = report["optimization"].clone();
        }
        serde_json::to_string(&compact)
    } else {
        serde_json::to_string_pretty(report)
    }
    .map_err(|e| e.to_string())
}

async fn write_accounting(
    args: &Arguments,
    account: Option<&omnicaliber_core::accounting::Account>,
    cache: &model_services::SharedCache,
    output: AccountingOutput<'_>,
    views: Option<&omnicaliber_core::view_cache::ViewCache>,
) -> Result<(), String> {
    let summarize = !args.plan && !matches!(output, AccountingOutput::SessionLedger);
    let ledger = matches!(output, AccountingOutput::Suite { ledger: true, .. });
    if account.is_none() && matches!(output, AccountingOutput::Check { .. }) {
        let charges = args.charges.totals()?;
        if charges.reported > 0 {
            eprintln!(
                "{} requests, {} reported, {} unknown charges, estimate unavailable",
                charges.requests,
                dollars(charges.reported_usd),
                charges.requests - charges.reported
            );
        }
    }
    let path = args.accounting_report.as_deref();
    let accounting = account
        .map(omnicaliber_core::accounting::Account::report)
        .transpose()?;
    let show_summary = accounting.is_none() || summarize;
    if args.verbose && show_summary {
        report_views(views);
    }
    let utilization = report_cache(cache, accounting.as_ref(), show_summary, args.verbose).await?;
    if let Some(accounting) = accounting {
        if summarize {
            costs::execution_summary(&accounting);
            if path.is_none() && !ledger {
                return Ok(());
            }
        }
        let mut report = serde_json::to_value(&accounting).map_err(|e| e.to_string())?;
        if !args.plan {
            costs::reconcile(&mut report, &accounting);
        }
        if let Some(usage) = utilization {
            report["decision_cache_utilization"] = serde_json::json!(usage);
        }
        if let Some(cache) = views {
            let (hits, misses, skipped) = cache.statistics();
            report["view_cache"] =
                serde_json::json!({"hits":hits,"misses":misses,"skipped":skipped});
        }
        if let AccountingOutput::Suite {
            trials: Some(rows), ..
        } = output
        {
            report["trials"] = serde_json::json!(rows);
        }
        let mut invalid = false;
        if let AccountingOutput::Suite { plan, .. } = output
            && args.plan
        {
            invalid = plan.write_estimates(&mut report, &accounting);
        }
        if args.plan
            && let AccountingOutput::Check {
                unpriced,
                run,
                git_baseline,
            } = output
        {
            invalid = costs::plan(&mut report, &accounting, unpriced, run.exit_code() == 2);
            let selections = run.selection_totals();
            if !selections.is_empty() {
                report["target_selections"] = serde_json::json!(selections);
            }
            if !run.file_sets().is_empty() {
                report["file_sets"] = serde_json::json!(run.file_sets());
            }
            if let Some(baseline) = git_baseline {
                report["git_baseline"] = serde_json::json!({"commit": baseline.commit,
                "strategy": "reuse_unchanged_files",
                "assumption": "Prior checks succeeded with identical rules, model, extraction settings, and external dependencies. Savings are hypothetical; no stored results are reused."});
            }
        }
        if args.host.cache.remote.is_some()
            && let Some(path) = path
        {
            return remote_cache::defer(&args.pending_accounting, path, report);
        }
        let encoded = encode_accounting(&report, &accounting, args.summary)?;
        if args.plan || ledger {
            println!("{encoded}");
            if invalid {
                return Err("incomplete plan: check conditional model assumptions".into());
            }
        } else if let Some(path) = path {
            save_accounting(path, &encoded).map_err(|e| {
                format!(
                    "cannot write accounting report {}: {e}. estimated_usd={}, reported_usd={}, accounted_usd={}",
                    path.display(), accounting.estimated_usd, report["reported_usd"], accounting.accounted_usd
                )
            })?;
        } else {
            eprintln!("{encoded}");
        }
    }
    Ok(())
}

/// The `--project` file, or the configuration's `project` file without one.
fn project_inputs(
    args: &Arguments,
    config: &omnicaliber_core::config::ScopedConfig,
) -> Option<PathBuf> {
    args.project.clone().or_else(|| config.project_inputs())
}

#[derive(Default)]
struct GroupedErrors {
    selections: BTreeMap<(String, String, String), String>,
    linked_sources: BTreeMap<String, Vec<String>>,
    citations: BTreeMap<String, CitationGroup>,
    workers: BTreeMap<(String, String), WorkerGroup>,
}

#[derive(Default)]
struct WorkerGroup {
    failures: usize,
    paths: BTreeMap<String, BTreeSet<String>>,
}

impl WorkerGroup {
    fn render(self, cause: &str, verbose: bool) -> String {
        use std::fmt::Write as _;
        let files = self.paths.values().flatten().collect::<BTreeSet<_>>().len();
        let mut message = cause.to_owned();
        if self.failures == 1
            && files == 1
            && let Some((rule, paths)) = self.paths.first_key_value()
            && let Some(path) = paths.first()
        {
            return format!("{}: {rule}: {cause}", escape_line(path));
        }
        let failures = if self.failures == 1 {
            "failure"
        } else {
            "failures"
        };
        let unit = if files == 1 { "file" } else { "files" };
        let _ = write!(
            message,
            "\n{} {failures} affecting {files} {unit}",
            self.failures
        );
        let mut shortened = false;
        for (label, paths) in self.paths {
            let mut paths = paths.iter().map(|path| escape_line(path));
            if let Some(first) = paths.next() {
                let _ = write!(message, "\n{label}: {first}");
            }
            let others = paths.len();
            if verbose {
                for path in paths {
                    let _ = write!(message, "\n  {path}");
                }
            } else if others > 0 {
                shortened = true;
                let unit = if others == 1 { "file" } else { "files" };
                let _ = write!(message, " ({others} other {unit} failed)");
            }
        }
        if shortened {
            message.push_str("\nUse --verbose to list all affected paths.");
        }
        message
    }
}

fn launch_error(worker: &str, error: &str) -> bool {
    (error.starts_with("executable ") && error.ends_with(" not found on PATH"))
        || error
            .strip_prefix("cannot start ")
            .and_then(|s| s.strip_prefix(worker))
            .is_some_and(|s| s.starts_with(" ("))
        || error.strip_prefix(worker).is_some_and(|s| {
            s.starts_with(" failed (") || s.starts_with(" ended without answering;")
        })
}

#[derive(Default)]
struct CitationGroup {
    first_seen: usize,
    references: Vec<String>,
    unjudged: Vec<String>,
}

fn citation(failure: &Failure) -> bool {
    failure.location.is_some()
        && failure
            .rule_id()
            .is_some_and(|id| id.as_str() == "omnicaliber/stale-adr-reference")
}

fn unjudged(failure: &Failure) -> bool {
    failure
        .rule_id()
        .is_some_and(|id| id.as_str() == "omnicaliber/unused-suppression")
        && failure.message == omnicaliber_core::execution::rule_executor::INCOMPLETE_FINALIZATION
}

impl GroupedErrors {
    fn citation_group(&mut self, cause: &str) -> &mut CitationGroup {
        let first_seen = self.citations.len();
        self.citations
            .entry(cause.to_owned())
            .or_insert_with(|| CitationGroup {
                first_seen,
                ..CitationGroup::default()
            })
    }

    fn worker(&mut self, rule: &str, cause: &str) -> Option<&mut WorkerGroup> {
        let (owner, _) = rule.split_once('/')?;
        if owner == "omnicaliber" || !launch_error(owner, cause) {
            return None;
        }
        Some(
            self.workers
                .entry((owner.to_owned(), cause.to_owned()))
                .or_default(),
        )
    }

    fn collect_sets(&mut self, record: &FileSetRecord, cause: &str) -> bool {
        let Some(group) = self.worker(record.rule.as_str(), cause) else {
            return false;
        };
        for (name, set) in &record.sets {
            if set.members.is_empty() {
                continue;
            }
            group.failures += 1;
            group
                .paths
                .entry(format!("{} set {name}", record.rule))
                .or_default()
                .extend(set.members.iter().map(|member| member.path.clone()));
        }
        true
    }

    fn collect(&mut self, file: &ArtifactReport, failure: &Failure) -> bool {
        if let Some(SelectionFailure::Empty(selection)) = failure.selection_failure.as_deref() {
            let key = (
                selection.rule.to_string(),
                selection.configuration.clone(),
                selection.selector.clone(),
            );
            self.selections.entry(key).or_insert_with(|| {
                let diagnostic = match &selection.file {
                    Some(path) => format!(
                        "{path}: {}: {failure} (configuration {:.12})",
                        failure.subject, selection.configuration
                    ),
                    None => format!("Across the run: {failure}"),
                };
                format!("{diagnostic} (stop.status = \"{}\")", failure.status)
            });
            return true;
        }
        if matches!(
            failure.selection_failure.as_deref(),
            Some(SelectionFailure::LinkedSource)
        ) {
            self.linked_sources
                .entry(format!("{}: {failure}", failure.subject))
                .or_default()
                .push(failure.anchor(file.path()));
            return true;
        }
        if citation(failure) {
            self.citation_group(&failure.message)
                .references
                .push(failure.anchor(file.path()));
            return true;
        }
        if failure.status == OutcomeStatus::Failed
            && !failure.returned_by_check()
            && failure.location.is_none()
            && failure.detail.is_none()
            && failure.related.is_empty()
            && let Some(rule) = failure.rule_id()
            && let Some(group) = self.worker(rule.as_str(), &failure.message)
        {
            group.failures += 1;
            group
                .paths
                .entry(rule.to_string())
                .or_default()
                .insert(file.path().clone());
            return true;
        }
        if !unjudged(failure) {
            return false;
        }
        // Attribute the blocked suppression check only when one field explains it.
        let Some(first) = file.failures().iter().find(|f| citation(f)) else {
            return false;
        };
        if file
            .failures()
            .iter()
            .all(|f| unjudged(f) || (citation(f) && f.message == first.message))
            && file.unresolved().is_empty()
        {
            self.citation_group(&first.message)
                .unjudged
                .push(file.path().clone());
            return true;
        }
        false
    }

    fn lines(self, verbose: bool) -> impl Iterator<Item = String> {
        use std::fmt::Write as _;
        let mut groups: Vec<_> = self.citations.into_iter().collect();
        groups.sort_unstable_by_key(|(_, group)| group.first_seen);
        groups
            .into_iter()
            .map(|(cause, group)| {
                let mut message = format!("omnicaliber/stale-adr-reference: {cause}");
                for reference in group.references {
                    let _ = write!(message, "\ncited at {reference}");
                }
                if !group.unjudged.is_empty() {
                    let _ = write!(
                        message,
                        "\nomnicaliber/unused-suppression: {}: {}",
                        omnicaliber_core::execution::rule_executor::INCOMPLETE_FINALIZATION,
                        group.unjudged.join(", ")
                    );
                }
                message
            })
            .chain(self.linked_sources.into_iter().map(|(cause, targets)| {
                let mut message = escape_line(&cause);
                for target in targets {
                    let _ = write!(message, "\naffected input at {}", escape_line(&target));
                }
                message
            }))
            .chain(self.selections.into_values())
            .chain(
                self.workers
                    .into_iter()
                    .map(move |((_, cause), group)| group.render(&cause, verbose)),
            )
    }

    fn print(self, verbose: bool) {
        for line in self.lines(verbose) {
            eprintln!("{}", escape_lines(&line));
        }
    }
}

/// Print what kept `report` from completing and, unless planning, its output.
fn print_result(
    report: &RunReport,
    output: &[u8],
    planning: bool,
    groups: &mut GroupedErrors,
) -> Result<(), String> {
    for error in streaming_errors(report, groups) {
        eprintln!("{}", escape_lines(&error));
    }
    if planning {
        return Ok(());
    }
    io::stdout()
        .lock()
        .write_all(output)
        .map_err(|error| error.to_string())
}

/// What kept `report` from completing, for standard error.
fn escaped_errors(report: &RunReport, verbose: bool) -> Vec<String> {
    errors_with_worker_hint(report, verbose)
        .iter()
        .map(|error| escape_lines(error))
        .collect()
}

fn errors_with_worker_hint(report: &RunReport, verbose: bool) -> Vec<String> {
    let mut groups = GroupedErrors::default();
    let mut errors = streaming_errors(report, &mut groups);
    errors.extend(groups.lines(verbose));
    errors
}

fn worker_error(message: &str) -> (&str, &str) {
    if let Some((error, version)) = message
        .strip_suffix(']')
        .and_then(|s| s.rsplit_once(" [Python SDK "))
        && !version.is_empty()
        && version.len() <= 64
        && version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b))
    {
        return (error, version);
    }
    (message, "unknown")
}

fn streaming_errors(report: &RunReport, groups: &mut GroupedErrors) -> Vec<String> {
    let mut errors: Vec<_> = located_errors(report, &BTreeSet::new(), Some(groups))
        .into_iter()
        .map(|error| error.message)
        .collect();
    let mut missing = std::collections::BTreeSet::new();
    for record in report.file_sets() {
        if record.failures.is_empty() {
            continue;
        }
        for failure in &record.failures {
            let (error, version) = worker_error(failure);
            match error {
                "AttributeError: 'CollectedSets' object has no attribute 'declare_dependencies'" => {
                    missing.insert(format!(
                        "CollectedSets.declare_dependencies (Worker version {version})"
                    ));
                }
                "AttributeError: 'CollectedSets' object has no attribute 'report_subjects'" => {
                    missing.insert(format!(
                        "CollectedSets.report_subjects (Worker version {version})"
                    ));
                }
                _ => {}
            }
        }
        for member in record.sets.values().flat_map(|set| &set.members) {
            for error in member.error.iter().flat_map(|errors| errors.split("; ")) {
                let (error, version) = worker_error(error);
                match error {
                    "AttributeError: 'Member' object has no attribute 'declare_dependencies'" => {
                        missing.insert(format!(
                            "Member.declare_dependencies (Worker version {version})"
                        ));
                    }
                    "AttributeError: 'Member' object has no attribute 'declarations'" => {
                        missing.insert(format!("Member.declarations (Worker version {version})"));
                    }
                    "AttributeError: 'Member' object has no attribute 'declaration_fact'" => {
                        missing.insert(format!(
                            "Member.declaration_fact (Worker version {version})"
                        ));
                    }
                    _ => {}
                }
            }
        }
    }
    if !missing.is_empty() {
        errors.push(format!(
            "hint: Python worker API missing: {}. Check the script's omnicaliber-worker pin against CLI {} and refresh the script lock (uv lock --script <script.py>).",
            missing.into_iter().collect::<Vec<_>>().join(", "),
            env!("CARGO_PKG_VERSION"),
        ));
    }
    errors
}

/// How a command shows its findings.
#[derive(Clone)]
struct Presentation {
    filter: FindingFilter,
    /// Text streams per file; JSON and SARIF serialize the combined report. With
    /// none named, the configured reporter renders it, or text without one.
    format: Option<OutputFormat>,
    verbose: bool,
    /// The command writes a baseline, so it prints no findings.
    generates_baseline: bool,
}

impl Presentation {
    fn new(args: &Arguments) -> Self {
        Self {
            filter: FindingFilter {
                minimum: args.output.min_severity(),
                show_low_confidence: args.show_low_confidence,
                show_accepted: false,
                ..Default::default()
            },
            format: args.output_format,
            verbose: args.verbose,
            generates_baseline: args.write_baseline.is_some(),
        }
    }

    fn filter(&self) -> FindingFilter {
        FindingFilter {
            quiet: self.generates_baseline,
            ..self.filter
        }
    }

    /// Whether the reporter that the configuration names renders the run.
    fn uses_reporter(&self, host: &Host) -> bool {
        self.format.is_none() && host.has_reporter()
    }

    /// Whether each file's findings print as text when it finishes.
    fn streams(&self, host: &Host) -> bool {
        !self.generates_baseline
            && !self.format.is_some_and(OutputFormat::is_aggregate)
            && !self.uses_reporter(host)
    }

    /// Render the findings in `input` as text. A failure to do so is added to
    /// `report`.
    fn render(&self, input: &RunInput, report: &mut RunReport) -> Vec<u8> {
        let mut output = Vec::new();
        if report.planned() {
            return output;
        }
        let details = report.details().map_or(Ok(()), |details| {
            image_extraction::render_details(input.display(), details, false, &mut output)
        });
        let findings = report
            .artifacts()
            .iter()
            .flat_map(omnicaliber_core::execution::run_results::ArtifactReport::findings)
            .filter(|finding| self.filter().includes(finding))
            .try_for_each(|finding| {
                rendering::Renderer {
                    path: input.display(),
                    detail: output_format::detail(self.verbose),
                    output: &mut output,
                }
                .diagnostic(finding)
            });
        for message in [details, findings].into_iter().filter_map(Result::err) {
            report.fail(Failure::stage(
                omnicaliber_core::execution::run_results::FailureSubject::Output,
                message,
            ));
        }
        output
    }
}

/// Everything that keeps a run from completing: failures, then unresolved targets.
fn report_errors(report: &RunReport) -> Vec<String> {
    report_errors_except(report, &std::collections::BTreeSet::new())
        .into_iter()
        .map(|error| error.message)
        .collect()
}

/// [`report_errors`] without the failures of `rules`, which the caller reports
/// another way.
fn report_errors_except(
    report: &RunReport,
    rules: &std::collections::BTreeSet<String>,
) -> Vec<server_context::LocatedError> {
    located_errors(report, rules, None)
}

// A worker can use the same words in an incomplete result. Only group
// failures before collection, with no comparison or withheld findings.
fn uniform_collection_error(record: &FileSetRecord) -> Option<&str> {
    if record.failures.len() != 1 || record.comparison.is_some() || record.withheld != 0 {
        return None;
    }
    let mut cause = None;
    for set in record.sets.values() {
        if !set.unlisted.is_empty() {
            return None;
        }
        for member in &set.members {
            let error = member.error.as_deref()?;
            if member.collection.is_some() || cause.is_some_and(|prior| prior != error) {
                return None;
            }
            cause = Some(error);
        }
    }
    cause
}

fn set_labels(record: &FileSetRecord) -> impl Iterator<Item = String> {
    record.sets.iter().filter_map(|(name, set)| {
        let first = set.members.first()?;
        let mut label = format!("{} set {name}: {}", record.rule, first.path);
        let others = set.members.len() - 1;
        if others > 0 {
            let files = if others == 1 { "file" } else { "files" };
            label = format!("{label} ({others} other {files} failed)");
        }
        Some(label)
    })
}

fn located_errors(
    report: &RunReport,
    rules: &BTreeSet<String>,
    mut groups: Option<&mut GroupedErrors>,
) -> Vec<server_context::LocatedError> {
    use server_context::LocatedError;
    let mut file_sets = Vec::new();
    let mut startup = std::collections::BTreeMap::<&str, Vec<String>>::new();
    for record in report.file_sets() {
        if let Some(cause) = uniform_collection_error(record) {
            if groups
                .as_deref_mut()
                .is_some_and(|g| g.collect_sets(record, cause))
            {
                continue;
            }
            if cause.starts_with("cannot start ")
                || (cause.starts_with("executable ") && cause.ends_with(" not found on PATH"))
            {
                startup.entry(cause).or_default().extend(set_labels(record));
                continue;
            }
        }
        file_sets.extend(record.failures.iter().map(|failure| LocatedError {
            message: format!("{}: {failure}", record.rule),
            span: None,
        }));
    }
    file_sets.extend(startup.into_iter().map(|(cause, sets)| LocatedError {
        message: format!("{cause}. Affected sets: {}", sets.join(", ")),
        span: None,
    }));
    report
        .artifacts()
        .iter()
        .flat_map(|artifact| {
            let failures = artifact.failures().iter().filter(|failure| {
                !failure
                    .rule_id()
                    .is_some_and(|id| rules.contains(id.as_str()))
                    && !groups
                        .as_deref_mut()
                        .is_some_and(|g| g.collect(artifact, failure))
            });
            let failures = failures.map(|failure| LocatedError {
                message: format!(
                    "{}: {}: {failure}",
                    failure.anchor(artifact.path()),
                    failure.subject
                ),
                span: failure.location.as_ref().map(|at| at.span.clone()),
            });
            let unresolved = artifact
                .unresolved()
                .into_iter()
                .map(|unresolved| LocatedError {
                    message: format!("{}: {}", artifact.path(), unresolved.message),
                    span: None,
                });
            failures.chain(unresolved).collect::<Vec<_>>()
        })
        .chain(file_sets)
        .collect()
}

/// The selected rules, for a command that handles only built-in ones.
fn only_builtin(selected: Selected) -> Result<Selected, String> {
    if let Some(rule) = selected.plugin_rules().next() {
        return Err(format!(
            "{} is a worker rule, which this command doesn't support; select built-in rules with --rule",
            rule.id()
        ));
    }
    Ok(selected)
}

/// A plan for one run, and the models that its rules need.
struct PreparedRun {
    plan: RunPlan,
    models: model_services::ModelServices,
}

fn attach_caches(host: Host, args: &Arguments) -> Result<Host, String> {
    let cache_args = &args.host.cache;
    let host = match (&args.worker_cache, &args.worker_cache_scope) {
        (Some(path), Some(scope)) if !args.plan => host.with_worker_cache(
            path.clone(),
            scope.clone(),
            omnicaliber_core::plugins::CacheLimits::default(),
        ),
        (None, Some(scope)) if !args.plan => host.with_worktree_worker_cache(
            cache_args.network.directory().join("workers"),
            scope.clone(),
            omnicaliber_core::plugins::CacheLimits::default(),
            cache_args
                .network
                .shared
                .as_ref()
                .map(|shared| shared.checkout.as_path())
                .ok_or("missing Git checkout")?,
        )?,
        _ => host,
    };
    let host = if let Some(d) = &args.diagnostics {
        host.with_cache_diagnostics(d.clone())
    } else {
        host
    };
    Ok(if !args.plan && !cache_args.network.no_cache {
        host.with_view_cache(omnicaliber_core::view_cache::ViewCache::new(
            cache_args.network.directory(),
            &cache_args.cache_namespace,
            std::time::Duration::from_secs(cache_args.cache_ttl_seconds),
        ))
    } else {
        host
    })
}

fn report_views(cache: Option<&omnicaliber_core::view_cache::ViewCache>) {
    if let Some(views) = cache {
        let (hits, misses, skipped) = views.statistics();
        if (hits, misses, skipped) != (0, 0, 0) {
            let (hit, miss) = cache_units(hits, misses);
            eprintln!("View cache: {hits} {hit}, {misses} {miss}, {skipped} skipped");
        }
    }
}

fn compile_policy(
    config: Config,
    root: &std::path::Path,
) -> Result<(Host, model_services::Providers), String> {
    let providers = model_services::Providers::of(&config);
    let config = config.compile(&composition::registry()?, root)?;
    let host = Host::new(
        config,
        omnicaliber_core::extractors::ConfiguredPrograms::Allowed,
    )?;
    Ok((host, providers))
}

fn requested_paths(
    args: &Arguments,
    inputs: &[RunInput],
    fixture: bool,
) -> Vec<omnicaliber_core::plugins::Requested> {
    if fixture {
        omnicaliber_core::execution::run::named(inputs)
    } else if args.pre_commit {
        args.files
            .iter()
            .map(|path| {
                if path == std::path::Path::new(".") {
                    omnicaliber_core::plugins::Requested::Directory(path.clone())
                } else {
                    omnicaliber_core::plugins::Requested::File(path.clone())
                }
            })
            .collect()
    } else if args.files_from.is_some() {
        args.files
            .iter()
            .cloned()
            .map(omnicaliber_core::plugins::Requested::File)
            .collect()
    } else {
        file_sets::requested(&args.files)
    }
}

/// Plan the run and connect its models. `loaded` is the configuration that discovery
/// already read, so a run uses one version of it and can read it from a pipe.
async fn prepare_run(
    args: &Arguments,
    inputs: &[RunInput],
    loaded: Option<(Config, PathBuf)>,
    account: Option<&omnicaliber_core::accounting::Account>,
    cache: &model_services::SharedCache,
    fixture: Option<(&Texts, &project_tests::Policy<'_>, &project_tests::Case)>,
) -> Result<PreparedRun, String> {
    let selected = fixture.map_or(args.selected.as_slice(), |(_, _, case)| {
        case.rules.as_deref().unwrap_or_default()
    });
    let (host, providers, search, fixture) = if let Some((texts, policy, case)) = fixture {
        (
            case.case_host(policy)?,
            policy.providers.clone(),
            None,
            Some(texts),
        )
    } else {
        let (config, root) = match loaded {
            Some(loaded) => loaded,
            None => read_config(args)?,
        };
        let search = if incoming::enabled(&config, args, inputs) {
            Some(config.exclusions(&root)?)
        } else {
            None
        };
        let (host, providers) = compile_policy(config, &root)?;
        (host, providers, search, None)
    };
    let host = host
        .with_format(args.format.as_deref())
        .with_jobs(worker_count(args.jobs));
    let host = attach_caches(host, args)?;
    let host = if args.dependencies.enabled() {
        host.with_dependency_report()
    } else {
        host
    };
    let host = if let Some(installation) = &args.installation {
        installation.attach(host)?
    } else {
        host
    };
    let requested = requested_paths(args, inputs, fixture.is_some());
    let request = PlanRequest {
        inputs: inputs.to_vec(),
        arguments: Some(&requested),
        selected,
        // A planning run previews model spend, so it offers only the services
        // that it can price. A rule that needs another one has nothing to
        // preview, and must not reach the network during a dry run (ADR 0028).
        offered: if args.plan {
            RuleServices::of(&[
                RuleService::DecisionModel,
                RuleService::WebSearch,
                RuleService::DocumentReview,
            ])
        } else {
            RuleServices::of(&RuleService::ALL)
        },
        shows_skips: true,
        reject: match args.selection {
            _ if fixture.is_some() && !selected.is_empty() => Reject::PolicyCase,
            Selection::Strict => Reject::Plan,
            Selection::Configured => Reject::SkipDisabled,
        },
    };
    let plan = match (fixture, search) {
        (Some(texts), _) => RunPlan::for_fixture(host, request, texts),
        (None, Some(exclusions)) => {
            let search = incoming::discover(host.configuration(), args, inputs, &exclusions)?;
            RunPlan::with_incoming(host, request, search)
        }
        (None, None) => RunPlan::new(host, request),
    }?;
    if args.uses_baseline()
        && let Some(target) = plan.inputs().iter().find(|target| {
            plan.host()
                .configuration()
                .format(args.format.as_deref(), target.input.path())
                .is_ok_and(|format| {
                    !format.is_text() && !skips_media(format, target, plan.file_sets())
                })
        })
    {
        return Err(format!(
            "{}: baselines are not supported for this media input. Adapter evidence can vary between versions",
            target.input.display()
        ));
    }
    let mut access = model_services::ModelAccess::new(
        &args.host,
        args.plan,
        PathBuf::from("."),
        account.cloned(),
    )
    .with_utilization(args.verbose || account.is_some())
    .with_diagnostics(args.diagnostics.clone())
    .with_trace(args.decision_trace.clone().zip(args.trace_salt.clone()));
    access.charges = Some(args.charges.clone());
    let needs = model_services::Needs::of(plan.host(), plan.selections(), &access)?;
    let models = access.connect(&providers, needs, cache).await?;
    Ok(PreparedRun { plan, models })
}

fn validate_baseline_output(
    args: &Arguments,
    inputs: &[RunInput],
    cwd: &std::path::Path,
) -> Result<(), String> {
    if let Some(output) = &args.write_baseline {
        // Only `--force-exclude` leaves no files. An empty baseline would erase
        // the recorded findings.
        if inputs.is_empty() {
            return Err("no files were checked, so the baseline was not written".into());
        }
        let output_key = baseline::output_key(cwd, output)?;
        if inputs.iter().any(|input| input.key() == output_key) {
            return Err("baseline output must not overwrite an input file".into());
        }
    }
    Ok(())
}

#[derive(Default)]
struct DiscoveryNotes {
    notifications: Vec<Notification>,
    links: Vec<PathBuf>,
}

impl DiscoveryNotes {
    fn record_coverage(&mut self, named_keys: &HashSet<String>, report: &RunReport) {
        self.notifications
            .extend(coverage_warnings(named_keys, report));
    }

    fn error(&mut self, message: String) {
        eprintln!("{message}");
        self.notifications.push(Notification {
            level: NotificationLevel::Error,
            message,
            condition: Condition::DiscoveryError,
        });
    }

    fn record_links(&mut self, links: Vec<PathBuf>, strict: bool) {
        for link in &links {
            let path = link.display().to_string();
            let reason = "discovery does not follow symlinks";
            self.notifications.push(Notification {
                level: if strict {
                    NotificationLevel::Error
                } else {
                    NotificationLevel::Warning
                },
                message: format!(
                    "{}: {reason}",
                    omnicaliber_core::reporting::escape_line(&path)
                ),
                condition: Condition::SkippedSymlink {
                    path,
                    reason: reason.into(),
                },
            });
        }
        self.links.extend(links);
    }

    fn traversal_failed(&self) -> bool {
        self.notifications
            .iter()
            .any(|note| matches!(note.condition, Condition::DiscoveryError))
    }

    fn failed(&self) -> bool {
        self.notifications
            .iter()
            .any(|note| note.level == NotificationLevel::Error)
    }

    fn print(&self, args: &Arguments, report: Option<&RunReport>) {
        if !args.watch.enabled
            && !args.plan
            && args.output_format.is_some_and(OutputFormat::is_aggregate)
        {
            return;
        }
        for note in &self.notifications {
            if matches!(
                note.condition,
                Condition::RedundantPath { .. } | Condition::NoApplicableRule { .. }
            ) {
                eprintln!("{}", note.message);
            }
        }
        if self.links.is_empty() {
            return;
        }
        if args.verbose || args.error_on.contains(&DiscoveryWarning::SkippedSymlink) {
            for note in &self.notifications {
                if matches!(note.condition, Condition::SkippedSymlink { .. }) {
                    eprintln!("{}", note.message);
                }
            }
            return;
        }
        let targets: HashSet<_> = report
            .into_iter()
            .flat_map(RunReport::artifacts)
            .filter(|artifact| artifact.failures().is_empty())
            .filter_map(|artifact| PathBuf::from(artifact.path()).canonicalize().ok())
            .collect();
        let count = self
            .links
            .iter()
            .filter(|link| {
                !link
                    .canonicalize()
                    .is_ok_and(|target| targets.contains(&target))
            })
            .count();
        if count > 0 {
            let noun = if count == 1 { "symlink" } else { "symlinks" };
            eprintln!(
                "Skipped {count} {noun} with unchecked targets. Use --verbose to list all skipped symlinks."
            );
        }
    }
}

/// What the command's arguments select.
struct PreparedInputs {
    named_keys: HashSet<String>,
    discovery_notes: DiscoveryNotes,
    inputs: Vec<RunInput>,
    /// The configuration, when discovery read it.
    loaded: Option<(Config, PathBuf)>,
    /// Additional paths for override checks. An empty list means the inputs cover the project.
    override_inventory: Option<Vec<PathBuf>>,
    whole_project: bool,
}

fn prepare_check(args: &mut Arguments, cwd: &std::path::Path) -> Result<PreparedInputs, String> {
    let mut list_notes = Vec::new();
    if let Some(source) = &args.files_from {
        args.files = discovery::read_list(source, args.null, &mut list_notes)?;
    }
    let hook = hook_paths(args);
    if hook.project && args.fix {
        eprintln!("Skipping --fix because the configuration change includes unchanged files.");
        args.fix = false;
        args.unsafe_fixes = false;
    }
    let mut selected = prepare_inputs(args, cwd, hook)?;
    selected.discovery_notes.notifications.extend(list_notes);
    Ok(selected)
}

#[derive(Default)]
struct HookPaths {
    files: Vec<PathBuf>,
    notes: DiscoveryNotes,
    project: bool,
}

impl HookPaths {
    fn filter(
        &mut self,
        args: &Arguments,
        cwd: &std::path::Path,
        config: &Config,
        root: &std::path::Path,
    ) -> Result<(), String> {
        let ordinary = |path: &std::path::Path| {
            path == std::path::Path::new(".")
                || args.format.is_some()
                || Format::from_path(path).is_some_and(|f| f.discovered() && f.is_text())
        };
        if self.files.iter().any(|path| !ordinary(path)) {
            let scoped = config.clone().compile(&composition::registry()?, root)?;
            let mut declared = scoped.text_input_filter(cwd, &args.selected);
            self.files.retain(|path| {
                ordinary(path)
                    || declared(path).unwrap_or_else(|error| {
                        self.notes.error(format!("{}: {error}", path.display()));
                        false
                    })
            });
        }
        Ok(())
    }
}

fn hook_paths(args: &mut Arguments) -> HookPaths {
    let mut hook = HookPaths::default();
    if !args.pre_commit {
        return hook;
    }
    let strict = args.error_on.contains(&DiscoveryWarning::UnmatchedOverride);
    // Only a staged configuration can supply a directory to file-set selection.
    args.files.retain_mut(|path| {
        match path.symlink_metadata() {
            Ok(meta) if meta.is_dir() => {
                let flags = if strict { " --error-on unmatched-override" } else { "" };
                hook.notes.error(format!(
                    "{}: --pre-commit cannot check a directory. Run `omnicaliber check --force-exclude{flags} .` to check the whole project.",
                    omnicaliber_core::reporting::escape_line(&path.display().to_string())
                ));
                return false;
            }
            Ok(_) if args.files_from.is_none() && matches!(
                path.to_str(),
                Some("omnicaliber.json5" | "omnicaliber.json")
            ) => {
                *path = PathBuf::from(".");
                hook.project = true;
                hook.files.push(path.clone());
            }
            Ok(meta) if meta.is_file() => {
                hook.files.push(if inputs::is_stdin(path) {
                    PathBuf::from("./-")
                } else {
                    path.clone()
                });
            }
            Ok(_) => {}
            Err(error) => hook.notes.error(format!("{}: {error}", path.display())),
        }
        true
    });
    hook
}

fn directory_pairs(
    args: &Arguments,
    config: &Config,
    root: &std::path::Path,
    cwd: &std::path::Path,
) -> Result<Vec<discovery::DirectoryPair>, String> {
    const ID: &str = "omnicaliber/name-sets";
    let mut pairs = Vec::new();
    if args.format.is_some()
        || (!args.error_on.contains(&DiscoveryWarning::UnmatchedOverride)
            && (args.pre_commit
                || args.files_from.is_some()
                || !args.files.iter().any(|file| file.is_dir())))
        || (!args.selected.is_empty() && !args.selected.iter().any(|id| id == ID))
        || !(config.rules.contains_key(ID)
            || config
                .overrides
                .iter()
                .any(|entry| entry.rules.contains_key(ID)))
    {
        return Ok(pairs);
    }
    let scoped = config.clone().compile(&composition::registry()?, root)?;
    let checkout = omnicaliber_core::execution::run::linked_files::Checkout::new(cwd.to_owned());
    let lintable = discovery::lintable(config.format_extensions());
    for (source, options) in scoped.rule_option_sources(ID) {
        for (index, pair) in rules_engineering::comparison_paths(options)?
            .1
            .into_iter()
            .enumerate()
        {
            let unknown = pair.paths.each_ref().map(|file| {
                !file.contains('*')
                    && Format::from_path(file).is_none()
                    && !lintable(std::path::Path::new(file))
            });
            if !unknown.contains(&true) {
                continue;
            }
            let discover = pair.exact_text && unknown == [true, true];
            let base = checkout.root()?;
            let paths = pair.paths.map(|file| base.join(file));
            let active = [
                scoped.uses_rule_options(&paths[0], ID, source)?,
                scoped.uses_rule_options(&paths[1], ID, source)?,
            ];
            if active.contains(&true) {
                pairs.push(discovery::DirectoryPair {
                    paths,
                    active,
                    discover,
                    index,
                    required: pair.required,
                });
            }
        }
    }
    Ok(pairs)
}

/// Expand directory and glob arguments into concrete files, then validate the
/// resolved set. Discovery runs first so baseline and format checks see the
/// files a glob or directory selected. An explicit `--format` disables the
/// extension filter so every discovered file is treated as that format. Without
/// `--force-exclude`, literal paths need no configuration here, so `--watch` on
/// named files can start while the configuration is invalid and report it each
/// cycle.
fn prepare_inputs(
    args: &Arguments,
    cwd: &std::path::Path,
    mut hook: HookPaths,
) -> Result<PreparedInputs, String> {
    let mut loaded = None;
    if !args.local_test
        && args.preview.is_none()
        && let Some(notice) = config_file::find(args.config.as_deref(), cwd)?.notice
    {
        eprintln!("{notice}");
    }
    let strict = args.error_on.contains(&DiscoveryWarning::UnmatchedOverride);
    let mut override_inventory = None;
    let mut whole_project = false;
    let literal_only = args.files_from.is_some() || (args.pre_commit && !hook.project);
    let mut inputs = if strict
        || args.pre_commit
        || args.force_exclude
        || (!literal_only && discovery::traverses(&args.files))
    {
        let (config, root) = read_config(args)?;
        let files = if args.pre_commit {
            hook.filter(args, cwd, &config, &root)?;
            &hook.files
        } else {
            &args.files
        };
        whole_project = !literal_only && unmatched_overrides::covers_project(files, &root);
        let discovered = {
            let lintable = discovery::lintable(config.format_extensions());
            let filters = discovery::Filters {
                literal_only,
                respect_ignore: !args.no_ignore,
                accepts: &move |path| {
                    if hook.project {
                        Format::from_path(path)
                            .is_some_and(|format| format.discovered() && format.is_text())
                    } else {
                        lintable(path)
                    }
                },
                exclusions: &config.exclusions(&root)?,
                force_exclude: args.force_exclude,
                baselines: &[args.baseline.as_deref(), args.write_baseline.as_deref()]
                    .into_iter()
                    .flatten()
                    .filter_map(|path| path.canonicalize().ok())
                    .collect::<Vec<_>>(),
                reaches_set: &|argument| {
                    let argument = [argument.to_path_buf()];
                    file_sets::reaches(&config, &root, &args.selected, &argument)
                },
            };
            let pairs = directory_pairs(args, &config, &root, cwd)?;
            let selected_pairs = if args.pre_commit { &[][..] } else { &pairs };
            let mut discovered =
                discovery::resolve_with_pairs(files, &filters, cwd, selected_pairs)?;
            if !config.overrides.is_empty()
                && discovered.errors.is_empty()
                && !hook.notes.traversal_failed()
            {
                override_inventory = override_paths(
                    args,
                    whole_project,
                    &root,
                    &filters,
                    cwd,
                    &mut discovered,
                    &pairs,
                );
            }
            discovered
        };
        loaded = Some((config, root));
        for error in discovered.errors {
            hook.notes.error(error);
        }
        hook.notes.record_links(
            discovered.links,
            args.error_on.contains(&DiscoveryWarning::SkippedSymlink),
        );
        discovered.inputs
    } else {
        let arguments = args.files.iter();
        arguments
            .map(|argument| inputs::from_argument(cwd, argument))
            .collect()
    };
    let named_keys = prepare_input_keys(args, cwd, &mut inputs)?;
    if !hook.notes.failed() {
        validate_baseline_output(args, &inputs, cwd)?;
    }
    Ok(PreparedInputs {
        named_keys,
        discovery_notes: hook.notes,
        inputs,
        loaded,
        override_inventory,
        whole_project,
    })
}

fn prepare_input_keys(
    args: &Arguments,
    cwd: &std::path::Path,
    inputs: &mut Vec<RunInput>,
) -> Result<HashSet<String>, String> {
    validate_inputs(args, inputs)?;
    if args.uses_baseline() {
        for input in inputs.iter_mut() {
            if let RunInput::File { absolute, key, .. } = input {
                *key = baseline::file_key(cwd, absolute)?;
            }
        }
    }
    // A glob can supply the first spelling of a named file's baseline key.
    let named_keys = named_input_keys(args, inputs);
    let mut seen = HashSet::new();
    inputs.retain(|input| seen.insert(input.key().to_owned()));
    Ok(named_keys)
}

/// Search unchanged paths without adding them to the check or fix list.
fn override_paths(
    args: &Arguments,
    whole_project: bool,
    root: &std::path::Path,
    filters: &discovery::Filters<'_>,
    cwd: &std::path::Path,
    discovered: &mut discovery::Discovery,
    pairs: &[discovery::DirectoryPair],
) -> Option<Vec<PathBuf>> {
    if whole_project {
        return Some(Vec::new());
    }
    if !args.error_on.contains(&DiscoveryWarning::UnmatchedOverride) {
        return None;
    }
    let walk = discovery::walk_directory(root, filters, cwd, pairs, false);
    if args.verbose {
        eprintln!("Override inventory: {} project paths", walk.found.len());
    }
    Some(discovered.add_inventory(walk, cwd))
}

fn validate_inputs(args: &Arguments, inputs: &[RunInput]) -> Result<(), String> {
    let stdin = inputs.iter().filter(|input| input.path().is_none()).count();
    if stdin > 1 {
        return Err("stdin (-) may be supplied only once".into());
    }
    if args.uses_baseline() && stdin > 0 {
        return Err("baselines require named files; stdin is not supported".into());
    }
    if args.project.is_some() && stdin > 0 {
        return Err("project inputs require named files; stdin is not supported".into());
    }
    if args.watch.enabled && stdin > 0 {
        return Err("watch mode requires named files; stdin cannot be watched".into());
    }
    Ok(())
}

/// Reject fix-flag combinations the `check` surface cannot honor (ADR 0019).
/// `--fix` rewrites files, so it needs an editable text source it can write back:
/// stdin cannot be rewritten, and image and PDF inputs carry no source text. The
/// human-readable diff and findings share stdout, so an aggregate findings
/// document would be corrupted; a dry run cannot regenerate a baseline, since the
/// fixes it previews are never applied.
fn validate_fix(args: &Arguments, inputs: &[RunInput]) -> Result<(), String> {
    let fixing = args.fix || args.fix_dry_run;
    if args.unsafe_fixes && !fixing {
        return Err("--unsafe-fixes requires --fix or --fix-dry-run".into());
    }
    if !fixing {
        return Ok(());
    }
    if args.plan {
        return Err("--fix cannot be combined with --plan".into());
    }
    if args.watch.enabled {
        return Err("--fix cannot be combined with --watch".into());
    }
    if args.output_format.is_some_and(OutputFormat::is_aggregate) {
        return Err(
            "--fix prints text; --output-format json and sarif are not supported with --fix".into(),
        );
    }
    if args.fix_dry_run && args.write_baseline.is_some() {
        return Err(
            "--fix-dry-run does not apply its fixes, so it cannot regenerate a baseline with --write-baseline"
                .into(),
        );
    }
    if inputs.iter().any(|input| input.path().is_none()) {
        return Err("fix requires named files; stdin cannot be rewritten".into());
    }
    if inputs
        .iter()
        .any(|input| !inputs::is_text(args.format.as_deref(), input))
    {
        return Err(
            "image, PDF, DOCX, audio, and website capture inputs cannot be fixed; there is no editable text source".into(),
        );
    }
    Ok(())
}

/// Network services a composition root shares across its runs.
pub(crate) use omnicaliber_core::execution::run::Network;

/// Build the CLI's network services with explicit cache policy.
fn network(args: &Arguments) -> Result<Network, String> {
    network_at(&args.host.cache.network, std::path::Path::new("."))
}

impl NetworkArguments {
    fn directory(&self) -> &std::path::Path {
        self.cache_dir
            .as_deref()
            .or_else(|| self.shared.as_ref().map(|s| s.directory.as_path()))
            .unwrap_or_else(|| std::path::Path::new(omnicaliber_core::cache_directory::DEFAULT))
    }

    fn database(&self, root: &std::path::Path) -> omnicaliber_core::cache_directory::Database {
        let database =
            omnicaliber_core::cache_directory::Database::for_workspace(root, self.directory());
        if self.shared.is_some() {
            database.coordinate_processes()
        } else {
            database
        }
    }
}

/// Network services whose caches live under `root`. Both share the decision
/// database; `--no-cache` disables both caches.
fn network_at(args: &NetworkArguments, root: &std::path::Path) -> Result<Network, String> {
    use omnicaliber_core::issue_state::{GitHubTransport, IssueCacheStorage, IssueStates};
    use omnicaliber_core::url_fetch::{CacheStorage, HttpFetcher, UrlRetrieval};
    let database = args.database(root);
    let (urls, issues) = if args.no_cache {
        (CacheStorage::Disabled, IssueCacheStorage::Disabled)
    } else {
        (
            CacheStorage::Database(database.clone()),
            IssueCacheStorage::Database(database),
        )
    };
    Ok(Network {
        urls: Arc::new(UrlRetrieval::new(
            Arc::new(HttpFetcher::new(None, 10)?),
            urls,
        )),
        issues: Arc::new(IssueStates::new(
            Arc::new(GitHubTransport::from_env()?),
            issues,
        )),
    })
}

fn main() -> ExitCode {
    // Fail an invalid host composition before parsing input or initializing services.
    if let Err(error) = composition::registry() {
        eprintln!("cannot assemble rule registry: {error}");
        return ExitCode::from(2);
    }
    let args = plugin_cli::Command::parse();
    // Check and suggest handle Ctrl-C themselves.
    let interrupts = !matches!(
        args,
        plugin_cli::Command::Check(_) | plugin_cli::Command::Suggest(_)
    );
    if let Err(error) = signals::contain_programs(interrupts) {
        eprintln!("cannot listen for signals: {error}");
        return ExitCode::from(2);
    }
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("cannot start runtime: {error}");
            return ExitCode::from(2);
        }
    };
    let result = runtime.block_on(run(args));
    // The server transports can close while a check still runs a program.
    omnicaliber_core::process_groups::stop_all();
    // A fatal output error can leave speculative workers blocked on stdin or
    // OCR. Runtime drop would wait forever for those uninterruptible tasks.
    runtime.shutdown_background();
    match result {
        Ok(status) => ExitCode::from(status),
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(2)
        }
    }
}

/// Resolve a named credential from the process environment, falling back to a
/// dotenv file (`.env` in `root` unless overridden).
fn env_api_key_at(
    variable: &str,
    no_env_file: bool,
    env_file: Option<&std::path::Path>,
    root: &std::path::Path,
) -> Result<String, String> {
    let mut values = std::collections::HashMap::new();
    if !no_env_file {
        let path = root.join(env_file.unwrap_or(std::path::Path::new(".env")));
        match dotenvy::from_path_iter(&path) {
            Ok(iter) => {
                for entry in iter {
                    let (key, value) =
                        entry.map_err(|_| format!("{}: invalid dotenv syntax", path.display()))?;
                    values.entry(key).or_insert(value);
                }
            }
            Err(dotenvy::Error::Io(error))
                if env_file.is_none() && error.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return Err(format!("{}: cannot read dotenv file", path.display())),
        }
    }
    match std::env::var(variable) {
        Ok(key) => Ok(key),
        Err(std::env::VarError::NotPresent) => Ok(values.remove(variable).unwrap_or_default()),
        Err(_) => Err(format!("{variable} must be UTF-8")),
    }
}

fn read_config(args: &Arguments) -> Result<(Config, PathBuf), String> {
    let cwd = std::env::current_dir().map_err(|error| error.to_string())?;
    let (mut config, root) = if let Some(config) = &args.preview {
        (config.clone(), cwd)
    } else if args.local_test {
        (Config::default(), cwd)
    } else {
        let Loaded { config, root, .. } = read_config_from(args.config.as_deref(), &cwd)?;
        (config, root)
    };
    if args.sandbox_only {
        config.sandbox_only()?;
    }
    if let Some(installation) = &args.installation {
        installation.configure(&mut config)?;
    }
    Ok((config, root))
}

#[cfg(test)]
mod tests {
    #[test]
    fn coverage_uses_all_artifacts_for_the_named_input() {
        use omnicaliber_core::{execution::capture, rules::CheckResult};

        let names = super::HashSet::from(["<input>".to_owned()]);
        let warnings = |report| super::coverage_warnings(&names, &report).len();
        let suppression = || {
            capture::checks(
                "text",
                &["omnicaliber/unused-suppression"],
                CheckResult::default(),
                false,
            )
        };
        let content = || {
            capture::checks(
                "text",
                &["omnicaliber/no-em-dash"],
                CheckResult::default(),
                false,
            )
        };
        let failed = capture::checks(
            "text",
            &[],
            CheckResult {
                errors: vec!["input failed".into()],
                ..CheckResult::default()
            },
            false,
        );
        assert_eq!(warnings(suppression().merge(suppression())), 1);
        assert_eq!(warnings(suppression().merge(content())), 0);
        assert_eq!(warnings(content().merge(suppression())), 0);
        assert_eq!(warnings(suppression().merge(failed)), 0);
    }

    #[test]
    fn cache_summary_distinguishes_missing_prices_from_free_results() {
        use omnicaliber_core::accounting::CacheSavings;
        let mut stats = CacheSavings::default();
        assert_eq!(
            super::cache_summary(stats),
            "0 cache hits, 0 misses, estimated savings $0"
        );
        stats.hits = 1;
        stats.unpriced_hits = 1;
        assert_eq!(
            super::cache_summary(stats),
            "1 cache hit, 0 misses, estimated savings unknown"
        );
        stats.hits = 2;
        stats.estimated_savings_usd = Some(0.0125);
        assert_eq!(
            super::cache_summary(stats),
            "2 cache hits, 0 misses, estimated savings $0.0125 (1 unpriced)"
        );
        stats.unpriced_hits = 0;
        stats.estimated_savings_usd = Some(0.0);
        assert_eq!(
            super::cache_summary(stats),
            "2 cache hits, 0 misses, estimated savings $0"
        );
        stats.misses = 1;
        stats.hit_rate_percent = Some(200.0 / 3.0);
        stats.estimated_savings_usd = Some(0.02);
        stats.savings_percent = Some(80.0);
        assert_eq!(
            super::cache_summary(stats),
            "2 cache hits, 1 miss (66.7% hit rate), estimated savings $0.02 (80.0% reduction)"
        );
    }

    use super::*;

    // Use the configuration review checklist before accepting a new command surface.
    // Which controls overlap or conflict? What paths does each cover?
    // What happens when the selection is empty?
    #[test]
    fn reviewed_command_surface() {
        fn visit(command: &clap::Command, path: &str, rows: &mut Vec<String>) {
            if command
                .get_subcommands()
                .any(|sub| sub.get_name() != "help")
                && path != "omnicaliber"
            {
                assert!(
                    matches!(command.get_name(), "pack" | "plugin" | "reference" | "rule"),
                    "review new command group {path} for overlap"
                );
            }
            assert!(command.get_all_aliases().next().is_none(), "{path}");
            assert!(
                command.get_short_flag().is_none() && command.get_long_flag().is_none(),
                "{path}"
            );
            let mut options = Vec::new();
            let mut parts = vec![path.to_owned()];
            for arg in command.get_arguments() {
                let id = arg.get_id();
                assert!(
                    !arg.is_global_set(),
                    "{path} {id} must be scoped to its consumers"
                );
                assert!(
                    arg.get_all_aliases().is_none() && arg.get_all_short_aliases().is_none(),
                    "{path} {id}"
                );
                if matches!(
                    arg.get_action(),
                    clap::ArgAction::Help | clap::ArgAction::Version
                ) {
                    continue;
                }
                assert!(arg.get_short().is_none(), "{path} {id}");
                if let Some(name) = arg.get_long() {
                    let mut option = name.to_owned();
                    for (index, value) in arg.get_possible_values().iter().enumerate() {
                        option.push(if index == 0 { '=' } else { '|' });
                        option.push_str(value.get_name());
                    }
                    options.push(option);
                } else {
                    parts.push(format!("<{id}>"));
                }
            }
            options.sort_unstable();
            parts.extend(options);
            rows.push(parts.join(" "));
            for sub in command
                .get_subcommands()
                .filter(|sub| sub.get_name() != "help")
            {
                visit(sub, &format!("{path} {}", sub.get_name()), rows);
            }
        }

        let mut command = <plugin_cli::Command as clap::CommandFactory>::command();
        command.build();
        let mut rows = Vec::new();
        visit(&command, command.get_name(), &mut rows);
        rows.sort();
        // Review additions against the nearest existing operation before updating this list.
        assert_eq!(
            rows.join("\n"),
            r"omnicaliber
omnicaliber baseline-diff <old> <new> output-format=text|json
omnicaliber check <files> accounting-report base baseline budget cache-access=reader|publisher cache-diagnostics cache-dir cache-namespace cache-only cache-ttl-seconds config decision-trace dependency-report dependency-rule dependency-target env-file error-on=skipped-symlink|unmatched-override|missing-comparison-file|unstarted-comparison|ineligible-rule estimate-reuse-from files-from fix fix-dry-run force-exclude format jobs min-severity=info|warning|error min-worker-targets no-cache no-env-file no-ignore null output-format=text|json|sarif plan plugin-override pre-commit project quiet require-complete require-remote rule rule-coverage sandbox-only save-run selection=strict|configured show-low-confidence summary trace-salt unsafe-fixes verbose watch watch-debounce-ms watch-poll watch-refresh-seconds worker-cache worker-cache-scope worktree-cache write-baseline
omnicaliber component-host
omnicaliber describe <files> check-guidance config format no-ignore output-format=json|text|markdown|guidance rule
omnicaliber mcp allow-config-commands budget cache-dir cache-namespace cache-ttl-seconds env-file no-cache no-env-file root
omnicaliber pack
omnicaliber pack init <id> approve records section tag
omnicaliber pack inspect <id> approve records section tag
omnicaliber pack list
omnicaliber pack try <id> approve full-excerpts records section summary tag text
omnicaliber plugin
omnicaliber plugin add <repository> approve export tag
omnicaliber plugin browser-plan <capture> config rule
omnicaliber plugin fetch from locked
omnicaliber plugin inspect
omnicaliber plugin preview-declarations <file> config
omnicaliber plugin preview-view <binding> <role> config summary
omnicaliber plugin read-source <fetcher> <url> config enumerate
omnicaliber plugin test-component <manifest> <files> output-format=text|json|sarif
omnicaliber plugin test-suite <suites> cache-dir case list no-cache
omnicaliber plugin update <repository> approve export tag
omnicaliber reference
omnicaliber reference preview <file> config project
omnicaliber rule
omnicaliber rule explain <id> config for
omnicaliber rule list
omnicaliber run-diff <old> <new> output-format=text|json
omnicaliber server allow-config-commands root
omnicaliber suggest <files> budget cache cache-namespace config env-file generation-config max-candidates model no-env-file no-ignore output-format=text|json plan rule
omnicaliber test <suite> budget case fresh-trials ledger-json list plan summary trial-json verbose"
        );
    }

    /// User-facing help must not cite design records or tracker issues; terminal
    /// readers cannot follow them. Keep those references in code comments.
    #[test]
    fn help_text_has_no_internal_references() {
        fn visit(command: &mut clap::Command, path: &str, failures: &mut Vec<String>) {
            fn cites(line: &str) -> bool {
                let line = line.to_ascii_lowercase();
                ["adr", "adrs ", "#", "internal/"].iter().any(|marker| {
                    line.match_indices(marker).any(|(start, _)| {
                        line[start + marker.len()..]
                            .trim_start_matches([' ', '-'])
                            .starts_with(|c: char| c.is_ascii_digit())
                    })
                })
            }
            let help = command.render_long_help().to_string();
            for line in help.lines().filter(|line| cites(line)) {
                failures.push(format!("{path}: {}", line.trim()));
            }
            for sub in command.get_subcommands_mut() {
                let name = format!("{path} {}", sub.get_name());
                visit(sub, &name, failures);
            }
        }
        let mut command = <plugin_cli::Command as clap::CommandFactory>::command();
        command.build();
        let mut failures = Vec::new();
        visit(&mut command, "omnicaliber", &mut failures);
        assert!(failures.is_empty(), "{failures:#?}");
    }

    pub(super) struct RecognizedText;
    impl OcrBackend for RecognizedText {
        fn recognize(
            &self,
            _: &[u8],
            _: &str,
        ) -> Result<omnicaliber_core::artifacts::image::Document, String> {
            use omnicaliber_core::artifacts::image::{
                BoundingBox, Document, Recognition, RecognizedWord,
            };
            Document::from_recognition(Recognition {
                width: 20,
                height: 10,
                words: vec![RecognizedWord {
                    text: "a—b".into(),
                    bounds: BoundingBox {
                        x: 0,
                        y: 0,
                        width: 20,
                        height: 10,
                    },
                    confidence: None,
                    line: 0,
                }],
            })
        }
    }

    // An OCR adapter that recognizes what [`RecognizedText`] does.
    fn write_ocr_command(path: &std::path::Path) {
        let recognition = serde_json::json!({
            "width": 20, "height": 10,
            "words": [{"text": "a—b", "bounds": {"x": 0, "y": 0, "width": 20, "height": 10}, "confidence": null, "line": 0}],
        });
        crate::test_common::write_executable(
            path,
            &format!("#!/bin/sh\n/bin/cat >/dev/null\n/bin/cat <<'JSON'\n{recognition}\nJSON\n"),
        );
    }

    /// Check a small PNG in `directory` with `rules`, recognizing its text with
    /// `command`. Returns the report and the findings as text. No model answers.
    async fn check_image(
        directory: &std::path::Path,
        command: &std::path::Path,
        programs: omnicaliber_core::extractors::ConfiguredPrograms,
        rules: serde_json::Value,
    ) -> Result<(RunReport, String), String> {
        let png = resvg::tiny_skia::Pixmap::new(2, 2)
            .ok_or("pixmap")?
            .encode_png()
            .map_err(|error| error.to_string())?;
        std::fs::write(directory.join("image.png"), png).map_err(|error| error.to_string())?;
        let config: Config = serde_json::from_value(serde_json::json!({
            "rules": rules,
            "extractors": {"image-ocr": {"backend": "command", "command": command}},
            "decisions": {
                "provider": "system-one", "endpoint": "http://127.0.0.1:1/v1/systemone",
                "model": "typesafe/jev-1.14", "max_retries": 0
            }
        }))
        .map_err(|error| error.to_string())?;
        let host = Host::new(
            config.compile(&composition::registry()?, directory)?,
            programs,
        )?;
        let inputs = vec![RunInput::file(directory, std::path::Path::new("image.png"))];
        let arguments = omnicaliber_core::execution::run::named(&inputs);
        let plan = RunPlan::new(
            host,
            PlanRequest {
                inputs,
                arguments: Some(&arguments),
                selected: &[],
                offered: RuleServices::of(&RuleService::ALL),
                shows_skips: true,
                reject: Reject::Plan,
            },
        )?;
        let services = omnicaliber_core::execution::run::RunServices {
            provider: Some(plan.host().decisions().clone().build("")?),
            ..Default::default()
        };
        let settings = RunSettings {
            base: directory.to_path_buf(),
            project_inputs: None,
            linked_base: None,
            linked_format: None,
            texts: Texts::default(),
            reads: ReadLog::default(),
            planning: false,
            reuse: None,
            baseline: None,
            cancel: Cancellation::default(),
        };
        let presentation = Presentation {
            filter: FindingFilter::default(),
            format: Some(OutputFormat::Text),
            verbose: false,
            generates_baseline: false,
        };
        let mut output = Vec::new();
        let run = Run::new(plan, services, settings)?;
        let outcome = run
            .check(|input, report| {
                output.extend(
                    input.map_or_else(Vec::new, |input| presentation.render(input, report)),
                );
                Ok(())
            })
            .await?;
        Ok((
            outcome.report,
            String::from_utf8_lossy(&output).into_owned(),
        ))
    }

    #[tokio::test]
    async fn a_host_that_blocks_programs_runs_no_configured_extractor() -> Result<(), String> {
        use omnicaliber_core::extractors::ConfiguredPrograms;
        let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
        let root = directory.path();
        let started = root.join("started");
        let ocr = root.join("ocr");
        crate::test_common::write_executable(
            &ocr,
            &format!("#!/bin/sh\n: > '{}'\nexit 1\n", started.display()),
        );
        let rules = serde_json::json!({"omnicaliber/no-em-dash": {}});

        let blocked = ConfiguredPrograms::Blocked { hint: "ask" };
        let (report, _) = check_image(root, &ocr, blocked, rules.clone()).await?;
        assert!(!started.exists());
        assert_eq!(report.exit_code(), 2);
        let errors = format!("{:?}", escaped_errors(&report, false));
        assert!(
            errors.contains("extractors.image-ocr names a program, which isn't run here; ask"),
            "{errors}"
        );

        // The same configuration does start the program in a host that allows it.
        check_image(root, &ocr, ConfiguredPrograms::Allowed, rules).await?;
        assert!(started.exists());
        Ok(())
    }

    #[tokio::test]
    async fn visual_failure_preserves_completed_ocr_findings() -> Result<(), String> {
        let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
        let ocr = directory.path().join("ocr");
        write_ocr_command(&ocr);
        let (report, output) = check_image(
            directory.path(),
            &ocr,
            omnicaliber_core::extractors::ConfiguredPrograms::Allowed,
            serde_json::json!({
                "omnicaliber/no-em-dash": {}, "omnicaliber/image-visual-decision-model": {}
            }),
        )
        .await?;
        assert_eq!(report.exit_code(), 2);
        assert_eq!(escaped_errors(&report, false).len(), 1);
        assert!(output.contains("omnicaliber/no-em-dash"), "{output}");
        assert!(
            output.contains("pixels x=0 y=0 width=20 height=10"),
            "{output}"
        );
        Ok(())
    }
    #[test]
    fn native_reporters_preserve_related_image_identity() -> Result<(), String> {
        use omnicaliber_core::{
            artifacts::evidence::{ArtifactRef, Snapshot},
            execution::{Finding, RelatedLocation},
        };
        let source = "{\"version\":1,\"records\":[],\"errors\":[]}";
        let document = omnicaliber_core::artifacts::website::Document::parse(
            source.into(),
            std::collections::BTreeMap::new(),
            Vec::new(),
        )?;
        let digest = Snapshot::new(b"captured pixels").digest().to_owned();
        let finding = Finding {
            rule_id: omnicaliber_core::rule_id::RuleId::from_static(
                "omnicaliber/image-alt-decision-model",
            ),
            finding_code: Some("unrelated-alt".into()),
            reference_type: None,
            structured: None,
            message: "Alternative describes another image".into(),
            span: 0..source.len(),
            related: vec![RelatedLocation::CrossArtifact {
                artifact: ArtifactRef {
                    project: "website-capture".into(),
                    path: "images/alt-0.png".into(),
                    revision: digest.clone(),
                },
                anchor: None,
            }],
            frequency: None,
            confidence: Some(0.99),
            fix: None,
        };
        let diagnostic = omnicaliber_core::execution::capture::diagnostic_for(
            &document,
            &finding,
            Severity::Error,
        )?;
        let mut artifact = omnicaliber_core::execution::run_results::ArtifactAccumulator::new(
            "image-alt-contexts.json".into(),
            "test",
            vec![diagnostic.rule_id.clone()],
        );
        let id = diagnostic.rule_id.clone();
        artifact.record(&id, [Ok(diagnostic)]);
        let report = RunReport::new(vec![artifact.finish()], false);
        for format in [OutputFormat::Json, OutputFormat::Sarif] {
            let mut bytes = Vec::new();
            output_format::write_run(
                format,
                &mut bytes,
                &report,
                FindingFilter::default(),
                None,
                None,
            )
            .map_err(|error| error.to_string())?;
            let rendered = String::from_utf8(bytes).map_err(|error| error.to_string())?;
            assert!(rendered.contains("images/alt-0.png"));
            assert!(rendered.contains(&digest));
            assert!(rendered.contains("CrossArtifact"));
        }
        Ok(())
    }
}
