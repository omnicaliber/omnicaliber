//! Local stdio MCP server exposing read-only lint tools to AI agents (ADR 0017,
//! 0020).
//!
//! An agent spawns `omnicaliber mcp` as a subprocess and speaks JSON-RPC over
//! the pipe so it can lint its own output and loop until clean. The surface is
//! deliberately small and read-only: a `lint` tool that returns structured
//! diagnostics, a `list_rules` tool for catalog discovery, and a `describe` tool
//! that projects the effective ruleset for given paths, and a `fix` tool that
//! proposes content for review. There is no network port
//! and no authentication; the whole conversation is the stdio pipe, which
//! sidesteps the localhost-HTTP attack class.
//!
//! By default the server runs only local rules and makes no remote model call,
//! so a tight self-check loop cannot spend. Started with `--budget`, it also
//! runs model-backed rules, metered against a shared account whose ledger caps
//! spend cumulatively across `lint` and `fix` calls in the session (ADR 0020).
//!
//! stdout carries the JSON-RPC protocol, so nothing here may write to it: all
//! diagnostics go to stderr, and the lint pass writes into an in-memory buffer.
mod fix;

use std::path::PathBuf;

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::{ServerCapabilities, ServerConfig};
use rmcp::{ServerHandler, ServiceExt, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use omnicaliber_core::Severity;
use omnicaliber_core::accounting::Account;
use omnicaliber_core::decisions::OpenRouter;

/// Options for the `mcp` subcommand.
#[derive(clap::Args)]
pub(crate) struct Options {
    /// Workspace root for resolving relative paths and discovering configuration;
    /// defaults to the current directory.
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Opt into model-backed (paid) rules, metered against the USD ceiling in
    /// this JSON5 budget-assumptions file (the format the top-level `--budget`
    /// flag reads). Without it the server stays local-only and cannot spend.
    /// Credentials come from `OPENROUTER_API_KEY` in the environment or a `.env`
    /// in the workspace root.
    #[arg(long, value_name = "FILE.json5")]
    budget: Option<PathBuf>,
}

/// Serve the stdio MCP server until the client disconnects.
pub(crate) async fn run(
    options: Options,
    urls: std::sync::Arc<omnicaliber_core::url_fetch::UrlRetrieval>,
) -> Result<u8, String> {
    // Enter the workspace root so every path resolution agrees: up-front rule
    // selection joins against it, and the lint runner's internal `current_dir()`
    // (which resolves path-scoped config) must see the same directory, or a
    // `--root` that differs from the launch directory would scope config against
    // the wrong path (ADR 0017). Re-read the now-current directory so the stored
    // root is absolute regardless of how `--root` was spelled.
    if let Some(root) = &options.root {
        std::env::set_current_dir(root)
            .map_err(|error| format!("cannot enter workspace root {}: {error}", root.display()))?;
    }
    let workspace_root = std::env::current_dir().map_err(|error| error.to_string())?;
    // Build the paid path once, at launch: a single account and provider, reused
    // across `lint` and `fix` calls, so the budget is one cumulative ceiling over the
    // whole session rather than a per-call limit (ADR 0020).
    let (provider, account) = match &options.budget {
        Some(path) => {
            let (provider, account) = crate::build_budget_provider(&workspace_root, path).await?;
            (Some(provider), Some(account))
        }
        None => (None, None),
    };
    let server = LintServer::new(workspace_root, provider, account, urls);
    let running = server
        .serve(rmcp::transport::stdio())
        .await
        .map_err(|error| format!("cannot start MCP server: {error}"))?;
    running
        .waiting()
        .await
        .map_err(|error| format!("MCP server stopped with an error: {error}"))?;
    Ok(0)
}

/// Read-only lint server bound to one workspace root.
///
/// `provider` and `account` are present only when started with `--budget`. The
/// provider already carries the account; the separate handle exists so a run
/// can report spend without reaching into the provider. Both share one ledger,
/// so spend accumulates across calls (ADR 0020).
#[derive(Clone)]
struct LintServer {
    urls: std::sync::Arc<omnicaliber_core::url_fetch::UrlRetrieval>,
    workspace_root: PathBuf,
    provider: Option<OpenRouter>,
    account: Option<Account>,
    tool_router: ToolRouter<Self>,
}

/// Lowest severity to report, as accepted on the wire.
#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum SeverityArg {
    Info,
    Warning,
    Error,
}

