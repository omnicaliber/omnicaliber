use std::{path::PathBuf, sync::Arc};

use omnicaliber_core::{
    Severity,
    execution::{fix, run_results::RunReport},
    extractors::ConfiguredPrograms,
};

use super::applicability::Applicability;
use super::file_sets::{self, FileSets};
use super::model_services::{Providers, SessionModels};
use super::{FileContext, FileResult, Loaded, OutputFormat, composition, read_config_from};

/// Folders whose configurations may name programs to run, and whether the
/// workspace was in one at launch (ADR 0058). Both are fixed for the session, so
/// neither a repository's configuration nor a workspace directory replaced later
/// can gain trust.
#[derive(Clone, Debug)]
pub(crate) struct TrustedFolders {
    folders: Vec<PathBuf>,
    workspace_trusted: bool,
}

impl TrustedFolders {
    /// Resolve the folders a person named at launch. A relative path would
    /// trust whichever workspace the client opened, so it is rejected.
    pub(crate) fn new(
        folders: &[PathBuf],
        workspace_root: &std::path::Path,
    ) -> Result<Self, String> {
        let folders = folders
            .iter()
            .map(|folder| {
                let name = folder.display();
                if !folder.is_absolute() {
                    return Err(format!(
                        "--allow-config-commands {name}: use an absolute path; a relative path \
                         or an unexpanded ~ would not name one fixed folder"
                    ));
                }
                let resolved = folder
                    .canonicalize()
                    .map_err(|error| format!("--allow-config-commands {name}: {error}"))?;
                if !resolved.is_dir() {
                    return Err(format!("--allow-config-commands {name}: not a directory"));
                }
                Ok(resolved)
            })
            .collect::<Result<_, _>>()?;
        let mut trusted = Self {
            folders,
            workspace_trusted: false,
        };
        trusted.workspace_trusted = trusted.contains(workspace_root);
        Ok(trusted)
    }

    /// Whether this session may run programs the configuration names.
    pub(crate) const fn workspace_trusted(&self) -> bool {
        self.workspace_trusted
    }

    /// Whether `path` resolves to one of the folders or something below it.
    /// Comparison is by whole components, so `app` doesn't cover `app-old`.
    fn contains(&self, path: &std::path::Path) -> bool {
        path.canonicalize()
            .is_ok_and(|path| self.folders.iter().any(|folder| path.starts_with(folder)))
    }

    /// Whether the workspace's configuration may name programs to run.
    ///
    /// The workspace must have been trusted at launch. It, the configuration file,
    /// and the directory where the search found that file must all still resolve
    /// inside a trusted folder. Commands resolve against that directory, so a link
    /// from an untrusted directory to a trusted configuration would otherwise run
    /// the directory's own copy of the program.
    /// `config` is the file that was read. Another search could find a different one.
    pub(crate) fn programs(
        &self,
        workspace_root: &std::path::Path,
        config: Option<&std::path::Path>,
    ) -> ConfiguredPrograms {
        let trusted = self.workspace_trusted
            && config.is_some_and(|config| {
                self.contains(workspace_root)
                    && self.contains(config)
                    && config.parent().is_some_and(|parent| self.contains(parent))
            });
        if trusted {
            ConfiguredPrograms::Allowed
        } else {
            ConfiguredPrograms::Blocked {
                hint: "a person can allow it by starting the server with \
                       --allow-config-commands and the absolute path of a folder that holds \
                       the workspace, its configuration, and the file that configuration \
                       resolves to",
            }
        }
    }
}

/// The services and limits of one MCP tool call.
pub(crate) struct ToolCall<'a> {
    pub(crate) models: &'a SessionModels,
    pub(crate) network: crate::Network,
    pub(crate) trusted: &'a TrustedFolders,
    /// Raised when the client cancels the request.
    pub(crate) cancel: omnicaliber_core::cancellation::Cancellation,
}

