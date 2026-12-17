//! Local stdio MCP server exposing lint tools to AI agents (ADR 0017,
//! 0020).
//!
//! An agent spawns `omnicaliber mcp` as a subprocess and speaks JSON-RPC over
//! the pipe so it can lint its own output and loop until clean. The surface is
//! deliberately small and writes no files: a `lint` tool that returns structured
//! diagnostics, a `list_rules` tool for catalog discovery, and a `describe` tool
//! that projects the effective ruleset for given paths, and a `fix` tool that
//! proposes content for review. There is no network port
//! and no authentication; the whole conversation is the stdio pipe, which
//! sidesteps the localhost-HTTP attack class.
//!
//! The server runs the rules that the command line would run with the same
//! configuration (ADR 0060). With `--budget`, a shared account caps what models
//! cost across `lint` and `fix` calls in the session (ADR 0020).
//!
//! The server runs no program that the workspace's configuration names unless
//! `--allow-config-commands` trusts the folder holding it (ADR 0058). In a
//! trusted folder the server no longer describes itself as read-only.
//!
//! stdout carries the JSON-RPC protocol, so nothing here may write to it: all
//! diagnostics go to stderr, and the lint pass writes into an in-memory buffer.
mod fix;

use std::path::PathBuf;

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::{ServerCapabilities, ServerConfig};
use rmcp::service::RequestContext;
use rmcp::{RoleServer, ServerHandler, ServiceExt, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::model_services::{ModelAccess, Providers, SessionModels};
use crate::server_context::ToolCall;
use omnicaliber_core::Severity;
use omnicaliber_core::accounting::Account;
use omnicaliber_core::cancellation::Cancellation;
use omnicaliber_core::execution::run::{self, PlanRequest, Reject, RunPlan};
use omnicaliber_core::execution::run_input::RunInput;
use omnicaliber_core::rule_services::{RuleService, RuleServices};

/// Options for the `mcp` subcommand.
#[derive(clap::Args)]
pub(crate) struct Options {
    #[command(flatten)]
    host: crate::HostArguments,
    /// Workspace root for resolving relative paths, where the search for
    /// configuration starts; defaults to the current directory.
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Meter model calls against the USD ceiling in this JSON5
    /// budget-assumptions file (the format `check --budget` reads),
    /// across every call in the session.
    ///
    /// Without it, as on the command line, model-backed rules that the
    /// configuration enables run with no spending limit, and worker rules that
    /// call models are an error. Credentials come from `OPENROUTER_API_KEY` in
    /// the environment or a `.env` in the workspace root.
    #[arg(long, value_name = "FILE.json5")]
    budget: Option<PathBuf>,
    /// Run programs that a configuration names, such as an extractor's
    /// `command`, when this folder holds the workspace and its configuration,
    /// which may be in a parent of the workspace.
    /// Repeatable; needs an absolute path. Without it, rules that need such a
    /// program are reported as not run.
    ///
    /// Anyone who can edit files in the folder, including the agent using this
    /// server, can then run programs with your permissions. It covers every
    /// repository below the folder, including ones cloned later. A repository
    /// may ship a launch configuration that already sets this option, so check
    /// the command before you approve the server.
    #[arg(long = "allow-config-commands", value_name = "DIR")]
    allow_config_commands: Vec<PathBuf>,
}

/// Serve the stdio MCP server until the client disconnects.
pub(crate) async fn run(options: Options) -> Result<u8, String> {
    let workspace = crate::server_context::Workspace::load(options.root.as_deref())?;
    let workspace_root = workspace.root;
    let trusted = crate::server_context::TrustedFolders::new(
        &options.allow_config_commands,
        &workspace_root,
    )?;
    let network = crate::network_at(&options.host.cache.network, &workspace_root)?;
    // One account for the session, so the budget is a cumulative ceiling over
    // `lint` and `fix` calls rather than a per-call limit (ADR 0020).
    let account = options
        .budget
        .as_ref()
        .map(|path| {
            let source = std::fs::read_to_string(workspace_root.join(path))
                .map_err(|error| format!("{}: {error}", path.display()))?;
            Account::new(
                omnicaliber_core::accounting::Assumptions::parse(&source)?,
                false,
            )
        })
        .transpose()?;
    let models = SessionModels::launch(
        ModelAccess::new(&options.host, false, workspace_root.clone(), account),
        || {
            Ok(Providers::of(
                &crate::read_config_from(None, &workspace_root)?.config,
            ))
        },
    )
    .await?;
    let server = LintServer::new(workspace_root, models, network, trusted);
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

/// Lint server bound to one workspace root.
#[derive(Clone)]
struct LintServer {
    network: crate::Network,
    workspace_root: PathBuf,
    models: SessionModels,
    trusted: crate::server_context::TrustedFolders,
    tool_router: ToolRouter<Self>,
}

/// Why a worker rule that calls models is unavailable without a budget.
const WORKER_NEEDS_BUDGET: &str = "calls models, which needs a budget; a person can allow it by \
                                   starting the server with --budget";

/// Added to the tools that may start the configuration's programs. Static text,
/// so nothing from the workspace reaches the description (ADR 0017).
const RUNS_PROGRAMS: &str = " This server was started with permission to run programs that the \
                             workspace's configuration names. They run with the user's \
                             permissions and can modify files and use the network.";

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
    /// to run every applicable rule. This list narrows what runs; it never
    /// enables a rule.
    #[serde(default)]
    rules: Vec<String>,
}

/// Structured result of a `lint` call.
#[derive(Debug, Serialize, JsonSchema)]
struct LintToolResult {
    /// Findings after the severity display filter. A rule that compares files can
    /// also report a file that the call didn't name.
    findings: Vec<LintFinding>,
    /// Per-file failures (unreadable input, parse errors, unresolved extraction
    /// targets, and remote-rule
    /// failures including budget exhaustion). A non-empty list means coverage
    /// was incomplete; it never implies the files are clean.
    errors: Vec<String>,
    /// Selected rules that can't check some files, such as a prose rule on JSON
    /// with no selected fields, grouped by reason. They do not make the result
    /// incomplete.
    skipped: Vec<SkippedRules>,
    /// Text that prose rules did not check because it may not be prose. It does
    /// not make the result incomplete, but no finding there is not a clean result.
    unread: Vec<UnreadText>,
    /// True when any finding gates the run: an agent should fix these before
    /// treating its output as clean.
    blocking: bool,
    /// True when coverage may be incomplete: a per-file error occurred or the
    /// budget skipped a model-backed rule. An empty `findings` list with
    /// `incomplete` true is NOT a clean result. Read `errors` and `budget` for
    /// the cause.
    incomplete: bool,
    /// Budget accounting, present only when the server was started with
    /// `--budget`.
    budget: Option<BudgetStatus>,
}

/// Rules that can't check some of the requested files, for one reason.
#[derive(Debug, Serialize, JsonSchema)]
struct SkippedRules {
    /// Why these rules can't check these files.
    reason: String,
    /// Stable rule identifiers. Each one was skipped for every path in `paths`.
    rules: Vec<String>,
    /// Workspace-relative paths of the files. Empty when the rules skipped the whole call.
    paths: Vec<String>,
}

impl SkippedRules {
    fn capture(
        applicability: &omnicaliber_core::execution::run::skips::Applicability,
        report: &omnicaliber_core::execution::run_results::RunReport,
    ) -> Vec<Self> {
        let owned = |names: Vec<&str>| names.into_iter().map(str::to_owned).collect();
        applicability
            .groups(report)
            .into_iter()
            .map(|group| Self {
                reason: group.reason.to_owned(),
                rules: owned(group.rules),
                paths: owned(group.paths),
            })
            .collect()
    }
}

/// Text in a requested file that prose rules did not check.
#[derive(Debug, Serialize, JsonSchema)]
struct UnreadText {
    /// Workspace-relative path of the file.
    path: String,
    /// One-based line where the text starts.
    line: usize,
    /// One-based byte column where the text starts.
    column: usize,
    /// Why prose rules did not read it.
    reason: String,
}

impl UnreadText {
    fn capture(report: &omnicaliber_core::execution::run_results::RunReport) -> Vec<Self> {
        report
            .artifacts()
            .iter()
            .flat_map(|artifact| {
                artifact.unread().iter().map(|unread| Self {
                    path: artifact.path().clone(),
                    line: unread.location.line,
                    column: unread.location.column,
                    reason: unread.reason.clone(),
                })
            })
            .collect()
    }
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
    /// Workspace-relative path, as supplied in the request if it was there. A file
    /// outside the workspace has an absolute path.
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
    /// The report's findings at or above `minimum`, without accepted or
    /// low-confidence ones.
    fn shown(
        report: &omnicaliber_core::execution::run_results::RunReport,
        minimum: Severity,
    ) -> Vec<Self> {
        let filter = omnicaliber_core::reporting::FindingFilter {
            minimum,
            quiet: false,
            show_accepted: false,
            show_low_confidence: false,
        };
        report
            .artifacts()
            .iter()
            .flat_map(|artifact| {
                artifact
                    .findings()
                    .iter()
                    .filter(|finding| filter.includes(finding))
                    .map(|finding| Self::capture(artifact.path(), finding))
            })
            .collect()
    }

    fn capture(path: &str, finding: &omnicaliber_core::execution::run_results::Diagnostic) -> Self {
        let primary = finding.primary();
        let source = (primary.evidence.representation().kind()
            == omnicaliber_core::artifacts::evidence::RepresentationKind::Source)
            .then_some(primary);
        Self {
            path: source
                .and_then(|fragment| fragment.path.as_deref())
                .unwrap_or(path)
                .into(),
            rule: finding.rule_id.as_str().into(),
            severity: finding.severity().id().into(),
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
    /// Which file contents can change the rule's result: "occurrence" (one
    /// match and its surrounding text), "document" (the checked file), or
    /// "project" (other files too).
    locality: String,
    /// Every host service the rule uses with its default options. `describe` lists
    /// the services for a configuration. `decision-model` and `web-search` can
    /// cost money and need a credential.
    services: Vec<RuleService>,
    /// What triggers a finding from this rule.
    summary: String,
    /// Why a finding from this rule matters.
    rationale: String,
    /// How to address a finding from this rule.
    fix: String,
    /// Deliberate omissions and input assumptions; omitted when the rule
    /// declares none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    limitations: Vec<String>,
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
    /// The default set, rules, or the override that enabled this rule.
    origin: Option<String>,
    /// Explicit configuration entries in application order.
    configured_by: Vec<String>,
    /// Stable rule identifier (see `list_rules`).
    id: String,
    /// Effective severity after any configuration override: "error",
    /// "warning", or "info".
    severity: String,
    /// Whether a reported finding fails the run. True exactly when the
    /// effective severity is "error"; a low-confidence finding never gates.
    blocks: bool,
    /// Whether comments may suppress findings from this rule.
    allow_inline_suppression: bool,
    /// Artifact analysis the rule needs, for example "prose", "html", or "pdf".
    #[serde(skip_serializing_if = "Option::is_none")]
    analysis: Option<String>,
    /// Which file contents can change the rule's result: "occurrence" (one
    /// match and its surrounding text), "document" (the checked file), or
    /// "project" (other files too, which is true of every plugin rule).
    locality: String,
    /// Every host service the rule uses. `decision-model` and `web-search` can
    /// cost money and need a credential.
    services: Vec<RuleService>,
    /// Effective minimum confidence below which a finding is hidden and never
    /// gates; present only for the visual checks that carry one.
    #[serde(skip_serializing_if = "Option::is_none")]
    confidence_threshold: Option<f64>,
    /// The plugin that supplies the rule and its version, such as
    /// "phrases 1.0.0"; absent for built-in rules. Plugin rules have no
    /// analysis, summary, rationale, or fix text.
    #[serde(skip_serializing_if = "Option::is_none")]
    plugin: Option<String>,
    /// Configured selectors for a plugin rule's inputs.
    #[serde(skip_serializing_if = "Option::is_none")]
    projections: Option<serde_json::Value>,
    /// The files in each set that a plugin rule compares, as glob patterns relative
    /// to the configuration's directory. A change to one file can add a finding to
    /// another.
    #[serde(skip_serializing_if = "Option::is_none")]
    sets: Option<serde_json::Value>,
    /// Why this server can't run the rule.
    #[serde(skip_serializing_if = "Option::is_none")]
    unavailable: Option<String>,
    /// Resolved parameter values; omitted when the rule takes none.
    #[serde(skip_serializing_if = "Option::is_none")]
    options: Option<serde_json::Value>,
    /// What triggers a finding from this rule.
    #[serde(skip_serializing_if = "Option::is_none")]
    summary: Option<String>,
    /// Why a finding from this rule matters.
    #[serde(skip_serializing_if = "Option::is_none")]
    rationale: Option<String>,
    /// How to address a finding from this rule.
    #[serde(skip_serializing_if = "Option::is_none")]
    fix: Option<String>,
    /// Deliberate omissions and input assumptions; omitted when the rule
    /// declares none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    limitations: Vec<String>,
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
            origin: rule.source.as_ref().map(|source| source.origin.clone()),
            configured_by: rule
                .source
                .map_or_else(Vec::new, |source| source.configured_by),
            id: rule.id,
            severity: rule.severity,
            blocks: rule.blocks,
            allow_inline_suppression: rule.allow_inline_suppression,
            analysis: rule.analysis,
            locality: rule.locality,
            services: rule.services,
            confidence_threshold: rule.confidence_threshold,
            options,
            plugin: rule
                .plugin
                .map(|plugin| format!("{} {}", plugin.id, plugin.version)),
            projections: rule.projections,
            sets: rule.sets,
            unavailable: rule.unavailable,
            summary: rule.summary,
            rationale: rule.rationale,
            fix: rule.fix,
            limitations: rule.limitations,
        }
    }
}

#[tool_router(router = tool_router)]
impl LintServer {
    fn new(
        workspace_root: PathBuf,
        models: SessionModels,
        network: crate::Network,
        trusted: crate::server_context::TrustedFolders,
    ) -> Self {
        let mut tool_router = Self::tool_router();
        if trusted.workspace_trusted() {
            for name in ["lint", "fix"] {
                if let Some(route) = tool_router.map.get_mut(name) {
                    let description = route.attr.description.take().unwrap_or_default();
                    route.attr.description = Some(format!("{description}{RUNS_PROGRAMS}").into());
                }
            }
        }
        Self {
            network,
            workspace_root,
            models,
            trusted,
            tool_router,
        }
    }

    #[tool(
        description = "Lint one or more workspace files and return structured diagnostics (rule \
                       id, severity, source location, message). Use this to check your own \
                       output and fix findings until none block; OmniCaliber itself never modifies \
                       files. It runs every rule that the configuration enables, as the command \
                       line does, including rules that use the network or call a remote model, \
                       which can cost money. If the server was started with a budget, model calls \
                       are metered against a USD ceiling; when the ceiling is reached their \
                       requests are skipped and the result's `incomplete` flag and `budget` field \
                       say so, so a budget-limited run is never mistaken for clean."
    )]
    async fn lint(
        &self,
        Parameters(params): Parameters<LintParams>,
        request: RequestContext<RoleServer>,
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
        let cancel = Cancellation::default();
        let work = crate::server_context::run_structured_lint(
            &self.workspace_root,
            &paths,
            &params.rules,
            self.call(&cancel),
        );
        let omnicaliber_core::execution::run::RunOutcome {
            report,
            skips: applicability,
            ..
        } = cancellable(&request, &cancel, work).await?;
        let blocking = report
            .artifacts()
            .iter()
            .flat_map(omnicaliber_core::execution::run_results::ArtifactReport::findings)
            .any(omnicaliber_core::execution::run_results::Diagnostic::gates);
        let errors = crate::report_errors(&report);
        let budget = match self.models.account() {
            Some(account) => Some(budget_status(&account.report()?, skipped_before)),
            None => None,
        };
        let incomplete = coverage_incomplete(
            report.completion() != omnicaliber_core::execution::run_results::Completion::Complete,
            budget.as_ref().map_or(0, |status| status.skipped_requests),
        );
        let findings = LintFinding::shown(&report, min_severity);
        Ok(Json(LintToolResult {
            findings,
            errors,
            skipped: SkippedRules::capture(&applicability, &report),
            unread: UnreadText::capture(&report),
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
                       rules check the proposed text once, which can cost money; with a budget \
                       they share its session ceiling."
    )]
    async fn fix(
        &self,
        Parameters(params): Parameters<fix::FixParams>,
        request: RequestContext<RoleServer>,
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
        let cancel = Cancellation::default();
        let work = fix::propose(
            &self.workspace_root,
            &paths,
            &params.rules,
            params.unsafe_fixes,
            self.call(&cancel),
        );
        let mut result = cancellable(&request, &cancel, work).await?;
        result.budget = self
            .models
            .account()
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

    fn call(&self, cancel: &Cancellation) -> ToolCall<'_> {
        ToolCall {
            models: &self.models,
            network: self.network.clone(),
            trusted: &self.trusted,
            cancel: cancel.clone(),
        }
    }

    /// Cumulative count of budget-skipped requests so far this session.
    fn budget_skipped(&self) -> Result<usize, String> {
        match self.models.account() {
            Some(account) => Ok(account.report()?.budget_skipped),
            None => Ok(0),
        }
    }

    #[tool(description = "List the built-in rules, with each rule's identifier, \
                       default severity, artifact type, the host services it needs \
                       (which can cost money), and its documentation: what triggers a finding, \
                       why it matters, and how to fix it. Use the documentation to understand and \
                       resolve a finding without a second call.")]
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
                    locality: rule.locality().id().to_owned(),
                    services: rule.services().iter().collect(),
                    summary: docs.summary.to_owned(),
                    rationale: docs.rationale.to_owned(),
                    fix: docs.fix.to_owned(),
                    limitations: docs
                        .limitations
                        .iter()
                        .map(|&text| text.to_owned())
                        .collect(),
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
                       Rules from plugins name their plugin instead of carrying documentation, and \
                       `unavailable` says why this server can't run a rule. \
                       Paths need not exist yet. Omit `paths` to report the repository default \
                       ruleset. This tool reads no checked files, starts no program, and calls no \
                       model."
    )]
    #[allow(
        clippy::unused_async,
        reason = "rmcp tool handlers are required to be async"
    )]
    async fn describe(
        &self,
        Parameters(params): Parameters<DescribeParams>,
    ) -> Result<Json<DescribeResult>, String> {
        let crate::Loaded {
            config, root, path, ..
        } = crate::read_config_from(None, &self.workspace_root)?;
        let registry = crate::composition::registry()?;
        let config = config.compile(&registry, &root)?;
        let host = omnicaliber_core::plugins::Host::new(
            config,
            self.trusted.programs(&self.workspace_root, path.as_deref()),
        )?;
        let project = |rules: Vec<omnicaliber_core::describe::RuleDescription>| {
            rules
                .into_iter()
                .map(|mut rule| {
                    if rule.plugin.is_some()
                        && rule.services.contains(&RuleService::DecisionModel)
                        && self.models.account().is_none()
                    {
                        // A worker rule can need a trusted folder as well.
                        rule.unavailable = Some(match rule.unavailable {
                            Some(blocked) => format!("{blocked}; it also {WORKER_NEEDS_BUDGET}"),
                            None => WORKER_NEEDS_BUDGET.into(),
                        });
                    }
                    EffectiveRule::from_description(rule)
                })
                .collect()
        };
        let files = if params.paths.is_empty() {
            vec![FileRules {
                path: None,
                rules: project(host.describe(None, &params.rules)?),
            }]
        } else {
            let inputs = params
                .paths
                .iter()
                .map(|raw| Ok(RunInput::file(&self.workspace_root, &validate_path(raw)?)))
                .collect::<Result<Vec<_>, String>>()?;
            let arguments = run::named(&inputs);
            let (files, _) = RunPlan::describe_paths(
                host,
                PlanRequest {
                    inputs,
                    arguments: Some(&arguments),
                    selected: &params.rules,
                    offered: RuleServices::of(&RuleService::ALL),
                    shows_skips: true,
                    reject: Reject::Plan,
                },
            )?;
            let described = files.into_iter().zip(&params.paths);
            described
                .map(|(file, raw)| FileRules {
                    path: Some(raw.clone()),
                    rules: project(file.rules),
                })
                .collect()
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
        // Static, human-authored strings selected by the launch mode; no
        // untrusted content is interpolated (tool-poisoning surface, ADR 0017).
        let files = if self.trusted.workspace_trusted() {
            "OmniCaliber itself never modifies files, but this server may run programs that the \
             workspace's configuration names, and those run with the user's permissions and may use the network."
        } else {
            "This server is read-only: it never modifies files and runs no program that the \
             workspace's configuration names."
        };
        let models = if self.models.account().is_some() {
            "It was started with a budget, so model calls are metered against a USD ceiling; when the ceiling is reached their requests are \
             skipped and the result is marked incomplete, so do not read an incomplete run as \
             clean."
        } else {
            "It was started without a budget, so model-backed rules that the configuration \
             enables run with no spending limit. If a call fails because a rule needs a \
             credential or --budget, calling again gives the same result: tell the user, or \
             name the other rules in `rules` and say which rules did not run."
        };
        let instructions = format!(
            "OmniCaliber checks documents (Markdown, HTML, SVG, email, PDF, structured data, \
             and images) against configured rules. Call `describe` with the paths you will write \
             to read the effective rules up front, so your output follows what is enforced; call \
             `lint` with workspace-relative paths to check files and act on the structured \
             findings; call `fix` to review proposed content; call `list_rules` to discover \
             available rules. {files} {models}"
        );
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_instructions(instructions)
    }
}

/// Run `work`, and stop it when the client cancels the request, so that it starts
/// no more workers or model calls.
async fn cancellable<T>(
    request: &RequestContext<RoleServer>,
    cancel: &Cancellation,
    work: impl Future<Output = T>,
) -> T {
    let mut work = Box::pin(work);
    tokio::select! {
        result = &mut work => result,
        () = request.ct.cancelled() => {
            cancel.cancel();
            work.await
        }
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
            Analysis::EmailAddresses,
            Analysis::Structured,
            Analysis::Html,
            Analysis::Email,
            Analysis::Pdf,
            Analysis::Svg,
            Analysis::SvgPixels,
            Analysis::ImagePixels,
            Analysis::ImageAlt,
            Analysis::LinkedSource,
            Analysis::SourceText,
        ] {
            assert_ne!(analysis.id(), "");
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