impl SeverityArg {
    fn severity(self) -> Severity {
        match self {
            Self::Info => Severity::Info,
            Self::Warning => Severity::Warning,
            Self::Error => Severity::Error,
        }
    }
}

/// Arguments for the `lint` tool.
#[derive(Debug, Deserialize, JsonSchema)]
struct LintParams {
    /// Workspace-relative file paths to lint (for example "README.md" or
    /// "docs/intro.md"). Absolute paths, parent-directory escapes (".."), and
    /// "-" (stdin) are rejected. Globs are not expanded; pass concrete files.
    paths: Vec<String>,
    /// Hide findings whose resolved severity is below this level. A display
    /// filter only: it never changes which rules run or whether the run blocks.
    #[serde(default)]
    min_severity: Option<SeverityArg>,
    /// Run only these rule IDs (see the `list_rules` tool). Omit or leave empty
    /// to run every applicable rule. Model-backed rules run only when the server
    /// was started with a budget; otherwise they are skipped whatever this list
    /// says. This list narrows what runs; it cannot enable paid rules on a
    /// server launched without a budget.
    #[serde(default)]
    rules: Vec<String>,
}

/// Structured result of a `lint` call.
#[derive(Debug, Serialize, JsonSchema)]
struct LintToolResult {
    /// Findings in the inspected files, after the severity display filter.
    findings: Vec<LintFinding>,
    /// Per-file failures (unreadable input, parse errors, and remote-rule
    /// failures including budget exhaustion). A non-empty list means coverage
    /// was incomplete; it never implies the files are clean.
    errors: Vec<String>,
    /// True when any finding gates the run: an agent should fix these before
    /// treating its output as clean.
    blocking: bool,
    /// True when coverage may be incomplete: a per-file error occurred, or the
    /// budget skipped a model-backed rule. An empty `findings` list with
    /// `incomplete` true is NOT a clean result; rerun or raise the budget.
    incomplete: bool,
    /// Budget accounting, present only when the server runs the opt-in paid
    /// path (`--budget`). Absent on a local-only server.
    budget: Option<BudgetStatus>,
}

/// Budget accounting for a `lint` call on the paid path (ADR 0020).
#[derive(Debug, Serialize, JsonSchema)]
struct BudgetStatus {
    /// Configured USD ceiling for the session, when the assumptions set one.
    limit_usd: Option<f64>,
    /// USD accounted so far this session (reported charges plus estimates for
    /// unreported attempts), cumulative across `lint` and `fix` calls on this server.
    spent_usd: f64,
    /// Model-backed requests this call skipped because the ceiling was reached.
    /// Greater than zero means model-backed coverage for this run is incomplete.
    /// Best-effort attribution: it can over-count under concurrent tool calls,
    /// though the ceiling and `spent_usd` stay exact.
    skipped_requests: usize,
}

/// One structured diagnostic.
#[derive(Debug, Serialize, JsonSchema)]
struct LintFinding {
    /// Workspace-relative path as supplied in the request.
    path: String,
    /// Stable rule identifier (see `list_rules`).
    rule: String,
    /// Resolved display severity: "error", "warning", or "info".
    severity: String,
    /// Human-readable explanation of the problem.
    message: String,
    /// One-based line, when the finding maps to a source position.
    line: Option<usize>,
    /// One-based byte column, when the finding maps to a source position.
    column: Option<usize>,
    /// Model probability in 0.0..=1.0 for model-backed findings; absent for
    /// deterministic checks.
    confidence: Option<f64>,
    /// Whether this finding gates the run.
    blocking: bool,
}

