//! Command-line runner for text documents and raster images.
use std::{
    io::{self, Read, Write},
    path::PathBuf,
    process::ExitCode,
    sync::{Arc, Mutex},
};

use clap::Parser;
use futures_util::{StreamExt, stream};
#[cfg(test)]
use omnicaliber_core::Severity;
use omnicaliber_core::reporting::{escape_line, escape_lines};

mod composition;
mod config_file;
use config_file::{Loaded, read_config_from};

#[cfg(test)]
#[path = "../../tests/common/mod.rs"]
mod test_common;

mod applicability;
mod baseline;
mod baseline_diff;
mod describe_cli;
mod discovery;
mod file_sets;
mod fix_writeback;
mod git_plan;
mod image_extraction;
mod inputs;
mod linked_files;
mod lsp;
mod mcp;
mod model_services;
mod output_args;
mod output_format;
mod plugin_cli;
mod read_log;
mod server_context;
mod signals;
mod suggest;
mod unmatched_overrides;
mod watch;
mod website_inputs;
use inputs::Format;
use omnicaliber_core::cancellation::Cancellation;
use omnicaliber_core::execution::views::FileInput;
#[cfg(test)]
use omnicaliber_core::ocr::OcrBackend;
use output_format::OutputFormat;

#[cfg(test)]
mod policy_tests;
mod reference_inputs;
mod rendering;
use omnicaliber_core::finding_management::baseline::Baseline;

use omnicaliber_core::{
    config::{Config, Selected},
    decisions::OpenRouter,
    execution::{
        file_sets::DueFileSets,
        file_type::{DeferredModel, FileTypes, TypeGate},
        fix,
        run_results::{Condition, Failure, Notification, NotificationLevel, RunReport},
    },
    finding_management::FindingPolicy,
    rule_id::RuleId,
    rules::Rule,
};

/// Check documents, data, images, and audio with the configured rules.
#[derive(Parser)]
#[command(
    name = "omnicaliber",
    subcommand_negates_reqs = true,
    args_conflicts_with_subcommands = true,
    version,
    after_help = "Without --config, reads the nearest omnicaliber.json or omnicaliber.json5 in the current
directory or a parent, up to the root of the Git work tree. If one directory has both,
use --config to choose one.
Otherwise runs the recommended rules: omnicaliber/no-em-dash and omnicaliber/unused-suppression. Frequency checking requires a configured limit.
Use --list-rules to list rule IDs and --explain <RULE> to print a rule's documentation.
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
    #[command(subcommand)]
    command: Option<plugin_cli::Command>,
    /// Read rule configuration from a JSON or JSON5 file.
    #[arg(long, value_name = "FILE.json")]
    config: Option<PathBuf>,
    /// Read commented JSON5 budgeting assumptions.
    #[arg(long, value_name = "FILE.json5")]
    budget: Option<PathBuf>,
    /// Estimate selected remote work without API calls or credentials.
    #[arg(long, requires = "budget", conflicts_with_all = ["baseline", "write_baseline", "accounting_report"])]
    plan: bool,
    /// Estimate savings if files unchanged from this Git commit can be reused.
    #[arg(long, requires = "plan", value_name = "REF")]
    git_baseline: Option<String>,
    /// Report `omnicaliber-sync` blocks that changed since the merge-base of
    /// HEAD and this Git revision while their targets didn't (co-change).
    #[arg(long, value_name = "REF", value_parser = clap::builder::NonEmptyStringValueParser::new())]
    base: Option<String>,
    /// Write the run ledger as JSON, including partial failures.
    #[arg(long, requires = "budget", value_name = "FILE.json")]
    accounting_report: Option<PathBuf>,
    /// Read credentials from this dotenv file instead of .env; MCP paths use --root.
    #[arg(long, global = true, conflicts_with = "no_env_file")]
    env_file: Option<PathBuf>,
    /// Ignore dotenv files; read credentials only from the process environment.
    #[arg(long, global = true)]
    no_env_file: bool,
    #[command(flatten)]
    cache: CacheArguments,
    /// Run only these enabled rules; repeat or separate IDs with commas.
    #[arg(long = "rule", value_name = "ID", value_delimiter = ',', value_parser = clap::builder::NonEmptyStringValueParser::new())]
    selected: Vec<String>,
    /// Load projects declared in this JSON file as the inventory for
    /// project-relationship rules, such as omnicaliber/references-exist.
    #[arg(long, value_name = "FILE.json")]
    project: Option<PathBuf>,
    /// List built-in rule IDs and exit.
    #[arg(long)]
    list_rules: bool,
    /// Print a rule's documentation (trigger, rationale, and fix) and exit.
    #[arg(long, value_name = "RULE", conflicts_with = "list_rules")]
    explain: Option<String>,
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
    #[arg(long, conflicts_with = "fix")]
    fix_dry_run: bool,
    /// Also apply unsafe-tier fixes; requires --fix or --fix-dry-run.
    #[arg(long)]
    unsafe_fixes: bool,
    /// Report only findings absent from this baseline.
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
    /// Show which runner produced each finding, and its full evidence as JSON,
    /// in text output.
    #[arg(long)]
    verbose: bool,
    /// When expanding directory and glob inputs, do not read .gitignore or
    /// .ignore files. Symlinks and version-control directories are still skipped.
    #[arg(long)]
    no_ignore: bool,
    /// Apply the configuration's `exclude` to files named directly, too. Use it
    /// in hooks that pass changed files by name.
    #[arg(long)]
    force_exclude: bool,
    /// Exit with status 2 when an override's `files` pattern matches no checked
    /// file, instead of only warning. Requires a directory input that contains
    /// the configuration's directory.
    #[arg(long, conflicts_with = "enabled")]
    error_on_unmatched_overrides: bool,
    /// Maximum files checked in parallel; defaults to available CPUs, capped at 8.
    #[arg(long, value_parser = clap::value_parser!(u16).range(1..=256))]
    jobs: Option<u16>,
    #[command(flatten)]
    watch: WatchArguments,
    /// Markdown, MDX, JSON, JSONL, CSV, YAML, HTML, SVG, EML, PDF, DOCX, PNG, JPEG, or audio (WAV, MP3, M4A, FLAC, OGG) files; use - to read stdin once.
    #[arg(value_name = "FILE", required_unless_present_any = ["list_rules", "explain"])]
    files: Vec<PathBuf>,
    /// `files` as given, before directories and globs are expanded.
    #[arg(skip)]
    requested: Vec<PathBuf>,
}

/// Controls for persisted remote judgments and URL observations.
#[derive(Clone, clap::Args)]
struct CacheArguments {
    /// Bypass decision and URL caching, including concurrent request coalescing.
    #[arg(long, global = true)]
    no_cache: bool,
    /// Cache directory, relative to the working directory or the MCP workspace root.
    #[arg(
        long,
        global = true,
        default_value = ".omnicaliber-cache",
        value_name = "DIR"
    )]
    cache_dir: PathBuf,
    /// Maximum age of cached decisions in seconds, up to one year.
    #[arg(long, global = true, default_value_t = 1_209_600, value_parser = clap::value_parser!(u64).range(1..=31_536_000))]
    cache_ttl_seconds: u64,
    /// Change this value to invalidate answers after a model alias changes.
    #[arg(long, global = true, default_value = "default", value_parser = clap::builder::NonEmptyStringValueParser::new())]
    cache_namespace: String,
}

