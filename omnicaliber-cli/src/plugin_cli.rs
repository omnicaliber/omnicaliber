//! Commands for plugin authors. `omnicaliber FILE...` runs the plugins themselves.
use omnicaliber_core::execution::{harness::Suite, run::Network};
use omnicaliber_core::plugins::{Cancellation, Host};
use std::{io::Write, path::PathBuf};

#[derive(clap::Subcommand)]
pub(crate) enum Command {
    /// Install, inspect and test sandboxed components.
    #[command(subcommand)]
    Plugin(crate::sandbox::Command),
    #[command(hide = true)]
    ComponentHost,
    /// Generate budgeted model suggestions for review without changing source files.
    Suggest(crate::suggest::Options),
    /// Compare findings and evaluation coverage in two saved runs.
    RunDiff(crate::run_diff::Options),
    /// Review additions and removals between two baseline files.
    BaselineDiff(crate::baseline_diff::Options),
    /// Test the rules of a plugin, and plan its live-page checks.
    #[command(subcommand)]
    Plugins(PluginCommand),
    /// Serve a local stdio MCP server exposing lint tools to AI agents.
    Mcp(crate::mcp::Options),
    /// Report the effective ruleset for files or globs, for agents.
    Describe(crate::describe_cli::Options),
    /// Serve a local stdio LSP server for in-editor diagnostics.
    Server(crate::lsp::Options),
}

#[derive(clap::Subcommand)]
pub(crate) enum PluginCommand {
    /// Run rule-test suites, which start the plugins that they name.
    Test {
        /// JSON case files.
        #[arg(required = true, value_name = "SUITE")]
        suites: Vec<PathBuf>,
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

pub(crate) async fn run(command: PluginCommand, network: Network) -> Result<u8, String> {
    match command {
        PluginCommand::Test { suites } => run_tests(&suites, network).await,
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
            if let Some(reason) = &case.failure {
                writeln!(
                    output,
                    "    {}",
                    omnicaliber_core::reporting::escape_lines(reason)
                )
                .map_err(|e| e.to_string())?;
                failed = true;
            }
        }
    }
    Ok(u8::from(failed))
}