impl LintFinding {
    fn capture(path: &str, finding: &omnicaliber_core::execution::run_results::Diagnostic) -> Self {
        let source = finding.fragments.first().filter(|fragment| {
            fragment.evidence.representation().kind()
                == omnicaliber_core::artifacts::evidence::RepresentationKind::Source
        });
        Self {
            path: path.into(),
            rule: finding.rule_id.as_str().into(),
            severity: finding.severity.id().into(),
            message: finding.message.clone(),
            line: source.map(|fragment| fragment.line),
            column: source.map(|fragment| fragment.column),
            confidence: finding.confidence,
            blocking: finding.gates(),
        }
    }
}

/// Structured result of a `list_rules` call. Wrapped in an object (rather than a
/// bare array) so the server can advertise an output schema and return
/// structured content, which MCP permits only for objects.
#[derive(Debug, Serialize, JsonSchema)]
struct RuleList {
    /// Every built-in rule, in listing order.
    rules: Vec<RuleInfo>,
}

/// One entry in the `list_rules` result.
#[derive(Debug, Serialize, JsonSchema)]
struct RuleInfo {
    /// Stable identifier used in configuration, findings, and the `lint` tool's
    /// `rules` argument.
    id: String,
    /// Default severity before any configuration override: "error", "warning",
    /// or "info".
    default_severity: String,
    /// Artifact analysis the rule needs, for example "prose", "html", or "pdf".
    analysis: String,
    /// True when the rule needs a remote model. The `lint` tool runs these only
    /// when the server was started with a budget (`--budget`); otherwise they
    /// are listed for discovery but not run.
    requires_remote_model: bool,
    /// What triggers a finding from this rule.
    summary: String,
    /// Why a finding from this rule matters.
    rationale: String,
    /// How to address a finding from this rule.
    fix: String,
}

/// Arguments for the `describe` tool.
#[derive(Debug, Deserialize, JsonSchema)]
struct DescribeParams {
    /// Workspace-relative file paths whose effective ruleset to report (for
    /// example "README.md"). Absolute paths, parent-directory escapes (".."),
    /// and "-" (stdin) are rejected; globs are not expanded, pass concrete
    /// paths. A path need not exist yet, so an agent can read the rules before
    /// writing the file. Omit or leave empty to report the repository default
    /// ruleset (base rules, no path overrides).
    #[serde(default)]
    paths: Vec<String>,
    /// Report only these rule IDs (see `list_rules`). Omit or leave empty to
    /// report every applicable rule.
    #[serde(default)]
    rules: Vec<String>,
}

/// Structured result of a `describe` call: the effective ruleset per path. This
/// is the read-only projection of what `lint` would enforce (ADR 0024).
#[derive(Debug, Serialize, JsonSchema)]
struct DescribeResult {
    /// Document schema version; a field rename or type change bumps it.
    version: u32,
    /// One entry per requested path, in request order.
    files: Vec<FileRules>,
}

/// The effective rules for one path.
#[derive(Debug, Serialize, JsonSchema)]
struct FileRules {
    /// The requested path, or null for the repository default set.
    path: Option<String>,
    /// Effective rules for this path, in selection order.
    rules: Vec<EffectiveRule>,
}

/// One rule as it would run against a path: identity, effective enforcement,
/// resolved parameters, and documentation.
#[derive(Debug, Serialize, JsonSchema)]
struct EffectiveRule {
    /// Stable rule identifier (see `list_rules`).
    id: String,
    /// Effective severity after any configuration override: "error",
    /// "warning", or "info".
    severity: String,
    /// Whether a reported finding fails the run. True exactly when the
    /// effective severity is "error"; a low-confidence finding never gates.
    blocks: bool,
    /// Artifact analysis the rule needs, for example "prose", "html", or "pdf".
    analysis: String,
    /// True when the rule needs a remote model (reported for discovery even on
    /// a local-only server, which would skip it at `lint` time).
    requires_remote_model: bool,
    /// Effective minimum confidence below which a finding is hidden and never
    /// gates; present only for the visual checks that carry one.
    #[serde(skip_serializing_if = "Option::is_none")]
    confidence_threshold: Option<f64>,
    /// Resolved parameter values; omitted when the rule takes none.
    #[serde(skip_serializing_if = "Option::is_none")]
    options: Option<serde_json::Value>,
    /// What triggers a finding from this rule.
    summary: String,
    /// Why a finding from this rule matters.
    rationale: String,
    /// How to address a finding from this rule.
    fix: String,
}