/// Lint workspace-relative paths for MCP (ADR 0017). It runs the rules that the
/// CLI would run (ADR 0060). With a budget, one ledger caps what models cost
/// across every call in the session (ADR 0020).
pub(crate) async fn run_structured_lint(
    workspace_root: &std::path::Path,
    paths: &[PathBuf],
    selected: &[String],
    min_severity: Severity,
    call: ToolCall<'_>,
) -> Result<(RunReport, Applicability), String> {
    let ToolCall {
        models,
        network,
        trusted,
        cancel,
    } = call;
    let Loaded {
        config,
        root,
        path: config_path,
        ..
    } = read_config_from(None, workspace_root)?;
    let providers = Providers::of(&config);
    let config = config.compile(&composition::registry()?, &root)?;
    let mut context = structured_context(
        config,
        Some(network),
        min_severity,
        trusted.programs(workspace_root, config_path.as_deref()),
        &cancel,
    )?;
    // `omnicaliber-sync` paths resolve against the workspace, never the
    // server's working directory.
    context.checkout = crate::linked_files::Checkout::new(workspace_root.to_path_buf());
    let host = context.host()?;
    let config = host.configuration();
    let named: Vec<_> = paths.iter().map(|path| workspace_root.join(path)).collect();
    let due = host.due_file_sets(&file_sets::named(&named), selected)?;
    let mut applicability = Applicability::for_run(&due);
    let mut inputs = Vec::new();
    for (path, absolute) in paths.iter().zip(&named) {
        let known = config.format(None, path);
        // Only a file-set rule can read a member with an unknown extension.
        if known.is_err() && due.rules.iter().any(|rule| rule.holds(absolute)) {
            continue;
        }
        let input = Some(absolute.as_path());
        let selection = config
            .select(input, selected)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let rules = match known {
            Ok(format) => applicability
                .narrow(host, path, input, format, selection)
                .map_err(|error| format!("{}: {error}", path.display()))?,
            // Checking the file reports the error; the other files still run.
            Err(_) => applicability.unreadable(),
        };
        let key = path.to_string_lossy().into_owned();
        inputs.push((absolute.clone(), key, rules));
    }
    applicability.require(selected)?;
    let models = models
        .connect(&providers, host, inputs.iter().map(|(_, _, rules)| rules))
        .await?;
    context.use_models(models);
    context.file_sets = FileSets::new(due, workspace_root.to_path_buf());
    let context = Arc::new(context);
    context.run_file_sets(Vec::new()).await?;
    let checked: Vec<_> = inputs.iter().map(|(path, ..)| path.clone()).collect();
    let mut report = RunReport::new(Vec::new(), false);
    for (path, key, rules) in inputs {
        if cancel.cancelled() {
            report = report.merge(FileResult::failed(&key, "cancelled".into()).report);
            continue;
        }
        let worker = Arc::clone(&context);
        let report_key = key.clone();
        // Lint is CPU-bound; run it off the reactor so the stdio JSON-RPC loop
        // stays responsive while a pass runs.
        let result = tokio::task::spawn_blocking(move || {
            let runtime = tokio::runtime::Handle::current();
            runtime.block_on(worker.check(&path, &key, &rules))
        })
        .await
        .unwrap_or_else(|error| {
            FileResult::failed(&report_key, format!("file worker failed: {error}"))
        });
        report = report.merge(result.report);
    }
    for result in context.unchecked_file_sets(&checked)? {
        report = report.merge(result.report);
    }
    Ok((report, applicability))
}

/// Shared policy and collector for MCP lint and fix validation.
pub(crate) fn structured_context(
    config: omnicaliber_core::config::ScopedConfig,
    network: Option<crate::Network>,
    min_severity: Severity,
    programs: ConfiguredPrograms,
    cancel: &omnicaliber_core::cancellation::Cancellation,
) -> Result<FileContext, String> {
    let mut context = FileContext::local();
    context.cancel = cancel.clone();
    // The language server has no network and leaves out the rules that read
    // project relationships, so it doesn't load their inputs.
    context.references = config
        .project_inputs()
        .filter(|_| network.is_some())
        .map(|path| {
            crate::reference_inputs::ReferenceInputs::read(
                &path,
                &config,
                &crate::read_log::ReadLog::default(),
            )
        })
        .transpose()?;
    context.network = network;
    context.set_host(omnicaliber_core::plugins::Host::new(config, programs)?);
    context.display.minimum = min_severity;
    context.output_format = Some(OutputFormat::Json);
    Ok(context)
}

