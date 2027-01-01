//! Commands for plugin authors. `omnicaliber check FILE...` runs the plugins themselves.
use omnicaliber_core::execution::{harness::Suite, run::Network};
use omnicaliber_core::plugins::{Cancellation, Host};
use std::{io::Write, path::PathBuf};

/// Check documents, data, images and audio against configured rules.
#[derive(clap::Parser)]
#[command(
    name = "omnicaliber",
    version,
    after_help = "Use describe FILE for active rules, rule explain ID for documentation,
rule explain ID --for FILE for configuration, and check FILE to run checks.
Use check --help for lint options. Exit 2 indicates invalid input or an incomplete check."
)]
pub(crate) enum Command {
    /// Run configured checks on paths, globs or stdin.
    Check(Box<crate::Arguments>),
    /// Inspect, try or initialize policy packs from the CLI bundle, local JSON or GitHub.
    #[command(
        subcommand,
        after_help = "Review the rules with pack inspect before pack init.
For local JSON and GitHub only, pass the reviewed source.sha256 to pack init with --approve.
Bundled adr@1 has no digest. Approve executable plugins separately with plugin add."
    )]
    Pack(crate::packs::Command),
    /// Test project policies on JSON fixtures. Run only trusted suites.
    /// The configuration can run programs with your permissions and environment and call remote services.
    Test {
        suite: PathBuf,
        /// List case names without loading the policy or reading fixtures.
        /// Conflicts with --case, --budget.
        #[arg(long, conflicts_with_all = ["case", "budget"])]
        list: bool,
        /// Show completed and skipped rules for each case on stderr.
        /// Conflicts with --list.
        #[arg(long, conflicts_with = "list")]
        verbose: bool,
        /// Run only the case with this exact name.
        #[arg(long)]
        case: Option<String>,
        /// Repeat each case with uncached decisions (1 to 100). Requires a USD limit.
        /// Conflicts with --list.
        #[arg(long, requires = "budget", conflicts_with = "list", value_parser = clap::value_parser!(u8).range(1..=100))]
        fresh_trials: Option<u8>,
        /// Write individual labeled rounds and question scores as JSON on stdout.
        #[arg(long, requires = "fresh_trials")]
        trial_json: bool,
        /// Estimate selected cases and rounds without host model calls or assertions. Warn over budget.
        /// Conflicts with --trial-json, --ledger-json, --list.
        #[arg(long, requires = "budget", conflicts_with_all = ["trial_json", "ledger_json", "list"])]
        plan: bool,
        /// Show selected cases, round estimates and budget limits without individual requests.
        #[arg(long, requires = "plan")]
        summary: bool,
        /// Write the execution ledger to stdout. Add --trial-json to include scores.
        /// Conflicts with --list.
        #[arg(long, requires = "budget", conflicts_with = "list")]
        ledger_json: bool,
        /// Share a model budget across cases.
        #[arg(long, value_name = "FILE.json5")]
        budget: Option<PathBuf>,
    },
    /// Preview configured reference matches without validating targets.
    #[command(subcommand)]
    Reference(ReferenceCommand),
    /// Manage components, run test suites or plan live-page checks.
    #[command(subcommand)]
    Plugin(PluginCommand),
    #[command(hide = true)]
    ComponentHost,
    /// Generate budgeted model suggestions for review without changing source files.
    Suggest(crate::suggest::Options),
    /// Compare findings and evaluation coverage in two saved runs.
    RunDiff(crate::run_diff::Options),
    /// Review additions and removals between two baseline files.
    BaselineDiff(crate::baseline_diff::Options),
    /// List built-in rules or explain a rule and its configuration.
    #[command(subcommand)]
    Rule(RuleCommand),
    /// Serve a local stdio MCP server exposing lint tools to AI agents.
    Mcp(crate::mcp::Options),
    /// Report the effective ruleset for files or globs, for agents.
    Describe(crate::describe_cli::Options),
    /// Serve a local stdio LSP server for in-editor diagnostics.
    Server(crate::lsp::Options),
}

#[derive(clap::Subcommand)]
pub(crate) enum ReferenceCommand {
    /// Show configured matches in one Markdown or MDX file as JSON without validating targets.
    ///
    /// Missing targets and zero matches are valid results. Incomplete extraction
    /// returns exit 2 and keeps available matches alongside errors.
    Preview {
        file: PathBuf,
        /// Read rule configuration from a JSON or JSON5 file.
        #[arg(long, value_name = "FILE.json")]
        config: Option<PathBuf>,
        /// Override the project from the configuration.
        #[arg(long, value_name = "FILE.json")]
        project: Option<PathBuf>,
    },
}