impl EffectiveRule {
    /// Project normalized options without knowing their rule-specific shape.
    fn from_description(rule: omnicaliber_core::describe::RuleDescription) -> Self {
        let options = (!rule
            .options
            .as_object()
            .is_some_and(serde_json::Map::is_empty))
        .then_some(rule.options);
        Self {
            id: rule.id,
            severity: rule.severity,
            blocks: rule.blocks,
            analysis: rule.analysis,
            requires_remote_model: rule.requires_remote_model,
            confidence_threshold: rule.confidence_threshold,
            options,
            summary: rule.summary,
            rationale: rule.rationale,
            fix: rule.fix,
        }
    }
}

#[tool_router(router = tool_router)]
impl LintServer {
    fn new(
        workspace_root: PathBuf,
        provider: Option<OpenRouter>,
        account: Option<Account>,
        urls: std::sync::Arc<omnicaliber_core::url_fetch::UrlRetrieval>,
    ) -> Self {
        Self {
            urls,
            workspace_root,
            provider,
            account,
            tool_router: Self::tool_router(),
        }
    }

    #[tool(
        description = "Lint one or more workspace files and return structured diagnostics (rule \
                       id, severity, source location, message). Use this to check your own \
                       output and fix findings until none block; it never modifies files. By \
                       default it runs only local, deterministic rules and makes no remote model \
                       call. If the server was started with a budget, model-backed rules run too, \
                       metered against a USD ceiling; when the ceiling is reached their requests \
                       are skipped and the result's `incomplete` flag and `budget` field say so, \
                       so a budget-limited run is never mistaken for clean."
    )]
    async fn lint(
        &self,
        Parameters(params): Parameters<LintParams>,
    ) -> Result<Json<LintToolResult>, String> {
        if params.paths.is_empty() {
            return Err("provide at least one path to lint".into());
        }
        let mut paths = Vec::with_capacity(params.paths.len());
        for raw in &params.paths {
            paths.push(validate_path(raw)?);
        }
        let min_severity = params
            .min_severity
            .map_or(Severity::Info, SeverityArg::severity);
        // Snapshot cumulative skips so this call reports only its own, while
        // `spent_usd` stays a running session total. The ceiling and `spent_usd`
        // are exact (enforced atomically in `Account::reserve`); this delta is
        // best-effort attribution and can over-count if another `lint` call runs
        // concurrently, which a sequential agent loop does not do.
        let skipped_before = self.budget_skipped()?;
        let report = crate::run_structured_lint(
            &self.workspace_root,
            &paths,
            &params.rules,
            min_severity,
            self.provider.clone(),
            self.urls.clone(),
        )
        .await?;
        let blocking = report
            .artifacts()
            .iter()
            .flat_map(omnicaliber_core::execution::run_results::ArtifactReport::findings)
            .any(omnicaliber_core::execution::run_results::Diagnostic::gates);
        let errors = crate::report_errors(&report);
        let budget = match &self.account {
            Some(account) => Some(budget_status(&account.report()?, skipped_before)),
            None => None,
        };
        let incomplete = coverage_incomplete(
            report.completion() != omnicaliber_core::execution::run_results::Completion::Complete,
            budget.as_ref().map_or(0, |status| status.skipped_requests),
        );
        let filter = omnicaliber_core::reporting::FindingFilter {
            minimum: min_severity,
            quiet: false,
            show_accepted: false,
            show_low_confidence: false,
        };
        let findings = report
            .artifacts()
            .iter()
            .flat_map(|artifact| {
                artifact
                    .findings()
                    .iter()
                    .filter(|finding| filter.includes(finding))
                    .map(|finding| LintFinding::capture(artifact.path(), finding))
            })
            .collect();
        Ok(Json(LintToolResult {
            findings,
            errors,
            blocking,
            incomplete,
            budget,
        }))
    }

    #[tool(
        description = "Propose fixed content for workspace text files without writing them. \
                       Safe fixes are selected by default; unsafe_fixes opts into unsafe edits. \
                       Review each proposal and compare its original_content with the current \
                       file before applying proposed_content. Findings describe proposed text \
                       where a proposal exists, otherwise the original file. Errors and an \
                       incomplete result must not be interpreted as clean. Model-backed \
                       validation runs only on a budgeted server and shares its session ceiling."
    )]
    async fn fix(
        &self,
        Parameters(params): Parameters<fix::FixParams>,
    ) -> Result<Json<fix::FixToolResult>, String> {
        if params.paths.is_empty() {
            return Err("provide at least one path to fix".into());
        }
        let paths = params
            .paths
            .iter()
            .map(|raw| validate_path(raw))
            .collect::<Result<Vec<_>, _>>()?;
        let skipped_before = self.budget_skipped()?;
        let mut result = fix::propose(
            self.workspace_root.clone(),
            paths,
            params.rules,
            params.unsafe_fixes,
            self.provider.clone(),
            self.urls.clone(),
        )
        .await?;
        result.budget = self
            .account
            .as_ref()
            .map(|account| {
                account
                    .report()
                    .map(|report| budget_status(&report, skipped_before))
            })
            .transpose()?;
        result.incomplete |= result
            .budget
            .as_ref()
            .is_some_and(|status| status.skipped_requests > 0);
        Ok(Json(result))
    }

    /// Cumulative count of budget-skipped requests so far this session.
    fn budget_skipped(&self) -> Result<usize, String> {
        match &self.account {
            Some(account) => Ok(account.report()?.budget_skipped),
            None => Ok(0),
        }
    }

    #[tool(
        description = "List the built-in rules this server can run, with each rule's identifier, \
                       default severity, artifact type, whether it needs a remote model \
                       (model-backed rules run through the lint tool only when the server was \
                       started with a budget), and its documentation: what triggers a finding, \
                       why it matters, and how to fix it. Use the documentation to understand and \
                       resolve a finding without a second call."
    )]
    #[allow(
        clippy::unused_async,
        reason = "rmcp tool handlers are required to be async"
    )]
    async fn list_rules(&self) -> Result<Json<RuleList>, String> {
        let registry = crate::composition::registry()?;
        let rules = registry
            .definitions()
            .map(|descriptor| {
                let rule = descriptor.metadata();
                let docs = rule.docs();
                RuleInfo {
                    id: rule.id().to_owned(),
                    default_severity: rule.default_severity().id().to_owned(),
                    analysis: rule.analysis().id().to_owned(),
                    requires_remote_model: rule.needs_decision_model(),
                    summary: docs.summary.to_owned(),
                    rationale: docs.rationale.to_owned(),
                    fix: docs.fix.to_owned(),
                }
            })
            .collect();
        Ok(Json(RuleList { rules }))
    }

    #[tool(
        description = "Report the effective ruleset that would run against one or more \
                       workspace-relative paths, resolved through the same configuration the \
                       `lint` tool uses: severity after overrides, whether each rule blocks the \
                       run or only warns, resolved parameters (frequency limit, character limit, \
                       JSON Schema, glossary, confidence threshold), and each rule's \
                       documentation. Read this before writing content so your output follows \
                       what is enforced; a rule not listed here is not enforced for that path. \
                       Paths need not exist yet. Omit `paths` to report the repository default \
                       ruleset. This tool reads no file contents and calls no model."
    )]
    #[allow(
        clippy::unused_async,
        reason = "rmcp tool handlers are required to be async"
    )]
    async fn describe(
        &self,
        Parameters(params): Parameters<DescribeParams>,
    ) -> Result<Json<DescribeResult>, String> {
        let (config, root) = crate::read_config_from(None, &self.workspace_root)?;
        let config = config.compile(&crate::composition::registry()?, &root)?;
        let project = |rules: Vec<omnicaliber_core::describe::RuleDescription>| {
            rules
                .into_iter()
                .map(EffectiveRule::from_description)
                .collect()
        };
        let files = if params.paths.is_empty() {
            vec![FileRules {
                path: None,
                rules: project(config.describe(None, &params.rules)?),
            }]
        } else {
            let mut files = Vec::with_capacity(params.paths.len());
            for raw in &params.paths {
                let relative = validate_path(raw)?;
                let absolute = self.workspace_root.join(&relative);
                let rules = config
                    .describe(Some(absolute.as_path()), &params.rules)
                    .map_err(|error| format!("{raw}: {error}"))?;
                files.push(FileRules {
                    path: Some(raw.clone()),
                    rules: project(rules),
                });
            }
            files
        };
        Ok(Json(DescribeResult {
            version: omnicaliber_core::describe::VERSION,
            files,
        }))
    }
}