/// A finding reduced to what the LSP server needs: the resolved display
/// severity, the primary half-open UTF-8 byte span, and any machine-applicable
/// fix, all in source byte coordinates. The byte-to-wire column conversion
/// happens in the LSP layer, at one place, never here (ADR 0027).
pub(crate) struct LspFinding {
    /// Stable rule identifier, carried into the diagnostic `code`.
    pub(crate) rule_id: String,
    /// Published documentation, for first-party rules.
    pub(crate) documentation_url: Option<String>,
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

impl LspFinding {
    fn capture(
        finding: &omnicaliber_core::execution::run_results::Diagnostic,
        registry: &omnicaliber_core::rule_definition::Registry,
    ) -> Self {
        let primary = finding.primary();
        // A plugin rule can report a position in one of its named sources. The
        // buffer has no such position, so name it in the message instead.
        let (message, span) = match &primary.path {
            Some(path) => (
                format!(
                    "{path}:{}:{}: {}",
                    primary.line, primary.column, finding.message
                ),
                0..0,
            ),
            None => (finding.message.clone(), primary.span.clone()),
        };
        Self {
            rule_id: finding.rule_id.as_str().into(),
            severity: finding.severity(),
            documentation_url: registry
                .get(finding.rule_id.as_str())
                .and_then(|rule| rule.metadata().documentation_url()),
            message,
            span,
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
        }
    }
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

/// One editor buffer to lint.
pub(crate) struct BufferRequest<'a> {
    pub(crate) workspace_root: &'a std::path::Path,
    /// Identifies the buffer for format detection and path-scoped
    /// configuration. It need not exist on disk.
    pub(crate) path: &'a std::path::Path,
    /// Overrides format detection.
    pub(crate) format: Option<&'a str>,
    /// The text to analyze, rather than the path's bytes on disk.
    pub(crate) text: &'a str,
    /// Every open buffer, which linked files and named `sources` prefer to disk.
    pub(crate) buffers: Vec<(PathBuf, String)>,
    /// Decides whether the configuration that applies may name programs to run.
    pub(crate) trusted: &'a TrustedFolders,
    pub(crate) cancel: omnicaliber_core::cancellation::Cancellation,
}

/// One failure, and where in the file it happened when that is known.
#[derive(Debug)]
pub(crate) struct LocatedError {
    pub(crate) message: String,
    pub(crate) span: Option<std::ops::Range<usize>>,
}

/// What an editor shows for one buffer.
#[derive(Default)]
pub(crate) struct BufferReport {
    /// Findings with resolved severity and any fixes.
    pub(crate) findings: Vec<LspFinding>,
    /// Failures, except those of `blocked` rules.
    pub(crate) errors: Vec<LocatedError>,
    /// Rules that need a program which the server may not start.
    pub(crate) blocked: std::collections::BTreeSet<String>,
    /// Rules that need a service which the language server doesn't offer.
    pub(crate) unserved: std::collections::BTreeSet<String>,
}

/// Lint one in-memory editor buffer. A rule that needs a model, the network, or
/// other project files is left out, so editing never spends (ADR 0027). Shares
/// `evaluate` and the severity/confidence policy with the `check` surface so a
/// buffer's diagnostics equal a one-shot run of its text.
pub(crate) async fn run_buffer_lint(request: BufferRequest<'_>) -> Result<BufferReport, String> {
    let BufferRequest {
        workspace_root,
        path,
        format: named,
        text,
        buffers,
        trusted,
        cancel,
    } = request;
    let Loaded {
        config,
        root,
        path: config_path,
        ..
    } = read_config_from(None, workspace_root)?;
    let programs = trusted.programs(workspace_root, config_path.as_deref());
    let registry = composition::registry()?;
    let config = config.compile(&registry, &root)?;
    let mut context = structured_context(config, None, Severity::Info, programs, &cancel)?;
    context.plugins = context.plugins.map(|host| {
        host.with_buffers(buffers.iter().cloned())
            .with_format(named)
    });
    // Linked files resolve against the workspace, preferring unsaved buffers.
    context.checkout =
        crate::linked_files::Checkout::new(workspace_root.to_path_buf()).with_buffers(buffers);
    let host = context.host()?;
    let config = host.configuration();
    let absolute = workspace_root.join(path);
    let input = Some(absolute.as_path());
    let name = |error| format!("{}: {error}", path.display());
    let rules = config.select(input, &[]).map_err(name)?;
    let format = config.format(named, path)?;
    // An editor buffer is text; binary formats need their file bytes.
    if !format.is_text() {
        return Err(format!(
            "{}: {} input is not served over a text buffer; run `omnicaliber` on the file",
            path.display(),
            format.name()
        ));
    }
    // An editor lints one buffer at a time, so a note for each skipped rule
    // would repeat on every keystroke. `describe` lists what runs.
    let rules = Applicability::default()
        .narrow(host, path, input, format, rules)
        .map_err(name)?;
    let (rules, others) = context.split_services(&rules)?;
    let bytes = omnicaliber_core::execution::views::FileInput::Bytes(text.as_bytes());
    let models = crate::FileModels::default();
    // Text fails classification only for want of a model.
    let gate = context
        .type_gate((format, bytes, input), &rules, &models)
        .await?;
    let unserved = others
        .iter()
        .chain(gate.failed.iter().map(|(rule, _)| rule))
        .map(ToString::to_string)
        .collect();
    let rules = gate.narrow(&rules);
    // Blocked rules stay in the run and fail there, so that directives naming
    // them aren't reported as unused.
    let ids = rules.ids();
    let blocked = if ids.is_empty() {
        std::collections::BTreeSet::new()
    } else {
        host.describe(input, &ids)
            .map_err(name)?
            .into_iter()
            .filter(|rule| rule.unavailable.is_some())
            .map(|rule| rule.id)
            .collect()
    };
    let report = Box::pin(context.report_file(
        &path.display().to_string(),
        &rules,
        &models,
        crate::CheckedFile {
            path: &absolute,
            format,
            content: bytes,
            input,
            admission: None,
        },
    ))
    .await?
    .report;
    // Failures name their rule or input stage, so the editor can say what failed.
    let errors = super::report_errors_except(&report, &blocked);
    let filter = context.filter();
    let findings = report
        .artifacts()
        .iter()
        .flat_map(omnicaliber_core::execution::run_results::ArtifactReport::findings)
        .filter(|finding| filter.includes(finding))
        .map(|finding| LspFinding::capture(finding, &registry))
        .collect();
    Ok(BufferReport {
        findings,
        errors,
        blocked,
        unserved,
    })
}

/// Whether the workspace's configuration names `path` as a `sources` entry. A
/// configuration that doesn't load names none; each check reports why.
pub(crate) fn names_source(workspace_root: &std::path::Path, path: &std::path::Path) -> bool {
    read_config_from(None, workspace_root)
        .is_ok_and(|loaded| loaded.config.names_source(&loaded.root, path))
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
        // A broken configuration is reported by each request, which reads it afresh.
        if let Some(notice) = crate::config_file::find(None, &absolute)
            .ok()
            .and_then(|found| found.notice)
        {
            eprintln!("{notice}");
        }
        Ok(Self { root: absolute })
    }
}