/// Controls for the re-run-on-change watch loop.
#[derive(clap::Args)]
struct WatchArguments {
    /// Re-run the per-file checks whenever an input, the config, or a file that it names changes.
    #[arg(long = "watch", conflicts_with_all = ["plan", "accounting_report", "git_baseline", "write_baseline"])]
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

fn print_builtin_rules() -> Result<(), String> {
    for descriptor in composition::registry()?.definitions() {
        println!("{}", descriptor.metadata().id());
    }
    Ok(())
}

/// Human-readable label for a rule's required artifact analysis.
fn analysis_label(analysis: omnicaliber_core::rules::catalog::Analysis) -> &'static str {
    use omnicaliber_core::rules::catalog::Analysis;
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
    let rule = registry
        .get(id)
        .ok_or_else(|| {
            format!(
                "unknown rule: {id}; run --list-rules to see the built-in IDs, or `omnicaliber \
                 describe` to see the plugin rules that a configuration enables"
            )
        })?
        .metadata();
    let docs = rule.docs();
    let mut facts = format!(
        "{} severity, {}",
        rule.default_severity().id(),
        analysis_label(rule.analysis()),
    );
    if rule.locality() == omnicaliber_core::rules::Locality::Project {
        facts.push_str(", can depend on other files");
    }
    if rule.needs_decision_model() {
        facts.push_str(", requires a remote model");
    } else if rule.requires_provider() {
        facts.push_str(", requires an asynchronous host service");
    }
    println!("{}", rule.id());
    println!("{facts}");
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

/// Handle the rule-documentation queries that print and exit without reading
/// input files. Returns `None` when the run should proceed to checking files.
fn rule_query(args: &Arguments) -> Option<Result<u8, String>> {
    if args.list_rules {
        return Some(print_builtin_rules().map(|()| 0));
    }
    if let Some(id) = args.explain.as_deref() {
        return Some(print_rule_explanation(id).map(|()| 0));
    }
    None
}

async fn run_subcommand(command: plugin_cli::Command, args: &Arguments) -> Result<u8, String> {
    match command {
        plugin_cli::Command::BaselineDiff(options) => baseline_diff::run(&options),
        plugin_cli::Command::Plugins(options) => {
            plugin_cli::run(options, network(args)?.urls).await
        }
        plugin_cli::Command::Mcp(options) => mcp::run(options, args).await,
        plugin_cli::Command::Describe(options) => describe_cli::run(options),
        plugin_cli::Command::Suggest(options) => suggest::run(options).await,
        plugin_cli::Command::Server(options) => lsp::run(options).await,
    }
}

impl Arguments {
    fn resolve_git_baseline(&self) -> Result<Option<git_plan::GitBaseline>, String> {
        self.git_baseline
            .as_deref()
            .map(git_plan::GitBaseline::resolve)
            .transpose()
    }
}

async fn run(mut args: Arguments) -> Result<u8, String> {
    if let Some(command) = args.command.take() {
        return Box::pin(run_subcommand(command, &args)).await;
    }
    let network = network(&args)?;
    if let Some(result) = rule_query(&args) {
        return result;
    }
    let (loaded, whole_project) = prepare_inputs(&mut args)?;
    validate_fix(&args)?;
    let cwd = std::env::current_dir().map_err(|error| error.to_string())?;
    if let Some(notice) = config_file::find(args.config.as_deref(), &cwd)?.notice {
        eprintln!("{notice}");
    }
    if args.watch.enabled {
        return if can_watch(&args, loaded.as_ref())? {
            watch::run(args, network).await
        } else {
            Ok(0)
        };
    }
    let git_baseline = args.resolve_git_baseline()?;
    let account = read_account(&args)?;
    let PreparedRules {
        by_file: rules_by_file,
        file_sets,
        models,
        host,
        applicability,
    } = prepare_rules(
        &args,
        loaded,
        account.as_ref(),
        &model_services::SharedCache::default(),
    )
    .await?;
    for line in applicability.summary() {
        eprintln!("{}", escape_lines(&line));
    }
    let unmatched = args.warn_unmatched_overrides(whole_project, &host, &file_sets, &cwd);
    let file_sets = file_sets::FileSets::new(file_sets, cwd);
    let references =
        read_project_inputs(&args, host.configuration(), &read_log::ReadLog::default())?;
    let using_baseline = args.baseline.is_some() || args.write_baseline.is_some();
    if using_baseline {
        require_baseline_inputs(&args, &file_sets)?;
    }
    let baseline = args.baseline.as_deref().map(baseline::read).transpose()?;
    validate_baseline_output(&args)?;
    let unpriced = unpriced_rules(&args, &host, &rules_by_file)?;
    let inputs = select_inputs(rules_by_file, using_baseline)?;
    let jobs = worker_count(args.jobs, inputs.len());
    let cancel = Cancellation::default();
    let mut context = FileContext::local().with_options(&args, Some(cancel.clone()));
    context.network = Some(network);
    context.set_host(host);
    context.use_models(models);
    context.set_git_baseline(git_baseline, account.as_ref())?;
    context.references = references;
    context.baseline = Mutex::new(baseline);
    context.file_sets = file_sets;
    let context = Arc::new(context);
    let mut report = if args.fix || args.fix_dry_run {
        interruptible(&cancel, start_fix(&context, inputs, &args)).await?
    } else {
        interruptible(&cancel, run_inputs(&context, inputs, jobs, args.plan)).await?
    };
    for line in coverage_notes(&report) {
        eprintln!("{}", escape_lines(&line));
    }
    applicability.record(&mut report, |path| input_key(path, using_baseline))?;
    // Checks without a cancellation point can finish after Ctrl-C.
    let interrupted = cancel.cancelled();
    let notifications =
        command_notifications(unmatched, args.error_on_unmatched_overrides, interrupted);
    let finalized = finalize(report, context.generate_baseline, notifications)?;
    let reporter_failed = !args.plan && !write_aggregate(&context, &finalized.report).await?;
    write_accounting(
        account.as_ref(),
        args.plan,
        &unpriced,
        context.file_sets.records(),
        args.accounting_report.as_deref(),
        context.git_baseline.as_ref(),
    )?;
    if let Some(message) = &finalized.baseline_error {
        eprintln!("baseline: {message}");
    }
    if let (Some(path), Some(generated)) = (&args.write_baseline, &finalized.baseline) {
        write_baseline(path, generated, interrupted)?;
    }
    Ok(if reporter_failed {
        2
    } else {
        finalized.exit_code()
    })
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
fn can_watch(args: &Arguments, loaded: Option<&(Config, PathBuf)>) -> Result<bool, String> {
    match loaded {
        Some((config, root)) if args.files.is_empty() => {
            file_sets::reaches(config, root, &args.selected, &args.requested)
        }
        _ => Ok(true),
    }
}

/// A baseline can hold findings only for named files below the current directory.
fn require_baseline_inputs(
    args: &Arguments,
    file_sets: &file_sets::FileSets,
) -> Result<(), String> {
    if args.files.iter().any(|path| path.as_os_str() == "-") {
        return Err("baselines require named files; stdin is not supported".into());
    }
    file_sets.require_baseline_paths()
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
    report: RunReport,
    generate_baseline: bool,
    mut notifications: Vec<Notification>,
) -> Result<omnicaliber_core::execution::sdk::FinalizedRun, String> {
    let mut finalized =
        omnicaliber_core::execution::sdk::finish_report(report, None, generate_baseline)?;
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

impl Arguments {
    /// Print and return the stale overrides. A run that covers only part of the
    /// project normally leaves some unmatched, so it has none to report.
    fn warn_unmatched_overrides(
        &self,
        whole_project: bool,
        host: &omnicaliber_core::plugins::Host,
        file_sets: &DueFileSets,
        cwd: &std::path::Path,
    ) -> Vec<unmatched_overrides::StaleOverride> {
        if !whole_project {
            return Vec::new();
        }
        let stale =
            unmatched_overrides::find(host.configuration(), &self.files, &file_sets.rules, cwd);
        for entry in &stale {
            eprintln!("{}", entry.line());
        }
        stale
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
            std::process::exit(2)
        }
    }
}

/// Check inputs with bounded concurrency and combine their captured reports.
/// Text streams per file; machine formats serialize the combined run.
async fn run_inputs(
    context: &Arc<FileContext>,
    inputs: Vec<SelectedInput>,
    jobs: usize,
    plan: bool,
) -> Result<RunReport, String> {
    context.run_file_sets(Vec::new()).await?;
    let checked = absolute_paths(&inputs)?;
    // Start work only when polled; ordered buffering bounds active files and backlog.
    let mut pending = stream::iter(inputs.into_iter().map(|(path, key, rules)| {
        let context = Arc::clone(context);
        async move {
            if context.cancel.cancelled() {
                return FileResult::failed(&key, "cancelled".into());
            }
            let failure_key = key.clone();
            let runtime = tokio::runtime::Handle::current();
            tokio::task::spawn_blocking(move || {
                runtime.block_on(context.check(&path, &key, &rules))
            })
            .await
            .unwrap_or_else(|error| {
                FileResult::failed(&failure_key, format!("file worker failed: {error}"))
            })
        }
    }))
    .buffered(jobs);
    let mut reports = Vec::new();
    while let Some(result) = pending.next().await {
        reports.push(result.print(plan)?);
    }
    for result in context.unchecked_file_sets(&checked)? {
        reports.push(result.print(plan)?);
    }
    Ok(RunReport::merge_all(reports))
}

/// The absolute path of each input, except standard input.
fn absolute_paths(inputs: &[SelectedInput]) -> Result<Vec<PathBuf>, String> {
    let cwd = std::env::current_dir().map_err(|error| error.to_string())?;
    Ok(inputs
        .iter()
        .filter(|(path, ..)| path.as_os_str() != "-")
        .map(|(path, ..)| cwd.join(path))
        .collect())
}

/// Run [`run_fix`] on a blocking worker. Built-in fixes never yield, so on this
/// thread they would keep Ctrl-C from being noticed.
async fn start_fix(
    context: &Arc<FileContext>,
    inputs: Vec<SelectedInput>,
    args: &Arguments,
) -> Result<RunReport, String> {
    let context = Arc::clone(context);
    let (tier, dry_run) = (args.fix_tier(), args.fix_dry_run);
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || runtime.block_on(run_fix(&context, inputs, tier, dry_run)))
        .await
        .unwrap_or_else(|error| Err(format!("fixing failed: {error}")))
}

impl FixedFile {
    /// Say that the file was rewritten.
    fn announce(&self, display: &str) {
        let plural = if self.passes == 1 { "" } else { "es" };
        eprintln!("fixed {display} ({} pass{plural})", self.passes);
    }