// rmcp's macro emits trait methods that return ready futures.
#[allow(clippy::unused_async_trait_impl)]
#[tool_handler(router = self.tool_router)]
impl ServerHandler for LintServer {
    fn get_info(&self) -> ServerConfig {
        // Two static, human-authored strings selected by the launch mode; no
        // untrusted content is interpolated (tool-poisoning surface, ADR 0017).
        let instructions = if self.provider.is_some() {
            "OmniCaliber checks documents (Markdown, HTML, SVG, email, PDF, structured data, \
             and images) against configured rules. Call `describe` with the paths you will write \
             to read the effective rules up front, so your output follows what is enforced; call \
             `lint` with workspace-relative paths to check files and act on the structured \
             findings; call `fix` to review proposed content; call `list_rules` to discover available rules. This server is read-only: \
             it never modifies files. It was started with a budget, so model-backed rules also \
             run, metered against a USD ceiling; when the ceiling is reached their requests are \
             skipped and the result is marked incomplete, so do not read an incomplete run as \
             clean."
        } else {
            "OmniCaliber checks documents (Markdown, HTML, SVG, email, PDF, structured data, \
             and images) against configured rules. Call `describe` with the paths you will write \
             to read the effective rules up front, so your output follows what is enforced; call \
             `lint` with workspace-relative paths to check files and act on the structured \
             findings; call `fix` to review proposed content; call `list_rules` to discover available rules. This server is read-only \
             and local: it never modifies files and never calls a remote model."
        };
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_instructions(instructions)
    }
}