#[cfg(test)]
mod tests {
    use super::{ConfiguredPrograms, TrustedFolders};

    fn programs(
        trusted: &TrustedFolders,
        workspace: &std::path::Path,
    ) -> Result<ConfiguredPrograms, String> {
        let config = crate::config_file::find(None, workspace)?.path;
        Ok(trusted.programs(workspace, config.as_deref()))
    }

    fn allowed(
        folders: &[std::path::PathBuf],
        workspace: &std::path::Path,
    ) -> Result<bool, String> {
        Ok(
            programs(&TrustedFolders::new(folders, workspace)?, workspace)?
                == ConfiguredPrograms::Allowed,
        )
    }

    #[test]
    fn trust_covers_a_folder_and_below_but_not_its_siblings() -> Result<(), String> {
        let text = |error: std::io::Error| error.to_string();
        let directory = tempfile::tempdir().map_err(text)?;
        let root = directory.path();
        for name in ["work/app", "work/app-old"] {
            let workspace = root.join(name);
            std::fs::create_dir_all(&workspace).map_err(text)?;
            std::fs::write(workspace.join("omnicaliber.json"), "{}").map_err(text)?;
        }
        let app = vec![root.join("work/app")];
        assert!(allowed(&app, &root.join("work/app"))?);
        assert!(!allowed(&app, &root.join("work/app-old"))?);
        let work = vec![root.join("work")];
        assert!(allowed(&work, &root.join("work/app-old"))?);
        assert!(!allowed(&[], &root.join("work/app"))?);
        Ok(())
    }