    /// Convergence is the clean stop; a cap or cycle means fixes were still
    /// pending, so warn rather than let the leftover findings look like the
    /// fixer simply could not resolve them.
    fn warn_if_unfinished(&self, display: &str) {
        match self.stop {
            fix::Stop::Converged => {}
            fix::Stop::Incomplete => {
                eprintln!("{display}: stopped fixing because evaluation failed");
            }
            fix::Stop::Capped => eprintln!(
                "{display}: stopped fixing after {} passes (pass cap); some fixes may remain",
                self.passes
            ),
            fix::Stop::Cycle => eprintln!(
                "{display}: stopped fixing on a repeated state (conflicting fixes); some fixes may remain"
            ),
        }
    }
}

/// What fixing one input came to, before its findings are reported.
enum Fixing {
    Done {
        format: Format,
        file: FixedFile,
    },
    /// The run was interrupted before this file.
    Cancelled,
    /// The file has no known format, so its check reports why.
    Unsupported,
    Failed(String),
}

/// Apply the configured rules' fixes to each input to a fixed point, then report
/// the findings that survive through the normal baseline and gating path (ADR
/// 0019). `--fix` rewrites changed files in place; `--fix-dry-run` prints a diff
/// and writes nothing. Files are processed sequentially so writes are ordered and
/// a diff is never interleaved with another file's.
///
/// Reporting runs on the fixed source, without rereading disk, so dry-run gates
/// on the same findings `--fix` would leave behind. A fixed finding is gone from
/// that surviving set, so it neither reports nor fails the run; an unfixed finding
/// is baseline-matched and gated exactly as a plain check would do. Applying a fix
/// changes a finding's evidence, so a baselined finding that gets fixed no longer
/// matches its stale entry, since it is resolved, not accepted.
///
/// A rule that compares files needs the fixed text of all of them, so with one the
/// run fixes every file before it reports any.
async fn run_fix(
    context: &Arc<FileContext>,
    inputs: Vec<SelectedInput>,
    tier: fix::Tier,
    dry_run: bool,
) -> Result<RunReport, String> {
    let mut reports = Vec::new();
    if context.file_sets.is_empty() {
        for input in &inputs {
            let fixing = fix_input(context, input, tier, dry_run).await?;
            reports.push(report_input(context, input, fixing).await?);
        }
        return Ok(RunReport::merge_all(reports));
    }
    let cwd = std::env::current_dir().map_err(|error| error.to_string())?;
    let checked = absolute_paths(&inputs)?;
    let mut fixings = Vec::new();
    let mut texts = Vec::new();
    for input in &inputs {
        let fixing = fix_input(context, input, tier, dry_run).await?;
        if let Fixing::Done { file, .. } = &fixing {
            texts.push((cwd.join(&input.0), file.fixed.clone().into_bytes()));
        }
        fixings.push(fixing);
    }
    context.run_file_sets(texts).await?;
    for (input, fixing) in inputs.iter().zip(fixings) {
        reports.push(report_input(context, input, fixing).await?);
    }
    for result in context.unchecked_file_sets(&checked)? {
        reports.push(result.print(false)?);
    }
    Ok(RunReport::merge_all(reports))
}

/// Fix one input, and write it or print its diff.
async fn fix_input(
    context: &Arc<FileContext>,
    (path, _, rules): &SelectedInput,
    tier: fix::Tier,
    dry_run: bool,
) -> Result<Fixing, String> {
    if context.cancel.cancelled() {
        return Ok(Fixing::Cancelled);
    }
    let Ok(format) = context.format(path) else {
        return Ok(Fixing::Unsupported);
    };
    // Model rules declare no fixes and cost budget per pass; loop only the
    // deterministic rules, then re-check with the full set when reporting.
    let deterministic = context.deterministic(rules)?;
    let absolute = std::env::current_dir()
        .map_err(|error| error.to_string())?
        .join(path);
    let input = (path.as_os_str() != "-").then_some(absolute.as_path());
    let result = async {
        let snapshot = if dry_run {
            None
        } else {
            Some(fix_writeback::Snapshot::capture(path)?)
        };
        let fixed = context
            .fix_file(path, &deterministic, tier, format, input)
            .await?;
        if context.cancel.cancelled() {
            return Err("cancelled".into());
        }
        if fixed.changed()
            && let Some(snapshot) = snapshot
        {
            snapshot.write(path, &fixed.original, &fixed.fixed)?;
            if let Some(host) = &context.plugins {
                host.refresh_sources();
            }
            context.checkout.refresh();
        }
        Ok::<_, String>(fixed)
    }
    .await;
    let file = match result {
        Ok(file) => file,
        Err(message) => return Ok(Fixing::Failed(message)),
    };
    let display = path.display().to_string();
    let shown = escape_line(&display);
    if file.changed() {
        if dry_run {
            io::stdout()
                .lock()
                .write_all(
                    fix_writeback::unified_diff(&display, &file.original, &file.fixed).as_bytes(),
                )
                .map_err(|error| error.to_string())?;
        } else {
            file.announce(&shown);
        }
    }
    file.warn_if_unfinished(&shown);
    Ok(Fixing::Done { format, file })
}

/// Report one input after [`fix_input`].
async fn report_input(
    context: &Arc<FileContext>,
    (path, key, rules): &SelectedInput,
    fixing: Fixing,
) -> Result<RunReport, String> {
    let result = match fixing {
        Fixing::Cancelled => FileResult::failed(key, "cancelled".into()),
        Fixing::Unsupported => context.check(path, key, rules).await,
        // An interrupted run starts no more checks.
        Fixing::Failed(message) if context.cancel.cancelled() => FileResult::failed(key, message),
        Fixing::Failed(message) => {
            let mut failed = context.check(path, key, rules).await;
            failed.report.fail(Failure::stage(
                omnicaliber_core::execution::run_results::FailureSubject::Fix,
                message,
            ));
            failed
        }
        Fixing::Done { format, file } => {
            let absolute = std::env::current_dir()
                .map_err(|error| error.to_string())?
                .join(path);
            let input = (path.as_os_str() != "-").then_some(absolute.as_path());
            // Re-check the fixed source with every selected rule so surviving model
            // findings and any newly introduced finding are reported and gated.
            context
                .report_fixed(path, key, format, &file.fixed, rules, input)
                .await?
        }
    };
    result.print(false)
}

/// Files that a rule skipped once the file's type was known, then text that
/// prose rules didn't check. Skips that depend only on the format are reported
/// before the run.
fn coverage_notes(report: &RunReport) -> Vec<String> {
    report
        .artifacts()
        .iter()
        .flat_map(|artifact| {
            let skips = artifact.skipped().iter().map(|skip| {
                format!(
                    "{}: skipped {}: {}",
                    artifact.path(),
                    skip.rule,
                    skip.reason
                )
            });
            let unread = artifact
                .unread()
                .iter()
                .map(|unread| unread.describe(artifact.path()));
            skips.chain(unread).collect::<Vec<_>>()
        })
        .collect()
}

/// Render the combined captured run as one document, with the configured
/// reporter or in a machine-readable format. Returns false when the reporter
/// failed and text replaced its output.
async fn write_aggregate(context: &FileContext, report: &RunReport) -> Result<bool, String> {
    if let Some(reporter) = context.reporter() {
        let filter = context.filter();
        let projected = filter.project(report).map_err(|error| error.to_string())?;
        let rendered = tokio::select! {
            rendered = reporter.render(&projected) => rendered,
            _ = tokio::signal::ctrl_c() => Err("cancelled".into()),
        };
        let mut output = io::stdout().lock();
        if context.verbose {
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
                    output_format::detail(context.verbose),
                )
                .map(|()| false)
                .map_err(|error| error.to_string())
            }
        };
    }
    if let Some(format) = context.output_format.filter(|format| format.is_aggregate()) {
        output_format::write_run(format, &mut io::stdout().lock(), report, context.filter())
            .map_err(|error| error.to_string())?;
    }
    Ok(true)
}

