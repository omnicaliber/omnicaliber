//! Commands for plugin authors. `omnicaliber check FILE...` runs the plugins themselves.
use omnicaliber_core::execution::{harness::Suite, run::Network};
use omnicaliber_core::plugins::{Cancellation, Host};
use std::{io::Write, path::PathBuf};

/// Check documents, data, images and audio against configured rules.
#[derive(clap::Parser)]
#[command(
    name = "omnicaliber",
    version,
    after_help = "Use describe FILE for active rules, rule explain ID for documentation, and check FILE to run checks.
Use check --help for lint options. Exit 2 indicates invalid input or an incomplete check."
)]
pub(crate) enum Command {
    /// Run configured checks on paths, globs or stdin.
    Check(Box<crate::Arguments>),
    /// Discover, preview and initialize bundled policy packs.
    #[command(subcommand)]
    Pack(crate::packs::Command),
    /// Test project policies on JSON fixtures. Run only trusted suites.
    /// The configuration can run programs with your permissions and environment and call remote services.
    Test {
        suite: PathBuf,
        /// Share a model budget across cases.
        #[arg(long)]
        budget: Option<PathBuf>,
    },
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
    /// List built-in rules or explain one. Use describe for configured rules.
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
pub(crate) enum RuleCommand {
    /// Print all built-in rule IDs, one per line.
    List,
    /// Print a built-in rule's trigger, rationale and fix.
    Explain { id: String },
}

#[derive(clap::Subcommand)]
pub(crate) enum PluginCommand {
    #[command(flatten)]
    Component(crate::sandbox::Command),
    /// Run rule-test suites, which start the plugins that they name.
    TestSuite {
        #[command(flatten)]
        network: crate::NetworkArguments,
        /// JSON case files.
        #[arg(required = true, value_name = "SUITE")]
        suites: Vec<PathBuf>,
    },
    /// Read one URL with a trusted command worker and print its result as JSON.
    ReadSource {
        /// List a collection through a fetcher that declares enumeration.
        #[arg(long)]
        enumerate: bool,
        /// Configuration that pins the worker.
        #[arg(long)]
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
        #[arg(long)]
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
        PluginCommand::TestSuite { suites, network } => {
            run_tests(
                &suites,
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

/// Run each case suite and print per-case results; exits 1 when any case fails.
async fn run_tests(files: &[PathBuf], network: Network) -> Result<u8, String> {
    let cancellation = Cancellation::default();
    let mut output = std::io::stdout().lock();
    let mut failed = false;
    for file in files {
        let suite = Suite::load(file)?;
        let outcome = suite
            .run(
                &crate::composition::registry()?,
                Some(network.clone()),
                &cancellation,
            )
            .await?;
        for case in &outcome.cases {
            let status = if case.failure.is_none() { "ok" } else { "FAIL" };
            writeln!(output, "{status} {} :: {}", case.rule, case.name)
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