    #[test]
    fn trusted_folders_must_be_absolute_directories() -> Result<(), String> {
        let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
        let file = directory.path().join("file");
        std::fs::write(&file, "").map_err(|error| error.to_string())?;
        for folder in [
            ".".into(),
            "~/work".into(),
            directory.path().join("missing"),
            file,
        ] {
            assert!(TrustedFolders::new(&[folder], directory.path()).is_err());
        }
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn linked_configurations_need_both_ends_trusted() -> Result<(), String> {
        let text = |error: std::io::Error| error.to_string();
        let directory = tempfile::tempdir().map_err(text)?;
        let (mine, cloned) = (
            directory.path().join("mine"),
            directory.path().join("cloned"),
        );
        for workspace in [&mine, &cloned] {
            std::fs::create_dir(workspace).map_err(text)?;
        }
        std::fs::write(mine.join("omnicaliber.json"), "{}").map_err(text)?;
        std::os::unix::fs::symlink(
            mine.join("omnicaliber.json"),
            cloned.join("omnicaliber.json"),
        )
        .map_err(text)?;
        // Trusting the target doesn't trust the workspace that links to it, and
        // trusting the workspace doesn't trust a target outside it.
        for folder in [&mine, &cloned] {
            assert!(!allowed(std::slice::from_ref(folder), &cloned)?);
        }
        assert!(allowed(&[mine, cloned.clone()], &cloned)?);
        Ok(())
    }

    /// Trusting a subdirectory doesn't trust a parent's configuration, even one
    /// that links back into the trusted folder.
    #[cfg(unix)]
    #[test]
    fn configurations_found_in_a_parent_need_that_parent_trusted() -> Result<(), String> {
        let text = |error: std::io::Error| error.to_string();
        let directory = tempfile::tempdir().map_err(text)?;
        let repository = directory.path().join("repository");
        let app = repository.join("app");
        std::fs::create_dir_all(repository.join(".git")).map_err(text)?;
        std::fs::create_dir(&app).map_err(text)?;
        std::fs::write(app.join("policy.json"), "{}").map_err(text)?;
        std::os::unix::fs::symlink(app.join("policy.json"), repository.join("omnicaliber.json"))
            .map_err(text)?;
        assert!(!allowed(std::slice::from_ref(&app), &app)?);
        assert!(allowed(&[repository], &app)?);
        Ok(())
    }

    async fn lint(
        root: &std::path::Path,
        name: &str,
        text: &str,
    ) -> Result<super::BufferReport, String> {
        super::run_buffer_lint(super::BufferRequest {
            workspace_root: root,
            path: std::path::Path::new(name),
            format: None,
            text,
            buffers: Vec::new(),
            trusted: &super::TrustedFolders::new(&[], root)?,
            cancel: omnicaliber_core::cancellation::Cancellation::default(),
        })
        .await
    }

    #[tokio::test]
    async fn blocked_rules_are_listed_apart_from_failures() -> Result<(), String> {
        let text = |error: std::io::Error| error.to_string();
        let directory = tempfile::tempdir().map_err(text)?;
        let root = directory.path().canonicalize().map_err(text)?;
        let plugins = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/plugins");
        std::fs::write(
            root.join("omnicaliber.json"),
            serde_json::json!({
                "plugins": [
                    {"manifest": plugins.join("phrases.json"), "version": "1.0.0"},
                    {"manifest": plugins.join("notes.json"), "version": "1.0.0"}
                ],
                "formats": {"notes": {"id": "notes/text", "options": {}}},
                "rules": {
                    "omnicaliber/no-em-dash": {},
                    "omnicaliber/unused-suppression": {},
                    "phrases/avoid": {"options": {"phrase": "a"}}
                }
            })
            .to_string(),
        )
        .map_err(text)?;
        let source = "<!-- omnicaliber-disable-next-line phrases/avoid -->\na — b\n";
        let report = lint(&root, "draft.md", source).await?;
        assert_eq!(report.findings.len(), 1, "the directive isn't unused");
        assert_eq!(report.findings[0].rule_id, "omnicaliber/no-em-dash");
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert!(report.blocked.iter().eq(["phrases/avoid"]));

        let report = lint(&root, "a.notes", "text: a — b").await?;
        assert!(report.findings.is_empty());
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert!(report.blocked.contains("omnicaliber/no-em-dash"));

        // Bundled grammars run in process.
        let report = lint(&root, "a.py", "# a — b\nx = '—'\n").await?;
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_eq!(report.findings.len(), 1);
        assert_eq!(report.findings[0].span, 4..7);
        Ok(())
    }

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

    #[cfg(unix)]
    #[test]
    fn a_workspace_replaced_after_launch_does_not_gain_trust() -> Result<(), String> {
        let text = |error: std::io::Error| error.to_string();
        let directory = tempfile::tempdir().map_err(text)?;
        let (mine, cloned) = (
            directory.path().join("mine"),
            directory.path().join("cloned"),
        );
        for workspace in [&mine, &cloned] {
            std::fs::create_dir(workspace).map_err(text)?;
            std::fs::write(workspace.join("omnicaliber.json"), "{}").map_err(text)?;
        }
        let trusted = TrustedFolders::new(std::slice::from_ref(&mine), &cloned)?;
        std::fs::remove_dir_all(&cloned).map_err(text)?;
        std::os::unix::fs::symlink(&mine, &cloned).map_err(text)?;
        assert!(matches!(
            programs(&trusted, &cloned)?,
            ConfiguredPrograms::Blocked { .. }
        ));
        assert!(!trusted.workspace_trusted());
        Ok(())
    }

    #[tokio::test]
    async fn binary_and_unknown_formats_are_not_linted_as_buffers() -> Result<(), String> {
        let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
        std::fs::write(
            directory.path().join("omnicaliber.json"),
            r#"{"rules": {"omnicaliber/no-em-dash": {}}}"#,
        )
        .map_err(|error| error.to_string())?;
        for name in ["talk.wav", "paper.pdf", "chart.png"] {
            let error = lint(directory.path(), name, "binary—bytes")
                .await
                .err()
                .unwrap_or_default();
            assert!(error.contains("not served over a text buffer"), "{error}");
        }
        let error = lint(directory.path(), "paper.tex", "text—here")
            .await
            .err()
            .unwrap_or_default();
        assert!(error.contains("unknown file extension `.tex`"), "{error}");
        let report = lint(directory.path(), "notes.md", "text—here").await?;
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_eq!(report.findings.len(), 1);
        Ok(())
    }
}