/// Client-facing budget status from an account report. `skipped_before` is the
/// session skip count captured before this call, so the result reports only
/// this call's skips while `spent_usd` stays a cumulative session total.
fn budget_status(
    report: &omnicaliber_core::accounting::Report,
    skipped_before: usize,
) -> BudgetStatus {
    BudgetStatus {
        limit_usd: report.assumptions.budget_usd,
        spent_usd: report.accounted_usd,
        skipped_requests: report.budget_skipped.saturating_sub(skipped_before),
    }
}

/// Coverage is incomplete when a file failed or the budget skipped remote work.
/// An agent must not read an empty finding list as clean when this is true.
fn coverage_incomplete(has_errors: bool, skipped_requests: usize) -> bool {
    has_errors || skipped_requests > 0
}

/// Accept a workspace-relative path, rejecting absolute paths, `..` escapes, and
/// stdin. The check is lexical and does not resolve symlinks, matching how the
/// core normalizes paths (`config::ScopedConfig::select`); a symlink inside the
/// workspace that points outside it is therefore followed when read. That is
/// acceptable under this surface's local, read-only trust model: the agent
/// already operates in the workspace. The root join happens in the lint runner.
fn validate_path(raw: &str) -> Result<PathBuf, String> {
    if raw == "-" {
        return Err("stdin ('-') is not supported; pass a file path".into());
    }
    let path = PathBuf::from(raw);
    if path.is_absolute() {
        return Err(format!(
            "path must be workspace-relative, not absolute: {raw}"
        ));
    }
    if path
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err(format!(
            "path must not escape the workspace with '..': {raw}"
        ));
    }
    Ok(path)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test fixtures")]