fn worker_count(jobs: Option<u16>, inputs: usize) -> usize {
    jobs.map_or_else(
        || std::thread::available_parallelism().map_or(1, |count| count.get().min(8)),
        usize::from,
    )
    .min(inputs.max(1))
}

type SelectedInput = (PathBuf, String, Selected);
fn select_inputs(
    rules_by_file: Vec<(PathBuf, Selected)>,
    using_baseline: bool,
) -> Result<Vec<SelectedInput>, String> {
    let mut checked = std::collections::HashSet::new();
    let mut inputs = Vec::new();
    for (path, rules) in rules_by_file {
        let key = input_key(&path, using_baseline)?;
        if checked.insert(key.clone()) {
            inputs.push((path, key, rules));
        }
    }
    Ok(inputs)
}

/// The report's name for an input path.
fn input_key(path: &std::path::Path, using_baseline: bool) -> Result<String, String> {
    if using_baseline {
        baseline::file_key(path)
    } else {
        Ok(path.to_string_lossy().into_owned())
    }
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
    Ok(account)
}

/// Under `--plan`, the worker rules that would call models, with how many files
/// each would check. A worker decides its own requests, so nothing can price
/// them without running it.
fn unpriced_rules(
    args: &Arguments,
    host: &omnicaliber_core::plugins::Host,
    rules_by_file: &[(PathBuf, Selected)],
) -> Result<std::collections::BTreeMap<String, usize>, String> {
    let mut files = std::collections::BTreeMap::new();
    for rule in rules_by_file
        .iter()
        .filter(|_| args.plan)
        .flat_map(|(_, rules)| &rules.workers)
    {
        if host.calls_models(rule)? {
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
    if unpriced.is_empty() {
        return;
    }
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

fn write_accounting(
    account: Option<&omnicaliber_core::accounting::Account>,
    planning: bool,
    unpriced: &std::collections::BTreeMap<String, usize>,
    file_sets: &[omnicaliber_core::execution::run_results::FileSetRecord],
    path: Option<&std::path::Path>,
    git_baseline: Option<&git_plan::GitBaseline>,
) -> Result<(), String> {
    if let Some(account) = account {
        let mut report = serde_json::to_value(account.report()?).map_err(|e| e.to_string())?;
        mark_unpriced(&mut report, unpriced);
        if planning && !file_sets.is_empty() {
            report["file_sets"] = serde_json::json!(file_sets);
        }
        if let Some(baseline) = git_baseline {
            report["git_baseline"] = serde_json::json!({"commit": baseline.commit,
                "strategy": "reuse_unchanged_files",
                "assumption": "Prior checks succeeded with identical rules, model, extraction settings, and external dependencies. Savings are hypothetical; no stored results are reused."});
        }
        let report = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
        if planning {
            println!("{report}");
        } else if let Some(path) = path {
            std::fs::write(path, report).map_err(|e| e.to_string())?;
        } else {
            eprintln!("{report}");
        }
    }
    Ok(())
}

/// Load `--project` inputs, falling back to the configuration's `project` file. Project relationships classify
/// records with the base configuration's facets, so this follows rule preparation.
fn read_project_inputs(
    args: &Arguments,
    config: &omnicaliber_core::config::ScopedConfig,
    log: &read_log::ReadLog,
) -> Result<Option<reference_inputs::ReferenceInputs>, String> {
    let configured = config.project_inputs();
    args.project
        .as_deref()
        .or(configured.as_deref())
        .map(|path| reference_inputs::ReferenceInputs::read(path, config, log))
        .transpose()
}

/// The models that one file's check can use.
#[derive(Clone, Default)]
struct FileModels {
    /// Serves rules, and classifies files.
    provider: Option<OpenRouter>,
    /// Only classifies files; present when no rule needs a provider.
    classifier: Option<DeferredModel>,
}

impl FileModels {
    fn for_file(&self, path: &std::path::Path) -> Self {
        let artifact = path.display().to_string();
        Self {
            provider: self
                .provider
                .clone()
                .map(|provider| provider.with_artifact(artifact.clone())),
            classifier: self
                .classifier
                .clone()
                .map(|classifier| classifier.with_artifact(artifact)),
        }
    }

    /// The same models, charging their requests to `account`.
    fn accounted_by(
        &self,
        account: &omnicaliber_core::accounting::Account,
    ) -> Result<Self, String> {
        Ok(Self {
            provider: self
                .provider
                .clone()
                .map(|provider| provider.with_account(account.clone()))
                .transpose()?,
            classifier: self.classifier.clone().map(|classifier| {
                let account = account.clone();
                DeferredModel::new(move || {
                    let (classifier, account) = (classifier.clone(), account.clone());
                    Box::pin(async move { classifier.client().await?.with_account(account) })
                })
            }),
        })
    }
}

struct FileContext {
    /// URL retrieval and issue states, absent where the host performs no network access.
    network: Option<Network>,
    planning: bool,
    format: Option<String>,
    /// Holds the configuration and its extractors, and runs worker rules, the
    /// adapters that `formats` selects, and the reporter. Absent without a
    /// configuration.
    plugins: Option<omnicaliber_core::plugins::Host>,
    models: FileModels,
    /// For files that a Git baseline shows as unchanged.
    reuse_models: FileModels,
    git_baseline: Option<git_plan::GitBaseline>,
    references: Option<reference_inputs::ReferenceInputs>,
    baseline: Mutex<Option<Baseline>>,
    generate_baseline: bool,
    display: omnicaliber_core::reporting::FindingFilter,
    /// Text streams per file; JSON and SARIF serialize the combined report. With
    /// none named, the configured reporter renders it, or text without one.
    output_format: Option<OutputFormat>,
    verbose: bool,
    /// Where `omnicaliber-sync` targets resolve, read afresh each run.
    checkout: linked_files::Checkout,
    /// The rules that compare files, for the whole run.
    file_sets: file_sets::FileSets,
    /// The run's cancellation, such as a superseded watch cycle.
    cancel: Cancellation,
}

/// One file's content, and where it came from.
struct CheckedFile<'a> {
    path: &'a std::path::Path,
    format: Format,
    content: FileInput<'a>,
    /// The absolute path that configuration overrides match; absent for stdin.
    input: Option<&'a std::path::Path>,
    /// Memory that the file's worker rules hold, when it was reserved early.
    admission: Option<omnicaliber_core::plugins::Admission>,
}

struct FileResult {
    report: RunReport,
    output: Vec<u8>,
}
impl Default for FileResult {
    fn default() -> Self {
        Self {
            report: RunReport::new(Vec::new(), false),
            output: Vec::new(),
        }
    }
}
impl FileResult {
    fn failed(path: &str, message: String) -> Self {
        let mut result = Self::default();
        result.report.fail(Failure::stage(
            omnicaliber_core::execution::run_results::FailureSubject::Input,
            message,
        ));
        result.report.identify(path);
        result
    }
    /// Print what kept this result from completing and, unless planning, its
    /// output. Returns the report.
    fn print(self, planning: bool) -> Result<RunReport, String> {
        for error in self.errors() {
            eprintln!("{error}");
        }
        if !planning {
            io::stdout()
                .lock()
                .write_all(&self.output)
                .map_err(|error| error.to_string())?;
        }
        Ok(self.report)
    }
    /// What kept this result from completing, for standard error.
    fn errors(&self) -> Vec<String> {
        report_errors(&self.report)
            .iter()
            .map(|error| escape_lines(error))
            .collect()
    }
    fn record_output(&mut self, rendered: Result<(), String>) {
        if let Err(message) = rendered {
            self.report.fail(Failure::stage(
                omnicaliber_core::execution::run_results::FailureSubject::Output,
                message,
            ));
        }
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
    use server_context::LocatedError;
    let file_sets = report.file_sets().iter().flat_map(|record| {
        record.failures.iter().map(|failure| LocatedError {
            message: format!("{}: {failure}", record.rule),
            span: None,
        })
    });
    report
        .artifacts()
        .iter()
        .flat_map(|artifact| {
            let failures = artifact.failures().iter().filter(|failure| {
                !matches!(
                    &failure.subject,
                    omnicaliber_core::execution::run_results::FailureSubject::Rule(id)
                        if rules.contains(id.as_str())
                )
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

/// One text file's source before and after fixes reached a fixed point (ADR
/// 0019). The source is never written here; the caller decides whether to
/// rewrite the file or present a dry-run diff.
struct FixedFile {
    /// Source before any fix was applied.
    original: String,
    /// Source after fixes reached a fixed point.
    fixed: String,
    /// Number of passes that changed the text.
    passes: usize,
    /// Why the fixed-point loop stopped. `Capped`/`Cycle` mean fixes were still
    /// pending when the loop bailed out, so the caller warns rather than imply a
    /// clean convergence, as the harness and plugin surfaces also surface it.
    stop: fix::Stop,
}

impl FixedFile {
    /// Whether applying fixes changed the source.
    fn changed(&self) -> bool {
        self.original != self.fixed
    }
}

/// Whether `rule` reads the files that the checked file links.
fn is_linked(rule: &Rule) -> bool {
    rule.metadata().analysis() == omnicaliber_core::rules::catalog::Analysis::LinkedSource
}

impl FileContext {
    fn local() -> Self {
        Self {
            network: None,
            planning: false,
            format: None,
            plugins: None,
            models: FileModels::default(),
            reuse_models: FileModels::default(),
            git_baseline: None,
            references: None,
            baseline: Mutex::new(None),
            generate_baseline: false,
            display: omnicaliber_core::reporting::FindingFilter {
                show_accepted: false,
                show_low_confidence: false,
                ..Default::default()
            },
            output_format: Some(OutputFormat::Text),
            verbose: false,
            checkout: linked_files::Checkout::new(std::env::current_dir().unwrap_or_default()),
            file_sets: file_sets::FileSets::default(),
            cancel: Cancellation::default(),
        }
    }

    fn with_options(mut self, args: &Arguments, cancel: Option<Cancellation>) -> Self {
        self.planning = args.plan;
        self.checkout = linked_files::Checkout::new(std::env::current_dir().unwrap_or_default())
            .with_base(args.base.clone())
            .with_format(args.format.as_deref());
        self.format.clone_from(&args.format);
        self.cancel = cancel.unwrap_or_default();
        self.generate_baseline = args.write_baseline.is_some();
        self.display.minimum = args.output.min_severity();
        self.display.show_low_confidence = args.show_low_confidence;
        self.output_format = args.output_format;
        self.verbose = args.verbose;
        self
    }

    /// Take rules, policy, and extractors from `host`, including its decision on
    /// whether to run programs that the configuration names.
    fn set_host(&mut self, host: omnicaliber_core::plugins::Host) {
        self.plugins = Some(host);
    }

    fn config(&self) -> Option<&omnicaliber_core::config::ScopedConfig> {
        self.plugins
            .as_ref()
            .map(omnicaliber_core::plugins::Host::configuration)
    }

    /// Count model calls that reuse an earlier result apart from the others.
    fn set_git_baseline(
        &mut self,
        baseline: Option<git_plan::GitBaseline>,
        account: Option<&omnicaliber_core::accounting::Account>,
    ) -> Result<(), String> {
        if let Some(account) = account.filter(|_| baseline.is_some()) {
            self.reuse_models = self
                .models
                .accounted_by(&account.clone().with_reuse_candidate()?)?;
        }
        self.git_baseline = baseline;
        Ok(())
    }

    /// Let rules call models, until this context's run is cancelled.
    fn use_models(&mut self, models: model_services::ModelServices) {
        self.models.provider = models
            .provider
            .map(|provider| provider.with_cancellation(self.cancel.clone()));
        self.models.classifier = models.classifier.map(|classifier| {
            let cancel = self.cancel.clone();
            DeferredModel::new(move || {
                let (classifier, cancel) = (classifier.clone(), cancel.clone());
                Box::pin(async move { Ok(classifier.client().await?.with_cancellation(cancel)) })
            })
        });
        if let Some(workers) = models.workers {
            self.plugins = self.plugins.take().map(|host| host.with_models(workers));
        }
    }

    /// The plugin host, for a command that always reads a configuration.
    fn host(&self) -> Result<&omnicaliber_core::plugins::Host, String> {
        self.plugins
            .as_ref()
            .ok_or_else(|| "missing configuration".into())
    }

    /// The host that renders this run, when the configuration names a reporter
    /// and the user chose no output format.
    fn reporter(&self) -> Option<&omnicaliber_core::plugins::Host> {
        self.plugins
            .as_ref()
            .filter(|host| self.output_format.is_none() && host.has_reporter())
    }

    fn format(&self, path: &std::path::Path) -> Result<Format, String> {
        match self.config() {
            Some(config) => config.format(self.format.as_deref(), path),
            None => Format::select(self.format.as_deref(), path),
        }
    }

    fn filter(&self) -> omnicaliber_core::reporting::FindingFilter {
        omnicaliber_core::reporting::FindingFilter {
            quiet: self.generate_baseline,
            ..self.display
        }
    }

    /// Effective severity and confidence policy for an input path. Without a
    /// configuration, every rule resolves to its fallback severity.
    fn policy(&self, input: Option<&std::path::Path>) -> Result<FindingPolicy, String> {
        self.config()
            .map(|config| config.finding_policy(input))
            .transpose()
            .map(Option::unwrap_or_default)
    }

    /// The format of a file that should exist. A misspelled path is a missing
    /// file, whatever its extension.
    fn file_format(&self, path: &std::path::Path) -> Result<Format, String> {
        self.format(path)
            .map_err(|error| match std::fs::metadata(path) {
                Ok(_) => error,
                Err(missing) => missing.to_string(),
            })
    }

    async fn check(&self, path: &std::path::Path, key: &str, rules: &Selected) -> FileResult {
        match self.check_inner(path, key, rules).await {
            Ok(result) => result,
            Err(error) => {
                let failed = FileResult::failed(key, error);
                self.with_file_sets(path, key, failed)
            }
        }
    }

    /// Keep what the file-set rules found in a file whose own checks failed.
    fn with_file_sets(
        &self,
        path: &std::path::Path,
        key: &str,
        mut failed: FileResult,
    ) -> FileResult {
        let input = std::env::current_dir().unwrap_or_default().join(path);
        let input = (path.as_os_str() != "-").then_some(input.as_path());
        let found = self.file_set_result(input).and_then(|found| {
            found
                .map(|found| self.finalize_run(path, key, found.into_report(), input))
                .transpose()
        });
        match found {
            Ok(None) => {}
            Ok(Some(found)) => {
                failed.output.extend(found.output);
                failed.report = failed.report.combine(found.report);
            }
            Err(error) => failed.report.fail(Failure::stage(
                omnicaliber_core::execution::run_results::FailureSubject::Input,
                error,
            )),
        }
        failed
    }

    async fn check_inner(
        &self,
        path: &std::path::Path,
        key: &str,
        rules: &Selected,
    ) -> Result<FileResult, String> {
        let format = self.file_format(path)?;
        let unchanged = self
            .git_baseline
            .as_ref()
            .map(|baseline| baseline.unchanged(path))
            .transpose()?
            .unwrap_or(false);
        let models = if unchanged {
            &self.reuse_models
        } else {
            &self.models
        };
        let absolute = std::env::current_dir()
            .map_err(|error| error.to_string())?
            .join(path);
        let input = (path.as_os_str() != "-").then_some(absolute.as_path());
        // A website capture is a directory, so only it skips reading file bytes.
        let capture;
        let bytes;
        let mut admission = None;
        let file = if format.is_capture() {
            capture = website_inputs::load(path)?;
            FileInput::Capture(&capture)
        } else {
            // Reserve memory before reading, so waiting files stay on disk.
            if let Some(host) = self.plugins.as_ref()
                && !rules.workers.is_empty()
                && !self.planning
                && input.is_some()
            {
                admission = Some(host.admit(path, None, &rules.workers, &self.cancel).await);
            }
            bytes = read_bytes(path)?;
            FileInput::Bytes(&bytes)
        };
        self.report_file(
            key,
            rules,
            &models.for_file(path),
            CheckedFile {
                path,
                format,
                content: file,
                input,
                admission,
            },
        )
        .await
    }

    /// Report findings on fixed text with every selected rule, so surviving
    /// model findings and newly introduced ones are gated like a check.
    async fn report_fixed(
        &self,
        path: &std::path::Path,
        key: &str,
        format: Format,
        text: &str,
        rules: &Selected,
        input: Option<&std::path::Path>,
    ) -> Result<FileResult, String> {
        self.report_file(
            key,
            rules,
            &self.models.for_file(path),
            CheckedFile {
                path,
                format,
                content: FileInput::Bytes(text.as_bytes()),
                input,
                admission: None,
            },
        )
        .await
    }

    /// Run the file's rules, then resolve the severity, confidence, and baseline
    /// policy into a reportable [`FileResult`]. The `--fix` paths report findings
    /// on fixed text through this same machinery rather than a parallel reporting
    /// pipeline (ADR 0019).
    async fn report_file(
        &self,
        key: &str,
        rules: &Selected,
        models: &FileModels,
        file: CheckedFile<'_>,
    ) -> Result<FileResult, String> {
        let (path, input) = (file.path, file.input);
        let report = self.lint_file(file, rules, models, None).await?;
        self.finalize_run(path, key, report, input)
    }

    /// Run core's checks of one file with this host's services (ADR 0055). Core
    /// decides the file's type unless `gate` already holds the decision.
    async fn lint_file(
        &self,
        file: CheckedFile<'_>,
        rules: &Selected,
        models: &FileModels,
        gate: Option<&TypeGate>,
    ) -> Result<RunReport, String> {
        let CheckedFile {
            path,
            format,
            content,
            input,
            admission,
        } = file;
        let workers = omnicaliber_core::execution::WorkerInputs {
            rules: &rules.workers,
            path: input,
            admission,
            planning: self.planning,
        };
        let file_sets = self.file_set_result(input)?;
        // Finding the checkout runs Git, so do it only for a rule that reads links.
        let reader = rules
            .builtin
            .iter()
            .any(is_linked)
            .then(|| self.checkout.reader(path, format));
        let linked = reader.as_ref().map(|reader| match reader {
            Ok(reader) => Ok(reader.inputs()),
            Err(message) => Err(message.as_str()),
        });
        let selection = self
            .config()
            .map(|config| config.structured(input))
            .transpose()?
            .unwrap_or(omnicaliber_core::artifacts::structured::Selection::default().compile()?);
        omnicaliber_core::execution::views::lint_file(
            omnicaliber_core::execution::views::FileRequest {
                format,
                input: content,
                rules: &rules.builtin,
                selection: &selection,
                types: self.config().map(|config| FileTypes {
                    config,
                    path: input,
                    gate,
                }),
                linked,
                project: self
                    .references
                    .as_ref()
                    .map(|references| references.project(path)),
                workers: Some(workers),
                left_out: &rules.left_out,
                file_sets: file_sets.as_ref(),
            },
            self.services(models),
            &self.cancel,
        )
        .await
    }

    fn services<'a>(
        &'a self,
        models: &'a FileModels,
    ) -> omnicaliber_core::execution::views::HostServices<'a> {
        omnicaliber_core::execution::views::HostServices {
            provider: models.provider.as_ref(),
            classifier: models.classifier.as_ref(),
            urls: self.network.as_ref().map(|network| &*network.urls),
            issues: self.network.as_ref().map(|network| &*network.issues),
            extractors: self
                .plugins
                .as_ref()
                .map(omnicaliber_core::plugins::Host::extractors),
            plugins: self.plugins.as_ref(),
        }
    }

    /// Decide which of `rules` the file's type lets run, for a caller that needs
    /// the answer before [`Self::lint_file`] or for more than one call.
    async fn type_gate(
        &self,
        (format, content, input): (Format, FileInput<'_>, Option<&std::path::Path>),
        rules: &Selected,
        models: &FileModels,
    ) -> Result<TypeGate, String> {
        let Some(config) = self.config() else {
            return Ok(TypeGate::default());
        };
        let types = FileTypes {
            config,
            path: input,
            gate: None,
        };
        omnicaliber_core::execution::file_type::type_gate(
            types,
            format,
            content,
            rules,
            self.services(models),
        )
        .await
    }

    /// The rules to repeat on each fix pass: those that call no model. The
    /// others are left out, so a directive that they use stays.
    fn deterministic(&self, rules: &Selected) -> Result<Selected, String> {
        Ok(self.split_services(rules)?.0)
    }

    /// Separate the rules that need no host service from those that do.
    fn split_services(&self, rules: &Selected) -> Result<(Selected, Vec<RuleId>), String> {
        let mut kept = Selected {
            left_out: rules.left_out.clone(),
            ..Selected::default()
        };
        let mut others = Vec::new();
        for rule in &rules.builtin {
            if rule.metadata().requires_provider() || rule.metadata().needs_decision_model() {
                others.push(rule.rule_id().clone());
            } else {
                kept.builtin.push(rule.clone());
            }
        }
        for rule in &rules.workers {
            if let Some(host) = &self.plugins
                && !host.calls_models(rule)?
            {
                kept.workers.push(rule.clone());
            } else {
                others.push(rule.id().clone());
            }
        }
        others.extend(rules.file_sets.iter().map(|rule| rule.id().clone()));
        kept.left_out.extend(others.iter().cloned());
        Ok((kept, others))
    }

    /// Apply the given rules' fixes to one text file to a fixed point at the
    /// requested tier, returning the before/after source without writing (ADR
    /// 0019). The loop re-parses and re-runs the rules after each pass so the
    /// validation oracle is re-analysis. Suppression filtering runs inside rule
    /// evaluation, so a suppressed finding never carries a fix here; suppression
    /// precedes fix selection, as the finding-management contract requires. Only
    /// deterministic (non-provider) rules are looped: model rules declare no
    /// fixes, so running them per pass would spend budget without ever changing
    /// the text; any finding they would raise on the fixed text is surfaced by the
    /// caller's final full re-check.
    async fn fix_file(
        &self,
        path: &std::path::Path,
        rules: &Selected,
        tier: fix::Tier,
        format: Format,
        input: Option<&std::path::Path>,
    ) -> Result<FixedFile, String> {
        let bytes = read_bytes(path)?;
        let original =
            String::from_utf8(bytes).map_err(|error| format!("{}: {error}", path.display()))?;
        // Classify once, because a pass rarely changes what kind of file this is.
        // The check of the fixed text classifies it again, and reports the rules
        // that fail here, so they don't stop the others from fixing.
        let content = FileInput::Bytes(original.as_bytes());
        let mut rules = self
            .type_gate((format, content, input), rules, &self.models.for_file(path))
            .await?
            .narrow(rules);
        let mut source = original.clone();
        let mut session = fix::Session::new(&source);
        let stop = loop {
            if self.cancel.cancelled() {
                return Err("cancelled".into());
            }
            let report = self
                .lint_file(
                    CheckedFile {
                        path,
                        format,
                        content: FileInput::Bytes(source.as_bytes()),
                        input,
                        admission: None,
                    },
                    &rules,
                    &FileModels::default(),
                    Some(&TypeGate::default()),
                )
                .await?;
            // Linked-source rules offer no fix, so leaving out one that fails, for
            // example on an unreadable target, lets the others fix. The check of the
            // fixed text reports it.
            if report.completion() != omnicaliber_core::execution::run_results::Completion::Complete
            {
                let completed = |rule: &Rule| {
                    let mut artifacts = report.artifacts().iter();
                    artifacts.any(|artifact| artifact.completed().contains(rule.rule_id()))
                };
                let (failed, others): (Vec<_>, Vec<_>) = rules
                    .builtin
                    .iter()
                    .cloned()
                    .partition(|rule| is_linked(rule) && !completed(rule));
                if !failed.is_empty() {
                    rules.builtin = others;
                    let ids = failed.iter().map(|rule| rule.rule_id().clone());
                    rules.left_out.extend(ids);
                    continue;
                }
            }
            match session
                .step_report(&source, &report, tier)
                .map_err(|error| format!("{}: {error}", path.display()))?
            {
                fix::Step::Applied(next) => source = next,
                fix::Step::Done(stop) => break stop,
            }
        };
        Ok(FixedFile {
            original,
            fixed: source,
            passes: session.passes(),
            stop,
        })
    }

    fn finalize_run(
        &self,
        path: &std::path::Path,
        key: &str,
        mut report: RunReport,
        input: Option<&std::path::Path>,
    ) -> Result<FileResult, String> {
        if self.planning {
            report.mark_planned();
        }
        report.identify(key);
        report.apply_policy(&self.policy(input)?);
        if let Some(baseline) = self
            .baseline
            .lock()
            .map_err(|error| error.to_string())?
            .as_ref()
            && let Err(message) =
                omnicaliber_core::execution::sdk::apply_baseline(&mut report, baseline)
        {
            report.fail(Failure::stage(
                omnicaliber_core::execution::run_results::FailureSubject::Baseline,
                message,
            ));
        }
        let mut result = FileResult {
            report,
            output: Vec::new(),
        };
        if self.generate_baseline
            || result.report.planned()
            || self.output_format.is_some_and(OutputFormat::is_aggregate)
            || self.reporter().is_some()
        {
            return Ok(result);
        }
        if let Some(details) = result.report.details() {
            let rendered = image_extraction::render_details(
                path,
                details,
                result.report.planned(),
                &mut result.output,
            );
            result.record_output(rendered);
        }
        let rendered = (|| {
            for finding in result
                .report
                .artifacts()
                .iter()
                .flat_map(omnicaliber_core::execution::run_results::ArtifactReport::findings)
            {
                if !self.filter().includes(finding) {
                    continue;
                }
                rendering::Renderer {
                    path,
                    detail: output_format::detail(self.verbose),
                    output: &mut result.output,
                }
                .diagnostic(finding)?;
            }
            Ok(())
        })();
        result.record_output(rendered);
        Ok(result)
    }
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

/// What [`prepare_rules`] resolves for one run.
struct PreparedRules {
    /// The files to check, without those that only file-set rules can read.
    by_file: Vec<(PathBuf, Selected)>,
    file_sets: DueFileSets,
    models: model_services::ModelServices,
    host: omnicaliber_core::plugins::Host,
    applicability: applicability::Applicability,
}

/// Select the rules that can check each file, and collect what was skipped.
fn select_rules(
    args: &Arguments,
    host: &omnicaliber_core::plugins::Host,
    due: &DueFileSets,
) -> Result<(Vec<(PathBuf, Selected)>, applicability::Applicability), String> {
    let config = host.configuration();
    let cwd = std::env::current_dir().map_err(|error| error.to_string())?;
    let mut applicability = applicability::Applicability::for_run(due);
    let rules_by_file = args
        .files
        .iter()
        .filter(|path| {
            // Only a file-set rule can read a member with an unknown extension.
            config.format(args.format.as_deref(), path).is_ok()
                || !due.rules.iter().any(|rule| rule.holds(&cwd.join(path)))
        })
        .map(|path| {
            let absolute = cwd.join(path);
            let input = (path.as_os_str() != "-").then_some(absolute.as_path());
            let name = |error| format!("{}: {error}", path.display());
            let rules = config.select(input, &args.selected).map_err(name)?;
            let format = match config.format(args.format.as_deref(), path) {
                Ok(format) => format,
                Err(error) if args.format.is_some() => return Err(name(error)),
                // Checking the file reports the error; the other files still run.
                Err(_) => return Ok((path.clone(), applicability.unreadable())),
            };
            let rules = applicability
                .narrow(host, path, input, format, rules)
                .map_err(name)?;
            Ok((path.clone(), rules))
        })
        .collect::<Result<Vec<_>, String>>()?;
    applicability.require(&args.selected)?;
    Ok((rules_by_file, applicability))
}

/// Prepare each file's rules and their provider. `loaded` is the configuration that discovery
/// already read, so a run uses one version of it and can read it from a pipe.
async fn prepare_rules(
    args: &Arguments,
    loaded: Option<(Config, PathBuf)>,
    account: Option<&omnicaliber_core::accounting::Account>,
    cache: &model_services::SharedCache,
) -> Result<PreparedRules, String> {
    let (config, root) = match loaded {
        Some(loaded) => loaded,
        None => read_config(args)?,
    };
    let providers = model_services::Providers::of(&config);
    let config = config.compile(&composition::registry()?, &root)?;
    let host = omnicaliber_core::plugins::Host::new(
        config,
        omnicaliber_core::extractors::ConfiguredPrograms::Allowed,
    )?
    .with_format(args.format.as_deref())
    // A set can have more members than the run has inputs.
    .with_jobs(worker_count(args.jobs, usize::MAX));
    let file_sets = host.due_file_sets(&file_sets::requested(&args.requested), &args.selected)?;
    let (mut rules_by_file, applicability) = select_rules(args, &host, &file_sets)?;
    // A planning run previews model spend. Rules that need a host service but no
    // model (URL fetching, project relationships) have none to preview, and
    // omnicaliber/url-reachability must not reach the network during a dry run
    // (ADR 0028). Drop those rules under `--plan` so planning stays hermetic;
    // they run normally in a real pass.
    if args.plan {
        for (_, rules) in &mut rules_by_file {
            rules.builtin.retain(|rule| {
                let builtin = rule.metadata();
                !builtin.requires_provider() || builtin.needs_decision_model()
            });
        }
    }
    let access = model_services::ModelAccess::new(args, PathBuf::from("."), account.cloned());
    let selected = rules_by_file.iter().map(|(_, rules)| rules);
    let needs = model_services::Needs::of(&host, selected, &access)?;
    let models = access.connect(&providers, needs, cache).await?;
    Ok(PreparedRules {
        by_file: rules_by_file,
        file_sets,
        models,
        host,
        applicability,
    })
}

fn read_bytes(path: &std::path::Path) -> Result<Vec<u8>, String> {
    if path.as_os_str() == "-" {
        let mut bytes = Vec::new();
        io::stdin()
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        Ok(bytes)
    } else {
        omnicaliber_core::plugins::read_stable(path, u64::MAX)
    }
}

fn validate_baseline_output(args: &Arguments) -> Result<(), String> {
    if let Some(output) = &args.write_baseline {
        // Only `--force-exclude` leaves no files. An empty baseline would erase
        // the recorded findings.
        if args.files.is_empty() {
            return Err("no files were checked, so the baseline was not written".into());
        }
        let output_key = baseline::file_key(output)?;
        for input in &args.files {
            if baseline::file_key(input)? == output_key {
                return Err("baseline output must not overwrite an input file".into());
            }
        }
    }
    Ok(())
}

/// Expand directory and glob arguments into concrete files, then validate the
/// resolved set. Discovery runs first so baseline and format checks see the
/// files a glob or directory selected. An explicit `--format` disables the
/// extension filter so every discovered file is treated as that format. Without
/// `--force-exclude`, literal paths need no configuration here, so `--watch` on
/// named files can start while the configuration is invalid and report it each
/// cycle. Returns the configuration when discovery read it, and whether the
/// arguments cover the whole project.
fn prepare_inputs(args: &mut Arguments) -> Result<(Option<(Config, PathBuf)>, bool), String> {
    let mut loaded = None;
    let mut whole_project = false;
    args.requested.clone_from(&args.files);
    if args.force_exclude || discovery::traverses(&args.files) {
        let (config, root) = read_config(args)?;
        whole_project = unmatched_overrides::covers_project(&args.files, &root);
        args.files = discovery::resolve(
            &args.files,
            &discovery::Filters {
                respect_ignore: !args.no_ignore,
                accepts: &discovery::lintable(config.format_extensions()),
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
            },
        )?;
        loaded = Some((config, root));
    }
    if args.error_on_unmatched_overrides && !whole_project {
        return Err(
            "--error-on-unmatched-overrides requires a directory input that contains the configuration's directory"
                .into(),
        );
    }
    validate_inputs(args)?;
    Ok((loaded, whole_project))
}

fn validate_inputs(args: &Arguments) -> Result<(), String> {
    if (args.baseline.is_some() || args.write_baseline.is_some())
        && args
            .files
            .iter()
            .any(|path| !inputs::is_text(args.format.as_deref(), path))
    {
        return Err(
            "image, PDF, DOCX, audio, and website capture baselines are not supported; adapter evidence can vary between versions"
                .into(),
        );
    }

    if args
        .files
        .iter()
        .filter(|path| path.as_os_str() == "-")
        .count()
        > 1
    {
        return Err("stdin (-) may be supplied only once".into());
    }
    if args.project.is_some() && args.files.iter().any(|path| path.as_os_str() == "-") {
        return Err("project inputs require named files; stdin is not supported".into());
    }
    if args.watch.enabled && args.files.iter().any(|path| path.as_os_str() == "-") {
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
fn validate_fix(args: &Arguments) -> Result<(), String> {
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
    if args.files.iter().any(|path| path.as_os_str() == "-") {
        return Err("fix requires named files; stdin cannot be rewritten".into());
    }
    if args
        .files
        .iter()
        .any(|path| !inputs::is_text(args.format.as_deref(), path))
    {
        return Err(
            "image, PDF, DOCX, audio, and website capture inputs cannot be fixed; there is no editable text source".into(),
        );
    }
    Ok(())
}

/// Network services a composition root shares across its runs.
#[derive(Clone)]
pub(crate) struct Network {
    /// URL retrieval and its managed cache.
    pub(crate) urls: Arc<omnicaliber_core::url_fetch::UrlRetrieval>,
    /// GitHub issue-state lookups and their managed cache (ADR 0054).
    pub(crate) issues: Arc<omnicaliber_core::issue_state::IssueStates>,
}

/// Build the CLI's network services with explicit cache policy.
fn network(args: &Arguments) -> Result<Network, String> {
    network_at(args, std::path::Path::new("."))
}

/// Network services whose caches live under `root`. Both share the decision
/// database; `--no-cache` disables both caches.
fn network_at(args: &Arguments, root: &std::path::Path) -> Result<Network, String> {
    use omnicaliber_core::issue_state::{GitHubTransport, IssueCacheStorage, IssueStates};
    use omnicaliber_core::url_fetch::{CacheStorage, HttpFetcher, UrlRetrieval};
    let database = root.join(&args.cache.cache_dir).join("decisions.sqlite3");
    let (urls, issues) = if args.cache.no_cache {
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
    let args = Arguments::parse();
    // `check` and `suggest` handle Ctrl-C themselves.
    let interrupts = !matches!(args.command, None | Some(plugin_cli::Command::Suggest(_)));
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
    let Loaded { config, root, .. } = read_config_from(args.config.as_deref(), &cwd)?;
    Ok((config, root))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let mut command = <Arguments as clap::CommandFactory>::command();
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

    /// A context whose configuration names `command` for OCR.
    fn ocr_context(
        command: &std::path::Path,
        programs: omnicaliber_core::extractors::ConfiguredPrograms,
    ) -> Result<FileContext, String> {
        let config: omnicaliber_core::config::Config = serde_json::from_value(serde_json::json!({
            "rules": {},
            "extractors": {"image-ocr": {"backend": "command", "command": command}}
        }))
        .map_err(|error| error.to_string())?;
        let config = config.compile(&composition::registry()?, std::path::Path::new("/"))?;
        let mut context = FileContext::local();
        context.set_host(omnicaliber_core::plugins::Host::new(config, programs)?);
        Ok(context)
    }

    #[tokio::test]
    async fn a_host_that_blocks_programs_runs_no_configured_extractor() -> Result<(), String> {
        use omnicaliber_core::extractors::ConfiguredPrograms;
        let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
        let image = directory.path().join("image.png");
        let png = resvg::tiny_skia::Pixmap::new(2, 2)
            .ok_or("pixmap")?
            .encode_png()
            .map_err(|error| error.to_string())?;
        std::fs::write(&image, png).map_err(|error| error.to_string())?;
        let started = directory.path().join("started");
        let ocr = directory.path().join("ocr");
        crate::test_common::write_executable(
            &ocr,
            &format!("#!/bin/sh\n: > '{}'\nexit 1\n", started.display()),
        );
        let rules = Selected {
            builtin: vec![crate::test_common::rule(
                "omnicaliber/no-em-dash",
                serde_json::json!({}),
            )],
            ..Selected::default()
        };

        let blocked = ocr_context(&ocr, ConfiguredPrograms::Blocked { hint: "ask" })?;
        let result = blocked.check(&image, "image.png", &rules).await;
        assert!(!started.exists());
        assert_eq!(result.report.exit_code(), 2);
        let errors = format!("{:?}", result.errors());
        assert!(
            errors.contains("extractors.image-ocr names a program, which isn't run here; ask"),
            "{errors}"
        );

        // The same configuration does start the program in a host that allows it.
        let allowed = ocr_context(&ocr, ConfiguredPrograms::Allowed)?;
        allowed.check(&image, "image.png", &rules).await;
        assert!(started.exists());
        Ok(())
    }

    #[tokio::test]
    async fn visual_failure_preserves_completed_ocr_findings() -> Result<(), String> {
        let path =
            std::env::temp_dir().join(format!("lint-visual-partial-{}.png", std::process::id()));
        // A valid image, so OCR runs while the visual rule fails without a provider.
        let png = resvg::tiny_skia::Pixmap::new(2, 2)
            .ok_or("pixmap")?
            .encode_png()
            .map_err(|error| error.to_string())?;
        std::fs::write(&path, png).map_err(|error| error.to_string())?;
        let ocr = std::env::temp_dir().join(format!("lint-visual-ocr-{}", std::process::id()));
        write_ocr_command(&ocr);
        let context = ocr_context(
            &ocr,
            omnicaliber_core::extractors::ConfiguredPrograms::Allowed,
        )?;
        let result = context
            .check(
                &path,
                "image.png",
                &Selected {
                    builtin: vec![
                        crate::test_common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
                        crate::test_common::rule(
                            "omnicaliber/image-visual-jev",
                            serde_json::json!({}),
                        ),
                    ],
                    ..Selected::default()
                },
            )
            .await;
        std::fs::remove_file(path).map_err(|error| error.to_string())?;
        std::fs::remove_file(ocr).map_err(|error| error.to_string())?;
        assert_eq!(result.report.exit_code(), 2);
        assert_eq!(result.errors().len(), 1);
        assert!(String::from_utf8_lossy(&result.output).contains("omnicaliber/no-em-dash"));
        assert!(
            String::from_utf8_lossy(&result.output).contains("pixels x=0 y=0 width=20 height=10")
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
            rule_id: omnicaliber_core::rule_id::RuleId::from_static("omnicaliber/image-alt-jev"),
            finding_code: Some("unrelated-alt"),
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
                omnicaliber_core::reporting::FindingFilter::default(),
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