#[derive(clap::Subcommand)]
pub(crate) enum RuleCommand {
    /// Print all built-in rule IDs, one per line.
    List,
    /// Print built-in documentation or inspect configuration with --for.
    Explain {
        id: String,
        /// Show JSON configuration for literal paths, even if disabled or unwritten.
        /// Use check --rule-coverage to see what ran.
        #[arg(long = "for", value_name = "FILE", num_args = 1..)]
        files: Vec<PathBuf>,
        /// Read configuration from this JSON or JSON5 file. Requires --for.
        #[arg(long, requires = "files", value_name = "FILE.json")]
        config: Option<PathBuf>,
    },
}

#[derive(clap::Subcommand)]
pub(crate) enum PluginCommand {
    #[command(flatten)]
    Component(crate::sandbox::Command),
    /// Run rule-test suites, which start the plugins that they name.
    TestSuite {
        #[command(flatten)]
        network: crate::NetworkArguments,
        /// List selectors to copy into --case without reading fixtures or starting workers.
        #[arg(long, conflicts_with = "case")]
        list: bool,
        /// Run one --list line or a unique exact name. Use a listed line for names starting with @.
        #[arg(long, value_name = "SELECTOR")]
        case: Option<String>,
        /// JSON case files.
        #[arg(required = true, value_name = "SUITE")]
        suites: Vec<PathBuf>,
    },
    /// Collect a configured semantic view role with trusted workers. Print JSON even on partial coverage.
    PreviewView {
        /// Key under `semantic_views`, such as `api` in `semantic_views.api`.
        binding: String,
        /// Key under that binding's roles, such as `python` in `semantic_views.api.roles.python`.
        role: String,
        /// Show values and source locations without digests or byte ranges.
        #[arg(long)]
        summary: bool,
        /// Read rule configuration from a JSON or JSON5 file.
        #[arg(long, value_name = "FILE.json")]
        config: Option<PathBuf>,
    },
    /// Print declaration facts and UTF-8 byte ranges as JSON without running rules.
    ///
    /// Exit 0 for complete extraction, even with no declarations. Exit 2 on failure.
    /// Parse errors keep any recovered facts.
    PreviewDeclarations {
        /// Read this file directly, even if discovery excludes it.
        file: PathBuf,
        /// Select the declaration provider with this configuration file.
        #[arg(long, value_name = "FILE.json")]
        config: Option<PathBuf>,
    },
    /// Read one URL with a trusted command worker and print its result as JSON.
    ReadSource {
        /// List a collection through a fetcher that declares enumeration.
        #[arg(long)]
        enumerate: bool,
        /// Configuration that pins the worker.
        #[arg(long, value_name = "FILE.json")]
        config: PathBuf,
        /// Qualified plugin-id/export-name.
        fetcher: String,
        /// HTTP(S) resource without credentials, query or fragment.
        url: String,
    },
    /// Print the rules that a live-page host would run, without starting a
    /// browser or a plugin.
    BrowserPlan {
        /// Configuration file that pins the plugins.
        #[arg(long, value_name = "FILE.json")]
        config: PathBuf,
        /// Plan only these enabled rules; repeat or separate IDs with commas.
        #[arg(long = "rule", value_name = "ID", value_delimiter = ',')]
        selected: Vec<String>,
        /// Where the host will write the captured page. The file needn't exist.
        #[arg(value_name = "CAPTURE.html")]
        capture: PathBuf,
    },
}

pub(crate) async fn run(command: PluginCommand) -> Result<u8, String> {
    match command {
        PluginCommand::Component(command) => crate::sandbox::run(command).await,
        PluginCommand::PreviewView {
            summary,
            binding,
            role,
            config,
        } => {
            let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
            let loaded = crate::read_config_from(config.as_deref(), &cwd)?;
            if let Some(notice) = loaded.notice {
                eprintln!("{notice}");
            }
            let (host, _) = crate::compile_policy(loaded.config, &loaded.root)?;
            let complete = host
                .preview_view(
                    std::io::BufWriter::new(std::io::stdout()),
                    summary,
                    &binding,
                    &role,
                    &Cancellation::default(),
                )
                .await?;
            Ok(if complete { 0 } else { 2 })
        }
        PluginCommand::PreviewDeclarations { file, config } => {
            let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
            let loaded = crate::read_config_from(config.as_deref(), &cwd)?;
            if let Some(notice) = loaded.notice {
                eprintln!("{notice}");
            }
            let (host, _) = crate::compile_policy(loaded.config, &loaded.root)?;
            let source =
                std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
            let preview = host
                .preview_declarations(&cwd.join(file), &source, &Cancellation::default())
                .await?;
            println!("{preview}");
            Ok(if preview["facts"]["complete"] == true {
                0
            } else {
                2
            })
        }
        PluginCommand::TestSuite {
            suites,
            network,
            list,
            case,
        } => {
            run_tests(
                &suites,
                list,
                case.as_deref(),
                crate::network_at(&network, std::path::Path::new("."))?,
            )
            .await
        }
        PluginCommand::ReadSource {
            enumerate,
            config,
            fetcher,
            url,
        } => {
            let host = Host::load(&crate::composition::registry()?, &config)?;
            if enumerate {
                let result = host
                    .enumerate(&fetcher, &url, &Cancellation::default())
                    .await?;
                println!(
                    "{}",
                    serde_json::to_string(&result).map_err(|e| e.to_string())?
                );
                return Ok(if result.errors.is_empty() { 0 } else { 2 });
            }
            let result = host.fetch(&fetcher, &url, &Cancellation::default()).await?;
            println!(
                "{}",
                serde_json::to_string(&result).map_err(|e| e.to_string())?
            );
            Ok(if result.errors.is_empty() { 0 } else { 2 })
        }
        PluginCommand::BrowserPlan {
            config,
            selected,
            capture,
        } => {
            let host = Host::load(&crate::composition::registry()?, &config)?;
            let plan = host.browser_plan(&capture, &selected)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&plan).map_err(|error| error.to_string())?
            );
            Ok(0)
        }
    }
}