mod tests {
    use super::{EffectiveRule, SeverityArg, budget_status, coverage_incomplete, validate_path};
    use omnicaliber_core::Severity;
    use omnicaliber_core::accounting::{Account, Assumptions};
    use omnicaliber_core::describe::RuleDescription;
    use omnicaliber_core::finding_management::FindingPolicy;
    use omnicaliber_core::rules::catalog::Analysis;

    #[test]
    fn rejects_paths_that_escape_the_workspace() {
        assert!(validate_path("-").is_err());
        assert!(validate_path("/etc/passwd").is_err());
        assert!(validate_path("../secrets.md").is_err());
        assert!(validate_path("docs/../../secrets.md").is_err());
    }

    #[test]
    fn accepts_workspace_relative_paths() {
        assert_eq!(
            validate_path("README.md").unwrap().to_str(),
            Some("README.md")
        );
        assert_eq!(
            validate_path("docs/intro.md").unwrap().to_str(),
            Some("docs/intro.md")
        );
    }

    #[test]
    fn severity_arg_maps_to_severity() {
        assert_eq!(SeverityArg::Error.severity(), Severity::Error);
        assert_eq!(SeverityArg::Info.severity(), Severity::Info);
    }

    #[test]
    fn coverage_is_incomplete_on_errors_or_skips() {
        assert!(!coverage_incomplete(false, 0));
        assert!(coverage_incomplete(true, 0));
        assert!(coverage_incomplete(false, 1));
        assert!(coverage_incomplete(true, 2));
    }

    #[test]
    #[allow(
        clippy::float_cmp,
        reason = "exact literal round-trip through the report, no arithmetic"
    )]
    fn budget_status_reports_delta_skips_and_session_spend() {
        let assumptions = Assumptions::parse(
            r#"{
                "source": "test",
                "budget_usd": 1.5,
                "models": {
                    "m": {
                        "per_request": 0.0,
                        "input_per_million": 0.0,
                        "output_per_million": 0.0,
                        "bytes_per_token": 4.0,
                        "output_tokens": 0.0
                    }
                }
            }"#,
        )
        .unwrap();
        let account = Account::new(assumptions, false).unwrap();
        let report = account.report().unwrap();
        let status = budget_status(&report, 0);
        assert_eq!(status.limit_usd, Some(1.5));
        assert_eq!(status.spent_usd, 0.0);
        assert_eq!(status.skipped_requests, 0);
        // A snapshot taken after some skips never underflows into a huge count.
        assert_eq!(budget_status(&report, 5).skipped_requests, 0);
    }

    #[test]
    fn every_analysis_has_a_label() {
        for analysis in [
            Analysis::Prose,
            Analysis::MarkdownMetadata,
            Analysis::MarkdownStructure,
            Analysis::Headings,
            Analysis::Structured,
            Analysis::Html,
            Analysis::Email,
            Analysis::Pdf,
            Analysis::Svg,
            Analysis::SvgPixels,
            Analysis::ImagePixels,
            Analysis::ImageAlt,
        ] {
            assert!(!analysis.id().is_empty());
        }
    }

    #[test]
    fn effective_rule_drops_empty_parameters_and_keeps_populated_ones() {
        let policy = FindingPolicy::default();
        // A rule with no configurable parameters omits the object entirely.
        let bare = EffectiveRule::from_description(RuleDescription::new(
            &crate::test_common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
            &policy,
        ));
        assert!(bare.options.is_none());
        // A rule that carries parameters surfaces them.
        let frequency = EffectiveRule::from_description(RuleDescription::new(
            &crate::test_common::frequency(5.0).unwrap(),
            &policy,
        ));
        assert!(frequency.options.is_some());
    }
}
