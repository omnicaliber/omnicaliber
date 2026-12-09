//! Command-line runner for text documents and raster images.
use std::{
    io::{self, Read, Write},
    path::PathBuf,
    process::ExitCode,
    sync::{Arc, Mutex},
};

use clap::Parser;
use futures_util::{StreamExt, stream};

mod composition;

#[cfg(test)]
#[path = "../../tests/common/mod.rs"]
mod test_common;

mod baseline;
mod baseline_diff;
mod describe_cli;
mod discovery;
mod fix_writeback;
mod git_plan;
mod image_extraction;
mod inputs;
mod lsp;
mod mcp;
mod output_format;
mod pdf;
mod plugin_cli;
mod suggest;
mod watch;
mod website_inputs;
use inputs::{Format, FormatOptions, InputDocument, LoadedInput};
use omnicaliber_core::cancellation::Cancellation;
use omnicaliber_core::ocr::{CommandBackend, OcrBackend, Tesseract};
use output_format::OutputFormat;
#[cfg(test)]
mod policy_tests;
mod reference_inputs;
mod rendering;
use omnicaliber_core::finding_management::baseline::Baseline;

use omnicaliber_core::{
    Severity,
    config::Config,
    decisions::{Dialect, OpenRouter, PARALLEL_DECISIONS_ENDPOINT},
    execution::{
        fix,
        run_results::{Failure, RunReport},
    },
    finding_management::FindingPolicy,
    rules::Rule,
};

/// Check Markdown, HTML, SVG, PNG, and JPEG with the configured rules.
#[derive(Parser)]
#[command(
    name = "omnicaliber",
    subcommand_negates_reqs = true,
    args_conflicts_with_subcommands = true,
    version,
    after_help = "Without --config, reads omnicaliber.json or omnicaliber.json5 in the current directory.
If both exist, use --config to choose one.
Otherwise runs the recommended rules: omnicaliber/no-em-dash and omnicaliber/unused-suppression. Frequency checking requires a configured limit.
Use --list-rules to list rule IDs and --explain <RULE> to print a rule's documentation.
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
    /// Write the run ledger as JSON, including partial failures.
    #[arg(long, requires = "budget", value_name = "FILE.json")]
    accounting_report: Option<PathBuf>,
    /// Read credentials from this dotenv file instead of .env in the current directory.
    #[arg(long, conflicts_with = "no_env_file")]
    env_file: Option<PathBuf>,
    /// Ignore dotenv files; read credentials only from the process environment.
    #[arg(long)]
    no_env_file: bool,
    #[command(flatten)]
    cache: CacheArguments,
    /// Run only these enabled rules; repeat or separate IDs with commas.
    #[arg(long = "rule", value_name = "ID", value_delimiter = ',', value_parser = clap::builder::NonEmptyStringValueParser::new())]
    selected: Vec<String>,
    /// Check file and symbolic references using projects declared in this JSON file.
    #[arg(long, value_name = "FILE.json")]
    references: Option<PathBuf>,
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
    /// Hide findings whose resolved severity is below this level. A view filter
    /// only: it never changes which rules run or the exit status.
    #[arg(long, value_enum, value_name = "LEVEL")]
    min_severity: Option<MinSeverity>,
    /// Show only error-severity findings; sugar for --min-severity error.
    #[arg(long, conflicts_with = "min_severity")]
    quiet: bool,
    /// Apply safe fixes in place and re-check, rewriting changed files (ADR 0019).
    #[arg(long)]
    fix: bool,
    /// Compute fixes and print a unified diff without writing any file (ADR 0019).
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
    /// Override input format detection, including for stdin (Markdown by default).
    #[arg(long, value_parser = inputs::format_parser())]
    format: Option<Format>,
    /// Serialization of the findings: text (default), json, or sarif. A view
    /// only: it never changes which rules run, the baseline, or the exit status.
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    output_format: OutputFormat,
    /// Show finding execution attribution in text output.
    #[arg(long)]
    verbose: bool,
    /// When expanding directory and glob inputs, do not read .gitignore or
    /// .ignore files. Hidden files and symlinks are still skipped.
    #[arg(long)]
    no_ignore: bool,
    #[command(flatten)]
    extraction: image_extraction::Options,
    #[command(flatten)]
    pdf: pdf::Options,
    /// External OCR adapter executable; receives image stdin and returns JSON.
    #[arg(long, value_name = "EXECUTABLE")]
    ocr_command: Option<PathBuf>,
    /// OCR language (Tesseract uses installed data, for example eng or eng+fra).
    #[arg(long, default_value = "eng")]
    ocr_language: String,
    /// OCR process deadline in seconds, including input and output transfer.
    #[arg(long, default_value_t = 60, value_parser = clap::value_parser!(u64).range(1..=86400))]
    ocr_timeout_seconds: u64,
    /// Maximum files checked in parallel; defaults to available CPUs, capped at 8.
    #[arg(long, value_parser = clap::value_parser!(u16).range(1..=256))]
    jobs: Option<u16>,
    #[command(flatten)]
    watch: WatchArguments,
    /// Markdown, JSON, JSONL, CSV, YAML, HTML, SVG, EML, PDF, DOCX, PNG, or JPEG files; use - to read stdin once.
    #[arg(value_name = "FILE", required_unless_present_any = ["list_rules", "explain"])]
    files: Vec<PathBuf>,
}

/// Minimum severity to display, selectable on the command line.
#[derive(Clone, Copy, Debug, clap::ValueEnum)]
enum MinSeverity {
    Info,
    Warning,
    Error,
}

impl From<MinSeverity> for Severity {
    fn from(level: MinSeverity) -> Self {
        match level {
            MinSeverity::Info => Self::Info,
            MinSeverity::Warning => Self::Warning,
            MinSeverity::Error => Self::Error,
        }
    }
}

impl Arguments {
    /// Lowest severity shown. `--quiet` is sugar for `--min-severity error`;
    /// absent both, the floor is `info`, so every reportable finding is shown.
    fn min_severity(&self) -> Severity {
        if self.quiet {
            Severity::Error
        } else {
            self.min_severity.map_or(Severity::Info, Severity::from)
        }
    }
}