fn selector_field(value: &str) -> String {
    use std::fmt::Write as _;

    let mut field = String::new();
    for byte in value.bytes() {
        if field.len() >= 256 {
            return format!("{field}~{}", crate::sandbox::digest(value.as_bytes()));
        }
        if byte.is_ascii_alphanumeric() || b"._-/".contains(&byte) {
            field.push(char::from(byte));
        } else {
            let _ = write!(field, "%{byte:02X}");
        }
    }
    field
}

fn select_cases(
    files: &[PathBuf],
    suites: &mut Vec<Suite>,
    selector: Option<&str>,
    output: &mut impl Write,
) -> Result<(), String> {
    let mut matches = Vec::new();
    for (file_index, (file, suite)) in files.iter().zip(suites.iter()).enumerate() {
        let path = selector_field(&file.to_string_lossy());
        for (index, case) in suite.cases.iter().enumerate() {
            let id = format!(
                "@{}.{}::{path}::{}::{}",
                file_index + 1,
                index + 1,
                selector_field(&case.rule),
                selector_field(&case.name)
            );
            if let Some(query) = selector {
                let key = if query.starts_with('@') {
                    &id
                } else {
                    &case.name
                };
                if query == key {
                    matches.push((file_index, index, id));
                }
            } else {
                writeln!(output, "{id}").map_err(|e| e.to_string())?;
            }
        }
    }
    let Some(query) = selector else {
        return Ok(());
    };
    match matches.as_slice() {
        [] => Err(format!(
            "no case matches {query:?}. Run --list with the same suites and copy a line into --case."
        )),
        [(file, index, _)] => {
            let mut suite = suites.swap_remove(*file);
            let case = suite.cases.swap_remove(*index);
            suite.cases = vec![case];
            *suites = vec![suite];
            Ok(())
        }
        _ => {
            let ids = matches.into_iter().map(|(_, _, id)| id).collect::<Vec<_>>();
            Err(format!(
                "ambiguous case {query:?}. Pass one of these lines to --case with the same suites:\n{}",
                ids.join("\n")
            ))
        }
    }
}

/// Run each case suite and print per-case results; exits 1 when any case fails.
async fn run_tests(
    files: &[PathBuf],
    list: bool,
    selector: Option<&str>,
    network: Network,
) -> Result<u8, String> {
    let cancellation = Cancellation::default();
    let mut output = std::io::stdout().lock();
    let mut failed = false;
    let mut suites = files
        .iter()
        .map(|file| Suite::load(file))
        .collect::<Result<Vec<_>, _>>()?;
    if list || selector.is_some() {
        select_cases(files, &mut suites, selector, &mut output)?;
        if list {
            return Ok(0);
        }
    }
    for suite in suites.into_iter().filter(|suite| !suite.cases.is_empty()) {
        let outcome = suite
            .run(
                &crate::composition::registry()?,
                Some(network.clone()),
                &cancellation,
            )
            .await?;
        for case in &outcome.cases {
            let status = if case.failure.is_none() { "ok" } else { "FAIL" };
            writeln!(
                output,
                "{status} {} :: {}",
                omnicaliber_core::reporting::escape_line(&case.rule),
                omnicaliber_core::reporting::escape_line(&case.name)
            )
            .map_err(|e| e.to_string())?;
            if let Some(detail) = &case.evaluation {
                writeln!(
                    output,
                    "    {}",
                    omnicaliber_core::reporting::escape_lines(detail)
                )
                .map_err(|e| e.to_string())?;
            }
            if let Some(reason) = &case.failure {
                failed = true;
                if case.evaluation.as_ref() == Some(reason) {
                    continue;
                }
                writeln!(
                    output,
                    "    {}",
                    omnicaliber_core::reporting::escape_lines(reason)
                )
                .map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(u8::from(failed))
}
