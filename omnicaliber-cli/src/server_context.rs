use std::{path::PathBuf, sync::Arc};

use omnicaliber_core::{
    Severity,
    decisions::OpenRouter,
    execution::{fix, run_results::RunReport},
};

use super::inputs::{self, Format, FormatOptions, LoadedInput};
use super::{
    Arguments, FileContext, FileResult, OutputFormat, composition, env_api_key_at, read_config_from,
};

/// Lint workspace-relative paths for MCP (ADR 0017, 0020). With
/// `provider` absent the surface is local-only: provider-backed rules are
/// dropped so a self-check loop cannot spend budget. With `provider` present
/// (the opt-in paid path), model-backed rules run and are metered against the
/// account the provider carries; the account's shared ledger enforces one
/// cumulative ceiling across every call in the session.
pub(crate) async fn run_structured_lint(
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
        inputs.push((absolute, key, rules));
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
pub(crate) fn structured_context(
    config: omnicaliber_core::config::ScopedConfig,
    provider: Option<OpenRouter>,
    urls: Option<Arc<omnicaliber_core::url_fetch::UrlRetrieval>>,
    min_severity: Severity,
) -> FileContext {
    let mut context = FileContext::local();
    context.urls = urls;
    context.config = Some(config);
    context.provider = provider;
    context.display.minimum = min_severity;
    context.output_format = OutputFormat::Json;
    context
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
    let context = structured_context(config, None, None, Severity::Info);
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
/// opt-in paid path (ADR 0020, internal/131). The provider carries the account,
/// so cloning it per call preserves one cumulative ledger across the session;
/// a decision cache lets repeated loops over unchanged content avoid re-spending.
/// Credentials are read from `OPENROUTER_API_KEY` in the environment or a `.env`
/// in the workspace root, matching the CLI; MCP never carries credentials.
pub(crate) async fn build_budget_provider(
    workspace_root: &std::path::Path,
    budget_path: &std::path::Path,
    args: &Arguments,
) -> Result<(OpenRouter, omnicaliber_core::accounting::Account), String> {
    let (config, _root) = read_config_from(None, workspace_root)?;
    let source = std::fs::read_to_string(workspace_root.join(budget_path))
        .map_err(|error| format!("{}: {error}", budget_path.display()))?;
    let assumptions = omnicaliber_core::accounting::Assumptions::parse(&source)?;
    // Execution account (planning = false): it enforces the ceiling, not just estimates.
    let account = omnicaliber_core::accounting::Account::new(assumptions, false)?;
    let key = if config.decisions.requires_key() {
        env_api_key_at(
            "OPENROUTER_API_KEY",
            args.no_env_file,
            args.env_file.as_deref(),
            workspace_root,
        )?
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
    let mut provider = config.decisions.build(&key)?;
    if !args.cache.no_cache {
        let cache = omnicaliber_core::decision_cache::DecisionCache::open(
            workspace_root
                .join(&args.cache.cache_dir)
                .join("decisions.sqlite3"),
            std::time::Duration::from_secs(args.cache.cache_ttl_seconds),
            &args.cache.cache_namespace,
        )
        .await?;
        provider = provider.with_cache(cache);
    }
    let provider = provider.with_account(account.clone())?;
    Ok((provider, account))
}

pub(crate) struct Workspace {
    pub(crate) root: PathBuf,
}

impl Workspace {
    pub(crate) fn load(root: Option<&std::path::Path>) -> Result<Self, String> {
        let root = root.unwrap_or(std::path::Path::new("."));
        let absolute = root
            .canonicalize()
            .map_err(|error| format!("cannot load workspace root {}: {error}", root.display()))?;
        if !absolute.is_dir() {
            return Err(format!(
                "workspace root {} is not a directory",
                root.display()
            ));
        }
        Ok(Self { root: absolute })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn workspace_loading_preserves_the_process_directory() -> Result<(), String> {
        let launch = std::env::current_dir().map_err(|error| error.to_string())?;
        let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
        let workspace = super::Workspace::load(Some(directory.path()))?;
        assert_eq!(
            workspace.root,
            directory
                .path()
                .canonicalize()
                .map_err(|error| error.to_string())?
        );
        assert_eq!(
            std::env::current_dir().map_err(|error| error.to_string())?,
            launch
        );
        let file = directory.path().join("file");
        std::fs::write(&file, "").map_err(|error| error.to_string())?;
        assert!(super::Workspace::load(Some(&file)).is_err());
        assert!(super::Workspace::load(Some(&directory.path().join("missing"))).is_err());
        Ok(())
    }
}