/// Controls for persisted remote judgments and URL observations.
#[derive(clap::Args)]
struct CacheArguments {
    /// Bypass decision and URL caching, including concurrent request coalescing.
    #[arg(long)]
    no_cache: bool,
    /// Directory for cached decisions and URL observations, relative to the working directory.
    #[arg(long, default_value = ".omnicaliber-cache", value_name = "DIR")]
    cache_dir: PathBuf,
    /// Maximum age of cached decisions in seconds, up to one year.
    #[arg(long, default_value_t = 1_209_600, value_parser = clap::value_parser!(u64).range(1..=31_536_000))]
    cache_ttl_seconds: u64,
    /// Change this value to invalidate answers after a model alias changes.
    #[arg(long, default_value = "default", value_parser = clap::builder::NonEmptyStringValueParser::new())]
    cache_namespace: String,
}

/// Controls for the re-run-on-change watch loop.
#[derive(clap::Args)]
struct WatchArguments {
    /// Re-run the per-file checks whenever a watched input or the config changes.
    #[arg(long = "watch", conflicts_with_all = ["plan", "budget", "accounting_report", "git_baseline", "write_baseline"])]
    enabled: bool,
    /// Coalesce a burst of filesystem events for this many milliseconds before re-running.
    #[arg(long = "watch-debounce-ms", requires = "enabled", default_value_t = 250, value_parser = clap::value_parser!(u64).range(0..=60_000))]
    debounce_ms: u64,
    /// Poll for changes instead of using native events, for Docker binds or network drives.
    #[arg(long = "watch-poll", requires = "enabled")]
    poll: bool,
}

fn ocr_backend(
    command: Option<PathBuf>,
    seconds: u64,
    cancel: Option<Cancellation>,
) -> Box<dyn OcrBackend + Send + Sync> {
    let timeout = std::time::Duration::from_secs(seconds);
    if let Some(path) = command {
        let backend = CommandBackend::new(path).with_timeout(timeout);
        Box::new(if let Some(cancel) = cancel {
            backend.with_cancellation(cancel)
        } else {
            backend
        })
    } else {
        let backend = Tesseract::default().with_timeout(timeout);
        Box::new(if let Some(cancel) = cancel {
            backend.with_cancellation(cancel)
        } else {
            backend
        })
    }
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
    }
}

/// Print a rule's documentation. Unknown IDs fail so the CLI exits with status 2.
fn print_rule_explanation(id: &str) -> Result<(), String> {
    let registry = composition::registry()?;
    let rule = registry
        .get(id)
        .ok_or_else(|| format!("unknown rule: {id}; run --list-rules to see the built-in IDs"))?
        .metadata();
    let docs = rule.docs();
    let mut facts = format!(
        "{} severity, {}",
        rule.default_severity().id(),
        analysis_label(rule.analysis()),
    );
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

async fn run_subcommand(
    command: plugin_cli::Command,
    urls: Arc<omnicaliber_core::url_fetch::UrlRetrieval>,
) -> Result<u8, String> {
    match command {
        plugin_cli::Command::BaselineDiff(options) => baseline_diff::run(&options),
        plugin_cli::Command::Plugins(options) => plugin_cli::run(options, urls).await,
        plugin_cli::Command::Mcp(options) => mcp::run(options, urls).await,
        plugin_cli::Command::Describe(options) => describe_cli::run(options),
        plugin_cli::Command::Suggest(options) => suggest::run(options).await,
        plugin_cli::Command::Server(options) => lsp::run(options).await,
    }
}

async fn run(mut args: Arguments) -> Result<u8, String> {
    let urls = url_retrieval(&args)?;
    if let Some(command) = args.command.take() {
        return run_subcommand(command, urls).await;
    }
    if let Some(result) = rule_query(&args) {
        return result;
    }
    prepare_inputs(&mut args)?;
    validate_fix(&args)?;
    if args.watch.enabled {
        return watch::run(args, urls).await;
    }
    let references = args
        .references
        .as_deref()
        .map(reference_inputs::ReferenceInputs::read)
        .transpose()?;
    let git_baseline = args
        .git_baseline
        .as_deref()
        .map(git_plan::GitBaseline::resolve)
        .transpose()?;
    let account = read_account(&args)?;
    let (rules_by_file, provider, config) =
        prepare_rules(&args, account.as_ref(), &mut None).await?;
    let using_baseline = args.baseline.is_some() || args.write_baseline.is_some();
    if using_baseline && args.files.iter().any(|path| path.as_os_str() == "-") {
        return Err("baselines require named files; stdin is not supported".into());
    }
    let baseline = args.baseline.as_deref().map(baseline::read).transpose()?;
    validate_baseline_output(&args)?;
    let inputs = select_inputs(&args, rules_by_file, using_baseline)?;
    let jobs = worker_count(args.jobs, inputs.len());
    let min_severity = args.min_severity();
    let context = Arc::new(FileContext {
        urls: Some(urls),
        planning: args.plan,
        config: Some(config),
        format: args.format,
        language: args.ocr_language,
        backend: ocr_backend(args.ocr_command, args.ocr_timeout_seconds, None),
        extractor: args.extraction.backend(None),
        pdf_text: args.pdf.backend(None),
        reuse_provider: provider
            .as_ref()
            .zip(account.as_ref())
            .filter(|_| git_baseline.is_some())
            .map(|(p, a)| p.clone().with_account(a.clone().with_reuse_candidate()?))
            .transpose()?,
        git_baseline,
        provider,
        references,
        baseline: Mutex::new(baseline),
        generate_baseline: args.write_baseline.is_some(),
        display: omnicaliber_core::reporting::FindingFilter {
            minimum: min_severity,
            show_low_confidence: args.show_low_confidence,
            show_accepted: false,
            ..Default::default()
        },
        output_format: args.output_format,
        verbose: args.verbose,
    });
    let report = if args.fix || args.fix_dry_run {
        let tier = if args.unsafe_fixes {
            fix::Tier::Unsafe
        } else {
            fix::Tier::Safe
        };
        run_fix(&context, inputs, tier, args.fix_dry_run).await?
    } else {
        run_inputs(&context, inputs, jobs, args.plan).await?
    };
    if !args.plan {
        write_aggregate(&context, &report)?;
    }
    write_accounting(
        account.as_ref(),
        args.plan,
        args.accounting_report.as_deref(),
        context.git_baseline.as_ref(),
    )?;
    let finalized =
        omnicaliber_core::execution::sdk::finish_report(report, None, context.generate_baseline)?;
    if let Some(message) = &finalized.baseline_error {
        eprintln!("baseline: {message}");
    }
    if let (Some(path), Some(generated)) = (args.write_baseline, &finalized.baseline) {
        baseline::write(generated, &path)?;
    }
    Ok(finalized.exit_code())
}

/// Check inputs with bounded concurrency and combine their captured reports.
/// Text streams per file; machine formats serialize the combined run.
async fn run_inputs(
    context: &Arc<FileContext>,
    inputs: Vec<SelectedInput>,
    jobs: usize,
    plan: bool,
) -> Result<RunReport, String> {
    // Start work only when polled; ordered buffering bounds active files and backlog.
    let mut pending = stream::iter(inputs.into_iter().map(|(path, key, rules)| {
        let context = Arc::clone(context);
        async move {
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
    let mut report = RunReport::new(Vec::new(), false);
    while let Some(result) = pending.next().await {
        for error in result.errors() {
            eprintln!("{error}");
        }
        if !plan {
            io::stdout()
                .lock()
                .write_all(&result.output)
                .map_err(|error| error.to_string())?;
        }
        report = report.merge(result.report);
    }
    Ok(report)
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
async fn run_fix(
    context: &Arc<FileContext>,
    inputs: Vec<SelectedInput>,
    tier: fix::Tier,
    dry_run: bool,
) -> Result<RunReport, String> {
    let cwd = std::env::current_dir().map_err(|error| error.to_string())?;
    let mut report = RunReport::new(Vec::new(), false);
    for (path, key, rules) in inputs {
        let format = Format::select(context.format, &path);
        // Model rules declare no fixes and cost budget per pass; loop only the
        // deterministic rules, then re-check with the full set when reporting.
        let deterministic: Vec<Rule> = rules
            .iter()
            .filter(|rule| !rule.metadata().requires_provider())
            .cloned()
            .collect();
        let absolute = cwd.join(&path);
        let input = (path.as_os_str() != "-").then_some(absolute.as_path());
        let result = async {
            let snapshot = if dry_run {
                None
            } else {
                Some(fix_writeback::Snapshot::capture(&path)?)
            };
            let fixed = context
                .fix_file(&path, &deterministic, tier, format, input)
                .await?;
            if fixed.changed()
                && let Some(snapshot) = snapshot
            {
                snapshot.write(&path, &fixed.original, &fixed.fixed)?;
            }
            Ok::<_, String>(fixed)
        }
        .await;
        let fixed = match result {
            Ok(fixed) => fixed,
            Err(message) => {
                let mut failed = context.check(&path, &key, &rules).await;
                failed.report.fail(Failure {
                    extension: "fix".into(),
                    message,
                });
                for error in failed.errors() {
                    eprintln!("{error}");
                }
                io::stdout()
                    .lock()
                    .write_all(&failed.output)
                    .map_err(|error| error.to_string())?;
                report = report.merge(failed.report);
                continue;
            }
        };
        let display = path.display().to_string();
        if fixed.changed() {
            if dry_run {
                io::stdout()
                    .lock()
                    .write_all(
                        plugin_cli::unified_diff(&display, &fixed.original, &fixed.fixed)
                            .as_bytes(),
                    )
                    .map_err(|error| error.to_string())?;
            } else {
                let plural = if fixed.passes == 1 { "" } else { "es" };
                eprintln!("fixed {display} ({} pass{plural})", fixed.passes);
            }
        }
        // Convergence is the clean stop; a cap or cycle means fixes were still
        // pending, so warn rather than let the leftover findings below look like
        // the fixer simply could not resolve them.
        match fixed.stop {
            fix::Stop::Converged => {}
            fix::Stop::Incomplete => {
                eprintln!("{display}: stopped fixing because evaluation failed");
            }
            fix::Stop::Capped => eprintln!(
                "{display}: stopped fixing after {} passes (pass cap); some fixes may remain",
                fixed.passes
            ),
            fix::Stop::Cycle => eprintln!(
                "{display}: stopped fixing on a repeated state (conflicting fixes); some fixes may remain"
            ),
        }
        // Re-check the fixed source with every selected rule so surviving model
        // findings and any newly introduced finding are reported and gated.
        let scoped = context
            .provider
            .as_ref()
            .map(|client| client.clone().with_artifact(display.clone()));
        let loaded = LoadedInput::Text(fixed.fixed);
        let result = context
            .report_loaded(&path, &key, &loaded, &rules, scoped.as_ref(), input)
            .await?;
        for error in result.errors() {
            eprintln!("{error}");
        }
        io::stdout()
            .lock()
            .write_all(&result.output)
            .map_err(|error| error.to_string())?;
        report = report.merge(result.report);
    }
    Ok(report)
}

/// Render the combined captured run as one machine-readable document.
fn write_aggregate(context: &FileContext, report: &RunReport) -> Result<(), String> {
    if context.output_format.is_aggregate() {
        output_format::write_run(
            context.output_format,
            &mut io::stdout().lock(),
            report,
            context.filter(),
        )
        .map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn worker_count(jobs: Option<u16>, inputs: usize) -> usize {
    jobs.map_or_else(
        || std::thread::available_parallelism().map_or(1, |count| count.get().min(8)),
        usize::from,
    )
    .min(inputs.max(1))
}

type SelectedInput = (PathBuf, String, Vec<Rule>);
fn select_inputs(
    args: &Arguments,
    rules_by_file: Vec<Vec<Rule>>,
    using_baseline: bool,
) -> Result<Vec<SelectedInput>, String> {
    let mut checked = std::collections::HashSet::new();
    let mut inputs = Vec::new();
    for (path, rules) in args.files.iter().cloned().zip(rules_by_file) {
        let key = if using_baseline {
            baseline::file_key(&path)?
        } else {
            path.to_string_lossy().into_owned()
        };
        if checked.insert(key.clone()) {
            inputs.push((path, key, rules));
        }
    }
    Ok(inputs)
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

fn write_accounting(
    account: Option<&omnicaliber_core::accounting::Account>,
    planning: bool,
    path: Option<&std::path::Path>,
    git_baseline: Option<&git_plan::GitBaseline>,
) -> Result<(), String> {
    if let Some(account) = account {
        let mut report = serde_json::to_value(account.report()?).map_err(|e| e.to_string())?;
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

struct FileContext {
    urls: Option<Arc<omnicaliber_core::url_fetch::UrlRetrieval>>,
    planning: bool,
    config: Option<omnicaliber_core::config::ScopedConfig>,
    format: Option<Format>,
    language: String,
    backend: Box<dyn OcrBackend + Send + Sync>,
    extractor: Box<dyn omnicaliber_core::image_extraction::ImageExtractor + Send + Sync>,
    pdf_text: omnicaliber_core::pdf_text::Poppler,
    provider: Option<OpenRouter>,
    reuse_provider: Option<OpenRouter>,
    git_baseline: Option<git_plan::GitBaseline>,
    references: Option<reference_inputs::ReferenceInputs>,
    baseline: Mutex<Option<Baseline>>,
    generate_baseline: bool,
    display: omnicaliber_core::reporting::FindingFilter,
    /// Text streams per file; JSON and SARIF serialize the combined report.
    output_format: OutputFormat,
    verbose: bool,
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
        result.report.fail(Failure {
            extension: "input".into(),
            message,
        });
        result.report.identify(path, "failed-input");
        result
    }
    fn errors(&self) -> Vec<String> {
        report_errors(&self.report)
    }
    fn record_output(&mut self, rendered: Result<(), String>) {
        if let Err(message) = rendered {
            self.report.fail(Failure {
                extension: "output".into(),
                message,
            });
        }
    }
}
fn report_errors(report: &RunReport) -> Vec<String> {
    report
        .artifacts()
        .iter()
        .flat_map(|artifact| {
            artifact.failures().iter().map(|failure| {
                format!(
                    "{}: {}: {}",
                    artifact.path(),
                    failure.extension,
                    failure.message
                )
            })
        })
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

impl FileContext {
    fn filter(&self) -> omnicaliber_core::reporting::FindingFilter {
        omnicaliber_core::reporting::FindingFilter {
            quiet: self.generate_baseline,
            ..self.display
        }
    }

    /// Effective severity and confidence policy for an input path. Without a
    /// configuration (unit tests) every rule resolves to its fallback severity.
    fn policy(&self, input: Option<&std::path::Path>) -> Result<FindingPolicy, String> {
        self.config
            .as_ref()
            .map(|config| config.finding_policy(input))
            .transpose()
            .map(Option::unwrap_or_default)
    }

    async fn check(&self, path: &std::path::Path, key: &str, rules: &[Rule]) -> FileResult {
        match self.check_inner(path, key, rules).await {
            Ok(result) => result,
            Err(error) => FileResult::failed(key, error),
        }
    }

    async fn check_visual_image(
        &self,
        path: &std::path::Path,
        key: &str,
        rules: &[Rule],
        provider: Option<&OpenRouter>,
    ) -> Result<FileResult, String> {
        let report = omnicaliber_core::execution::lint_image(
            read_bytes(path)?,
            rules,
            self.backend.as_ref(),
            &self.language,
            provider,
        )
        .await;
        let absolute = std::env::current_dir()
            .map_err(|error| error.to_string())?
            .join(path);
        let input = (path.as_os_str() != "-").then_some(absolute.as_path());
        self.finalize_run(
            path,
            key,
            report,
            input,
            &omnicaliber_core::execution::evaluation_identity(rules),
        )
    }

    async fn check_inner(
        &self,
        path: &std::path::Path,
        key: &str,
        rules: &[Rule],
    ) -> Result<FileResult, String> {
        let format = Format::select(self.format, path);
        let unchanged = self
            .git_baseline
            .as_ref()
            .map(|baseline| baseline.unchanged(path))
            .transpose()?
            .unwrap_or(false);
        let provider = if unchanged {
            self.reuse_provider.as_ref()
        } else {
            self.provider.as_ref()
        };
        let scoped =
            provider.map(|client| client.clone().with_artifact(path.display().to_string()));
        let provider = scoped.as_ref();
        if matches!(format, Format::Pdf) {
            return self.check_pdf(path, key, rules, provider).await;
        }
        if matches!(format, Format::Docx) {
            return self.check_embedded_images(path, rules, provider).await;
        }
        if matches!(format, Format::Image)
            && rules.iter().any(|rule| {
                rule.metadata().analysis()
                    == omnicaliber_core::rules::catalog::Analysis::ImagePixels
            })
        {
            return self.check_visual_image(path, key, rules, provider).await;
        }
        let source = read_source(path, format, &self.language, self.backend.as_ref(), rules)?;
        let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
        let absolute = cwd.join(path);
        let input = (path.as_os_str() != "-").then_some(absolute.as_path());
        self.report_loaded(path, key, &source, rules, provider, input)
            .await
    }

    /// Parse an in-memory loaded input, run the configured rules, and resolve the
    /// severity/confidence/baseline policy into a reportable [`FileResult`].
    /// Factored out of [`Self::check_inner`] so the `--fix` path can report the
    /// findings surviving on fixed text through the same baseline and gating
    /// machinery, rather than a parallel reporting pipeline (ADR 0019).
    async fn report_loaded(
        &self,
        path: &std::path::Path,
        key: &str,
        source: &LoadedInput,
        rules: &[Rule],
        provider: Option<&OpenRouter>,
        input: Option<&std::path::Path>,
    ) -> Result<FileResult, String> {
        let format = Format::select(self.format, path);
        let document = inputs::parse_document(source, rules, format)?;
        let report = self
            .evaluate(path, &document, rules, provider, input)
            .await?;
        self.finalize_run(
            path,
            key,
            report,
            input,
            &omnicaliber_core::execution::evaluation_identity(rules),
        )
    }

    /// Select field and reference inputs before dispatching through core execution.
    async fn evaluate(
        &self,
        path: &std::path::Path,
        document: &InputDocument<'_>,
        rules: &[Rule],
        provider: Option<&OpenRouter>,
        input: Option<&std::path::Path>,
    ) -> Result<RunReport, String> {
        let selection = self
            .config
            .as_ref()
            .map(|config| config.structured(input))
            .transpose()?
            .unwrap_or(omnicaliber_core::artifacts::structured::Selection::default().compile()?);
        let reference_inputs = match (document, &self.references) {
            (InputDocument::Markdown(document), Some(references)) => {
                Some(references.prepare(path, document))
            }
            _ => None,
        };
        let reference_check = reference_inputs
            .as_ref()
            .and_then(|result| result.as_ref().ok())
            .map(
                |(from, occurrences, resolver)| omnicaliber_core::execution::ReferenceCheck {
                    from,
                    occurrences,
                    resolver: *resolver,
                },
            );
        let mut report = document
            .lint(
                rules,
                omnicaliber_core::execution::Services {
                    provider,
                    urls: self.urls.as_deref(),
                },
                &selection,
                reference_check,
                &Cancellation::default(),
            )
            .await;
        if let Some(Err(message)) = reference_inputs {
            report.fail(Failure {
                extension: "omnicaliber/references-exist".into(),
                message,
            });
        }
        Ok(report)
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
        rules: &[Rule],
        tier: fix::Tier,
        format: Format,
        input: Option<&std::path::Path>,
    ) -> Result<FixedFile, String> {
        let bytes = read_bytes(path)?;
        let original =
            String::from_utf8(bytes).map_err(|error| format!("{}: {error}", path.display()))?;
        let mut source = original.clone();
        let mut session = fix::Session::new(&source);
        let stop = loop {
            let loaded = LoadedInput::Text(source.clone());
            let document = inputs::parse_document(&loaded, rules, format)?;
            let report = self.evaluate(path, &document, rules, None, input).await?;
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
        semantics: &str,
    ) -> Result<FileResult, String> {
        if self.planning {
            report.mark_planned();
        }
        report.identify(key, semantics);
        report.apply_policy(&self.policy(input)?);
        if let Some(baseline) = self
            .baseline
            .lock()
            .map_err(|error| error.to_string())?
            .as_ref()
            && let Err(message) =
                omnicaliber_core::execution::sdk::apply_baseline(&mut report, baseline)
        {
            report.fail(Failure {
                extension: "baseline".into(),
                message,
            });
        }
        let mut result = FileResult {
            report,
            output: Vec::new(),
        };
        if self.generate_baseline || result.report.planned() || self.output_format.is_aggregate() {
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
                    verbose: self.verbose,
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

async fn prepare_rules(
    args: &Arguments,
    account: Option<&omnicaliber_core::accounting::Account>,
    cache: &mut Option<omnicaliber_core::decision_cache::DecisionCache>,
) -> Result<
    (
        Vec<Vec<Rule>>,
        Option<OpenRouter>,
        omnicaliber_core::config::ScopedConfig,
    ),
    String,
> {
    let (config, root) = read_config(args)?;
    let provider_config = config.decisions.clone();
    let parallel_config = config.parallel.clone();
    let config = config.compile(&composition::registry()?, &root)?;
    let cwd = std::env::current_dir().map_err(|error| error.to_string())?;
    let rules_by_file = args
        .files
        .iter()
        .map(|path| {
            let absolute = cwd.join(path);
            let input = (path.as_os_str() != "-").then_some(absolute.as_path());
            let rules = config
                .select(input, &args.selected)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            Format::select(args.format, path)
                .validate(
                    &rules,
                    args.references.is_some(),
                    config.structured(input)?.has_fields(),
                )
                .map_err(|error| format!("{}: {error}", path.display()))?;
            Ok::<_, String>(rules)
        })
        .collect::<Result<Vec<_>, _>>()?;
    // A planning run previews model spend; a remote-but-not-model rule
    // (omnicaliber/url-reachability) has none to preview and must not reach the network
    // during a dry run (ADR 0028). Drop those rules under `--plan` so planning
    // stays hermetic; they run normally in a real pass.
    let rules_by_file: Vec<Vec<Rule>> = if args.plan {
        rules_by_file
            .into_iter()
            .map(|rules| {
                rules
                    .into_iter()
                    .filter(|rule| {
                        let builtin = rule.metadata();
                        !builtin.requires_provider() || builtin.needs_decision_model()
                    })
                    .collect()
            })
            .collect()
    } else {
        rules_by_file
    };
    // Gate on the decision model specifically, not on remote work in general:
    // omnicaliber/url-reachability is remote but fetches through an installed UrlFetcher, so
    // it must not force an OPENROUTER_API_KEY (ADR 0028).
    let provider = if rules_by_file
        .iter()
        .flatten()
        .any(|rule| rule.metadata().needs_decision_model())
    {
        let key = if !provider_config.requires_key() {
            String::new()
        } else if args.plan {
            "planning-only".into()
        } else {
            api_key(args)?
        };
        let mut provider = provider_config.build(&key)?;
        if !args.cache.no_cache && !args.plan {
            // Opened once and reused across watch cycles so the warm in-memory
            // layer survives; a fresh invocation still finds the same SQLite file.
            if cache.is_none() {
                *cache = Some(
                    omnicaliber_core::decision_cache::DecisionCache::open(
                        args.cache.cache_dir.join("decisions.sqlite3"),
                        std::time::Duration::from_secs(args.cache.cache_ttl_seconds),
                        &args.cache.cache_namespace,
                    )
                    .await?,
                );
            }
            if let Some(cache) = cache.clone() {
                provider = provider.with_cache(cache);
            }
        }
        if let Some(account) = account {
            provider = provider.with_account(account.clone())?;
        }
        // Attach the web-grounded verifier only when an omnicaliber/fact-check rule selects
        // `parallel`. It reuses the same cache and budget account as the local
        // provider; a missing PARALLEL_API_KEY fails fast here, as the local
        // provider's missing key already does.
        if needs_parallel_verifier(&rules_by_file) {
            let parallel_key = if args.plan {
                "planning-only".into()
            } else {
                parallel_api_key(args)?
            };
            let mut verifier = OpenRouter::with_endpoint_dialect(
                &parallel_key,
                parallel_config,
                PARALLEL_DECISIONS_ENDPOINT,
                Dialect::ParallelGrounded,
            )?;
            if let Some(cache) = cache.clone() {
                verifier = verifier.with_cache(cache);
            }
            if let Some(account) = account {
                verifier = verifier.with_account(account.clone())?;
            }
            provider = provider.with_verifier(verifier);
        }
        Some(provider)
    } else {
        None
    };
    Ok((rules_by_file, provider, config))
}

/// Whether any selected rule is an omnicaliber/fact-check rule using the Parallel verifier,
/// which requires constructing a second, web-grounded provider.
fn needs_parallel_verifier(rules_by_file: &[Vec<Rule>]) -> bool {
    rules_by_file
        .iter()
        .flatten()
        .any(|rule| rule.metadata().requires_web_grounding)
}

fn read_source(
    path: &std::path::Path,
    format: Format,
    language: &str,
    backend: &dyn OcrBackend,
    rules: &[Rule],
) -> Result<LoadedInput, String> {
    if matches!(format, Format::Website) {
        return website_inputs::load(path).map(LoadedInput::Website);
    }
    let bytes = read_bytes(path)?;
    if matches!(format, Format::Pdf) {
        omnicaliber_core::execution::prepare_pdf(&bytes, rules).map(LoadedInput::Pdf)
    } else if matches!(format, Format::Image) {
        backend.recognize(&bytes, language).map(LoadedInput::Image)
    } else {
        String::from_utf8(bytes)
            .map(LoadedInput::Text)
            .map_err(|error| error.to_string())
    }
}

fn read_bytes(path: &std::path::Path) -> Result<Vec<u8>, String> {
    if path.as_os_str() == "-" {
        let mut bytes = Vec::new();
        io::stdin()
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        Ok(bytes)
    } else {
        std::fs::read(path).map_err(|error| error.to_string())
    }
}

fn validate_baseline_output(args: &Arguments) -> Result<(), String> {
    if let Some(output) = &args.write_baseline {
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
/// extension filter so every discovered file is treated as that format.
fn prepare_inputs(args: &mut Arguments) -> Result<(), String> {
    args.files = discovery::resolve(&args.files, !args.no_ignore, args.format.is_none())?;
    validate_inputs(args)
}

fn validate_inputs(args: &Arguments) -> Result<(), String> {
    if (args.baseline.is_some() || args.write_baseline.is_some())
        && args.files.iter().any(|path| {
            matches!(
                Format::select(args.format, path),
                Format::Image | Format::Pdf | Format::Docx | Format::Website
            )
        })
    {
        return Err(
            "image, PDF, DOCX, and website capture baselines are not supported; adapter evidence can vary between versions"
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
    if args.references.is_some() && args.files.iter().any(|path| path.as_os_str() == "-") {
        return Err("reference checks require named files; stdin is not supported".into());
    }
    if args.watch.enabled && args.files.iter().any(|path| path.as_os_str() == "-") {
        return Err("watch mode requires named files; stdin cannot be watched".into());
    }
    if args.watch.enabled && args.output_format.is_aggregate() {
        return Err("watch mode streams per-cycle text; --output-format json and sarif are not supported with --watch".into());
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
    if args.output_format.is_aggregate() {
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
    if args.files.iter().any(|path| {
        matches!(
            Format::select(args.format, path),
            Format::Image | Format::Pdf | Format::Docx | Format::Website
        )
    }) {
        return Err(
            "image, PDF, DOCX, and website capture inputs cannot be fixed; there is no editable text source".into(),
        );
    }
    Ok(())
}

/// Build the CLI's URL retrieval service with explicit cache policy.
fn url_retrieval(
    args: &Arguments,
) -> Result<Arc<omnicaliber_core::url_fetch::UrlRetrieval>, String> {
    use omnicaliber_core::url_fetch::{CacheStorage, HttpFetcher, UrlRetrieval};
    let storage = if args.cache.no_cache {
        CacheStorage::Disabled
    } else {
        CacheStorage::Database(args.cache.cache_dir.join("decisions.sqlite3"))
    };
    Ok(Arc::new(UrlRetrieval::new(
        Arc::new(HttpFetcher::new(None, 10)?),
        storage,
    )))
}

fn main() -> ExitCode {
    // Fail an invalid host composition before parsing input or initializing services.
    if let Err(error) = composition::registry() {
        eprintln!("cannot assemble rule registry: {error}");
        return ExitCode::from(2);
    }
    let args = Arguments::parse();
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

fn api_key(args: &Arguments) -> Result<String, String> {
    env_api_key(
        "OPENROUTER_API_KEY",
        args.no_env_file,
        args.env_file.as_deref(),
    )
}

/// Resolve `PARALLEL_API_KEY` for the web-grounded omnicaliber/fact-check verifier, from the
/// same environment and dotenv sources as the local provider's key.
fn parallel_api_key(args: &Arguments) -> Result<String, String> {
    env_api_key(
        "PARALLEL_API_KEY",
        args.no_env_file,
        args.env_file.as_deref(),
    )
}

/// Resolve a named credential from the process environment, falling back to a
/// dotenv file (`.env` in the working directory unless overridden). Shared by
/// the CLI and the budgeted MCP server so both read credentials the same way.
fn env_api_key(
    variable: &str,
    no_env_file: bool,
    env_file: Option<&std::path::Path>,
) -> Result<String, String> {
    let mut values = std::collections::HashMap::new();
    if !no_env_file {
        let path = env_file.map_or_else(|| PathBuf::from(".env"), std::path::Path::to_path_buf);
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

/// Resolve the active configuration file, or `None` when the defaults apply.
fn config_path(args: &Arguments, cwd: &std::path::Path) -> Result<Option<PathBuf>, String> {
    resolve_config_path(args.config.as_deref(), cwd)
}

/// Resolve a configuration file from an explicit override or directory discovery.
fn resolve_config_path(
    explicit: Option<&std::path::Path>,
    cwd: &std::path::Path,
) -> Result<Option<PathBuf>, String> {
    if let Some(path) = explicit {
        return Ok(Some(cwd.join(path)));
    }
    let mut found = Vec::new();
    for name in ["omnicaliber.json", "omnicaliber.json5"] {
        let path = cwd.join(name);
        match std::fs::symlink_metadata(&path) {
            Ok(_) => found.push(path),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("{}: {error}", path.display())),
        }
    }
    match found.len() {
        0 => Ok(None),
        1 => Ok(Some(found.remove(0))),
        _ => Err(
            "both omnicaliber.json and omnicaliber.json5 exist; choose one with --config".into(),
        ),
    }
}

fn read_config(args: &Arguments) -> Result<(Config, PathBuf), String> {
    let cwd = std::env::current_dir().map_err(|error| error.to_string())?;
    read_config_from(args.config.as_deref(), &cwd)
}

/// Load and parse configuration from an explicit path or directory discovery,
/// returning the parsed config and the directory its scope resolves against.
fn read_config_from(
    explicit: Option<&std::path::Path>,
    cwd: &std::path::Path,
) -> Result<(Config, PathBuf), String> {
    let Some(path) = resolve_config_path(explicit, cwd)? else {
        return Ok((Config::default(), cwd.to_path_buf()));
    };
    let text =
        std::fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    let config = if path
        .extension()
        .is_some_and(|extension| extension == "json5")
    {
        json5::from_str::<Config>(&text).map_err(|error| error.to_string())
    } else {
        serde_json::from_str::<Config>(&text).map_err(|error| error.to_string())
    }
    .map_err(|error| format!("{}: {error}", path.display()))?;
    let root = path
        .parent()
        .ok_or("configuration must have a parent directory")?
        .to_path_buf();
    Ok((config, root))
}

/// Lint workspace-relative paths and return their combined captured report. Shared by the MCP server surface (ADR 0017, 0020). With
/// `provider` absent the surface is local-only: provider-backed rules are
/// dropped so a self-check loop cannot spend budget. With `provider` present
/// (the opt-in paid path), model-backed rules run and are metered against the
/// account the provider carries; the account's shared ledger enforces one
/// cumulative ceiling across every call in the session.
async fn run_structured_lint(
    workspace_root: &std::path::Path,
    paths: &[PathBuf],
    selected: &[String],
    min_severity: Severity,
    provider: Option<OpenRouter>,
    urls: Arc<omnicaliber_core::url_fetch::UrlRetrieval>,
) -> Result<RunReport, String> {
    let allow_remote = provider.is_some();
    let (config, root) = read_config_from(None, workspace_root)?;
    let config = config.compile(&composition::registry()?, &root)?;
    let mut inputs = Vec::new();
    for path in paths {
        let absolute = workspace_root.join(path);
        let input = Some(absolute.as_path());
        let mut rules = config
            .select(input, selected)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        // Without an opt-in budget, a remote rule would spend on every call, so
        // drop provider-backed rules rather than run them unbidden. With a
        // budget, keep them: the account meters and caps the spend.
        if !allow_remote {
            rules.retain(|rule| !rule.metadata().requires_provider());
        }
        Format::select(None, path)
            .validate(&rules, false, config.structured(input)?.has_fields())
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let key = path.to_string_lossy().into_owned();
        inputs.push((path.clone(), key, rules));
    }
    let context = Arc::new(structured_context(
        config,
        provider,
        Some(urls),
        min_severity,
    ));
    let mut report = RunReport::new(Vec::new(), false);
    for (path, key, rules) in inputs {
        let worker = Arc::clone(&context);
        let failure_key = key.clone();
        // Lint is CPU-bound; run it off the reactor so the stdio JSON-RPC loop
        // stays responsive while a pass runs.
        let result = tokio::task::spawn_blocking(move || {
            let runtime = tokio::runtime::Handle::current();
            runtime.block_on(worker.check(&path, &key, &rules))
        })
        .await
        .unwrap_or_else(|error| {
            FileResult::failed(&failure_key, format!("file worker failed: {error}"))
        });
        report = report.merge(result.report);
    }
    Ok(report)
}

/// Shared policy and collector for MCP lint and fix validation.
fn structured_context(
    config: omnicaliber_core::config::ScopedConfig,
    provider: Option<OpenRouter>,
    urls: Option<Arc<omnicaliber_core::url_fetch::UrlRetrieval>>,
    min_severity: Severity,
) -> FileContext {
    FileContext {
        urls,
        planning: false,
        config: Some(config),
        format: None,
        language: "eng".into(),
        backend: ocr_backend(None, 60, None),
        extractor: image_extraction::Options::default().backend(None),
        pdf_text: omnicaliber_core::pdf_text::Poppler::default(),
        provider,
        reuse_provider: None,
        git_baseline: None,
        references: None,
        baseline: Mutex::new(None),
        generate_baseline: false,
        display: omnicaliber_core::reporting::FindingFilter {
            minimum: min_severity,
            show_low_confidence: false,
            show_accepted: false,
            ..Default::default()
        },
        // MCP projects its transport response from the report without rendering text.
        output_format: OutputFormat::Json,
        verbose: false,
    }
}

/// A finding reduced to what the LSP server needs: the resolved display
/// severity, the primary half-open UTF-8 byte span, and any machine-applicable
/// fix, all in source byte coordinates. The byte-to-wire column conversion
/// happens in the LSP layer, at one place, never here (ADR 0027).
pub(crate) struct LspFinding {
    /// Stable rule identifier, carried into the diagnostic `code`.
    pub(crate) rule_id: String,
    /// Display severity after configuration overrides.
    pub(crate) severity: Severity,
    /// Human-readable explanation.
    pub(crate) message: String,
    /// Primary half-open UTF-8 byte span of the finding's evidence.
    pub(crate) span: std::ops::Range<usize>,
    /// Model probability in `0.0..=1.0` for model-backed findings; `None` for
    /// deterministic checks. The server runs deterministic rules only, so this
    /// is `None` today; the field is kept for when the paid path is wired.
    pub(crate) confidence: Option<f64>,
    /// Machine-applicable remedy, when the rule declares one.
    pub(crate) fix: Option<LspFix>,
}

/// A fix reduced to its safety tier and byte-span edits, so the LSP module needs
/// nothing from the fix engine beyond the tier.
pub(crate) struct LspFix {
    /// Risk tier gating whether an editor applies the fix automatically.
    pub(crate) safety: fix::FixSafety,
    /// Edits that together realize the fix, in source byte coordinates.
    pub(crate) edits: Vec<LspEdit>,
}

/// One fix edit: replace `span` with `replacement`. Offsets are source bytes.
pub(crate) struct LspEdit {
    /// Half-open UTF-8 source byte range to replace.
    pub(crate) span: std::ops::Range<usize>,
    /// Replacement text for the span.
    pub(crate) replacement: String,
}

/// Lint one in-memory editor buffer and return its findings with resolved
/// severity and any fixes, plus per-file errors. Deterministic rules only: a
/// rule that needs a remote model is dropped from the selection so an editing
/// session never spends (ADR 0027). `path` identifies the buffer for format
/// detection and path-scoped configuration; it need not exist on disk, and the
/// buffer text, not the path's bytes on disk, is what is analyzed (the same seam
/// stdin uses). Shares `evaluate` and the severity/confidence policy with the
/// `check` surface so a buffer's diagnostics equal a one-shot run of its text.
pub(crate) async fn run_buffer_lint(
    workspace_root: &std::path::Path,
    path: &std::path::Path,
    text: &str,
    selected: &[String],
) -> Result<(Vec<LspFinding>, Vec<String>), String> {
    let (config, root) = read_config_from(None, workspace_root)?;
    let config = config.compile(&composition::registry()?, &root)?;
    let absolute = workspace_root.join(path);
    let input = Some(absolute.as_path());
    let mut rules = config
        .select(input, selected)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    // Deterministic-only: a provider-backed rule would spend on every keystroke.
    rules.retain(|rule| !rule.metadata().requires_provider());
    let format = Format::select(None, path);
    format
        .validate(&rules, false, config.structured(input)?.has_fields())
        .map_err(|error| format!("{}: {error}", path.display()))?;
    let context = FileContext {
        urls: None,
        planning: false,
        config: Some(config),
        format: None,
        language: "eng".into(),
        backend: ocr_backend(None, 60, None),
        extractor: image_extraction::Options::default().backend(None),
        pdf_text: omnicaliber_core::pdf_text::Poppler::default(),
        provider: None,
        reuse_provider: None,
        git_baseline: None,
        references: None,
        baseline: Mutex::new(None),
        generate_baseline: false,
        display: omnicaliber_core::reporting::FindingFilter {
            minimum: Severity::Info,
            show_low_confidence: false,
            show_accepted: false,
            ..Default::default()
        },
        output_format: OutputFormat::Text,
        verbose: false,
    };
    let loaded = LoadedInput::Text(text.to_owned());
    let document = inputs::parse_document(&loaded, &rules, format)?;
    let mut report = context
        .evaluate(path, &document, &rules, None, input)
        .await?;
    let errors = report
        .artifacts()
        .iter()
        .flat_map(omnicaliber_core::execution::run_results::ArtifactReport::failures)
        .map(|error| format!("{}: {}", path.display(), error.message))
        .collect();
    report.apply_policy(&context.policy(input)?);
    let findings = report
        .artifacts()
        .iter()
        .flat_map(omnicaliber_core::execution::run_results::ArtifactReport::findings)
        .filter_map(|finding| {
            let id = finding.rule_id.as_str();
            if finding.low_confidence {
                return None;
            }
            Some(LspFinding {
                rule_id: id.into(),
                severity: finding.severity,
                message: finding.message.clone(),
                span: finding.fragments[0].span.clone(),
                confidence: finding.confidence,
                fix: finding.fix.clone().map(|fix| LspFix {
                    safety: fix.safety,
                    edits: fix
                        .edits
                        .into_iter()
                        .map(|edit| LspEdit {
                            span: edit.span,
                            replacement: edit.replacement,
                        })
                        .collect(),
                }),
            })
        })
        .collect();
    Ok((findings, errors))
}

/// Build the remote provider and shared budget account for the MCP surface's
/// opt-in paid path (ADR 0020, issue #131). The provider carries the account,
/// so cloning it per call preserves one cumulative ledger across the session;
/// a decision cache lets repeated loops over unchanged content avoid re-spending.
/// Credentials are read from `OPENROUTER_API_KEY` in the environment or a `.env`
/// in the workspace root, matching the CLI; MCP never carries credentials.
pub(crate) async fn build_budget_provider(
    workspace_root: &std::path::Path,
    budget_path: &std::path::Path,
) -> Result<(OpenRouter, omnicaliber_core::accounting::Account), String> {
    let (config, _root) = read_config_from(None, workspace_root)?;
    let source = std::fs::read_to_string(budget_path)
        .map_err(|error| format!("{}: {error}", budget_path.display()))?;
    let assumptions = omnicaliber_core::accounting::Assumptions::parse(&source)?;
    // Execution account (planning = false): it enforces the ceiling, not just estimates.
    let account = omnicaliber_core::accounting::Account::new(assumptions, false)?;
    let key = if config.decisions.requires_key() {
        env_api_key("OPENROUTER_API_KEY", false, None)?
    } else {
        String::new()
    };
    if config.decisions.requires_key() && key.is_empty() {
        return Err(
            "host model calls need OPENROUTER_API_KEY in the environment or a .env in the \
             workspace root"
                .into(),
        );
    }
    let cache = omnicaliber_core::decision_cache::DecisionCache::open(
        std::path::Path::new(".omnicaliber-cache").join("decisions.sqlite3"),
        std::time::Duration::from_hours(336),
        "default",
    )
    .await?;
    let provider = config
        .decisions
        .build(&key)?
        .with_cache(cache)
        .with_account(account.clone())?;
    Ok((provider, account))
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[tokio::test]
    async fn visual_failure_preserves_completed_ocr_findings() -> Result<(), String> {
        let path =
            std::env::temp_dir().join(format!("lint-visual-partial-{}.png", std::process::id()));
        std::fs::write(&path, b"broken PNG").map_err(|error| error.to_string())?;
        let context = FileContext {
            urls: None,
            planning: false,
            config: None,
            format: Some(Format::Image),
            language: "eng".into(),
            backend: Box::new(RecognizedText),
            extractor: image_extraction::Options::default().backend(None),
            pdf_text: omnicaliber_core::pdf_text::Poppler::default(),
            provider: None,
            reuse_provider: None,
            git_baseline: None,
            references: None,
            baseline: Mutex::new(None),
            generate_baseline: false,
            display: omnicaliber_core::reporting::FindingFilter {
                minimum: Severity::Info,
                show_low_confidence: false,
                show_accepted: false,
                ..Default::default()
            },
            output_format: OutputFormat::Text,
            verbose: false,
        };
        let result = context
            .check_visual_image(
                &path,
                "image.png",
                &[
                    crate::test_common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
                    crate::test_common::rule("omnicaliber/image-visual-jev", serde_json::json!({})),
                ],
                None,
            )
            .await?;
        std::fs::remove_file(path).map_err(|error| error.to_string())?;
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
            artifacts::evidence::{Snapshot, Target},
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
            check_id: Some("unrelated-alt"),
            structured: None,
            message: "Alternative describes another image".into(),
            span: 0..source.len(),
            related: vec![RelatedLocation::CrossArtifact {
                artifact: Target {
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
            "test".into(),
            vec![diagnostic.rule_id.clone()],
        );
        artifact.record("omnicaliber/image-alt-jev", [Ok(diagnostic)]);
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
