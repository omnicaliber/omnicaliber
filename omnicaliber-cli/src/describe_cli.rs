//! `describe` subcommand: report the effective ruleset for files or globs.
//!
//! The read-only inverse of a check (ADR 0024, internal/179). It resolves the
//! same rules `check` would run, through core's plan (ADR 0065), and reports them with resolved parameters, documentation, and the
//! blocks-vs-warns flag, without reading artifacts, calling a model, or
//! spending budget. The default JSON is a versioned agent contract; the
//! Markdown fragment is meant to be pasted into an agent-guidance file so the
//! guidance is derived from enforcement rather than hand-maintained.
mod guidance;

use std::io::{self, Write};
use std::path::PathBuf;

use omnicaliber_core::describe::{Description, FileDescription, RuleDescription};
use omnicaliber_core::execution::run::{PlanRequest, Reject, RunPlan};
use omnicaliber_core::rule_services::{RuleService, RuleServices};

/// Serialization of the effective ruleset.
#[derive(Clone, Copy, Debug, clap::ValueEnum)]
pub(crate) enum DescribeFormat {
    /// Versioned JSON document (default), the machine-readable agent contract.
    Json,
    /// Human-readable text, one rule per block grouped by path.
    Text,
    /// A Markdown fragment suitable to paste into an agent-guidance file.
    Markdown,
    /// Compact Markdown instructions grouped by applicable paths.
    Guidance,
}

/// Options for the `describe` subcommand.
#[derive(clap::Args)]
pub(crate) struct Options {
    /// Read rule configuration from a JSON or JSON5 file.
    #[arg(long, value_name = "FILE.json")]
    config: Option<PathBuf>,
    /// Filter active rules by ID. Repeat or separate IDs with commas.
    /// For disabled rules, use rule explain ID --for FILE.
    #[arg(long = "rule", value_name = "ID", value_delimiter = ',', value_parser = clap::builder::NonEmptyStringValueParser::new())]
    selected: Vec<String>,
    /// Report guidance gaps on stderr without printing the rules. Conflicts with --output-format.
    ///
    /// Exit 1 if any active rule lacks both a usable instruction and a trigger.
    #[arg(long, conflicts_with = "output_format")]
    check_guidance: bool,
    /// Choose how to display the effective rules.
    #[arg(long, value_enum, default_value_t = DescribeFormat::Json)]
    output_format: DescribeFormat,
    /// Describe every file as this format, as when checking with `--format`.
    #[arg(long, value_name = "FORMAT")]
    format: Option<String>,
    /// When expanding directory and glob inputs, do not read .gitignore or
    /// .ignore files. Symlinks and version-control directories are still skipped.
    #[arg(long)]
    no_ignore: bool,
    /// Files or globs. With none, report the repository default ruleset.
    #[arg(value_name = "FILE")]
    files: Vec<PathBuf>,
}

/// Resolve the effective ruleset for each requested path and emit it.
pub(crate) fn run(options: Options) -> Result<u8, String> {
    let requested = options.files;
    let selected = options.selected;
    let explicit = options.config.as_deref();
    let format = options.format.as_deref();
    // `describe` inspects paths, not content, so there is no stdin to read; the
    // MCP surface rejects "-" for the same reason.
    if requested.iter().any(|path| crate::inputs::is_stdin(path)) {
        return Err("describe inspects paths, not content; stdin ('-') is not supported".into());
    }
    let cwd = std::env::current_dir().map_err(|error| error.to_string())?;
    let (config, config_path) = load_config(explicit, &cwd)?;
    let host = omnicaliber_core::plugins::Host::new(
        config.clone(),
        omnicaliber_core::extractors::ConfiguredPrograms::Allowed,
    )?
    .with_format(format);
    // No paths means the repository default set: base rules, no path overrides.
    // It depends on no input, so it needs no plan.
    let mut status = 0;
    let document = if requested.is_empty() {
        let files = vec![FileDescription {
            path: None,
            rules: host.describe(None, &selected)?,
            facets: config.describe_facets(None, &selected)?,
        }];
        Description::new(host.run_settings()?, files)
    } else {
        // Given paths are expanded like `check`'s inputs so overrides resolve per
        // concrete file; a literal path passes through even if it does not exist
        // yet, which serves the "read the rules before writing the file" case.
        let crate::discovery::Discovery { inputs, errors, .. } = crate::discovery::resolve(
            &requested,
            &crate::discovery::Filters {
                respect_ignore: !options.no_ignore,
                accepts: &crate::discovery::lintable(config.format_extensions()),
                exclusions: config.exclusions(),
                literal_only: false,
                force_exclude: false,
                baselines: &[],
                reaches_set: &|_| Ok(false),
            },
            &cwd,
        )?;
        for error in &errors {
            eprintln!("{error}");
            status = 2;
        }
        let unmatched = if errors.is_empty()
            && crate::unmatched_overrides::covers_project(&requested, config.root())
        {
            crate::unmatched_overrides::find(&config, &inputs, &[], &host.file_sets(&selected)?)
        } else {
            Vec::new()
        };
        let settings = host.run_settings()?;
        let (files, skips) = RunPlan::describe_paths(
            host,
            PlanRequest {
                inputs,
                arguments: Some(&crate::file_sets::requested(&requested)),
                selected: &selected,
                offered: RuleServices::of(&RuleService::ALL),
                shows_skips: true,
                reject: Reject::Plan,
            },
        )?;
        for line in skips.summary() {
            eprintln!("{line}");
        }
        for entry in &unmatched {
            eprintln!("{}", entry.line());
        }
        Description::new(settings, files)
    };
    if options.check_guidance {
        return Ok(status.max(check_guidance(&document)));
    }
    let path = config_path
        .as_deref()
        .map(|p| p.strip_prefix(&cwd).unwrap_or(p));
    let rendered = match options.output_format {
        DescribeFormat::Json => {
            serde_json::to_string_pretty(&document).map_err(|error| error.to_string())?
        }
        DescribeFormat::Guidance => {
            guidance::render(&document, !selected.is_empty(), path, explicit, format)?
        }
        DescribeFormat::Text => render_text(&document),
        DescribeFormat::Markdown => render_markdown(&document),
    };
    let mut out = io::stdout().lock();
    writeln!(out, "{rendered}").map_err(|error| error.to_string())?;
    Ok(status)
}

fn load_config(
    explicit: Option<&std::path::Path>,
    cwd: &std::path::Path,
) -> Result<(omnicaliber_core::config::ScopedConfig, Option<PathBuf>), String> {
    let mut loaded = crate::read_config_from(explicit, cwd)?;
    if crate::sandbox::external_only()? {
        loaded.config.sandbox_only()?;
    }
    if let Some(installation) = crate::sandbox::resolve(None, None).map_err(|e| format!("{e:#}"))? {
        installation.configure(&mut loaded.config)?;
    }
    let crate::Loaded {
        config,
        root,
        notice,
        path: config_path,
    } = loaded;
    let config = config.compile(&crate::composition::registry()?, &root)?;
    if let Some(notice) = notice {
        eprintln!("{notice}");
    }
    Ok((config, config_path))
}

pub(crate) fn explain(
    id: &str,
    requested: &[PathBuf],
    explicit: Option<&std::path::Path>,
) -> Result<u8, String> {
    if crate::discovery::traverses(requested)
        || requested.iter().any(|path| crate::inputs::is_stdin(path))
    {
        return Err("--for needs literal file paths".into());
    }
    let cwd = std::env::current_dir().map_err(|error| error.to_string())?;
    let (config, config_path) = load_config(explicit, &cwd)?;
    let files = requested
        .iter()
        .map(|path| {
            let path = path.to_str().ok_or("file path must be UTF-8")?;
            let policy = config.explain_rule(&cwd.join(path), id)?;
            Ok::<_, String>(serde_json::json!({"path": path, "policy": policy}))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let config_path = serde_json::to_value(config_path).map_err(|e| e.to_string())?;
    let report = serde_json::json!({
        "version": 1, "rule": id, "config": config_path, "files": files,
        "scope": "configuration only; no checks ran"
    });
    writeln!(io::stdout().lock(), "{report:#}").map_err(|e| e.to_string())?;
    Ok(0)
}

fn check_guidance(document: &Description) -> u8 {
    let mut status = 0;
    for file in &document.files {
        for rule in &file.rules {
            if rule.guidance.is_some() || rule.summary.is_some() {
                continue;
            }
            let reason = if rule.has_guidance_template {
                "guidance template is invalid or cannot resolve with effective options"
            } else {
                "manifest has no guidance"
            };
            let path = omnicaliber_core::reporting::escape_line(path_label(file));
            eprintln!("{path}: {}: {reason}", rule.id);
            status = 1;
        }
    }
    status
}

/// A path label for display; the repository default set has no path.
fn path_label(file: &FileDescription) -> &str {
    file.path.as_deref().unwrap_or("repository default")
}

/// One-line enforcement summary shared by the text and Markdown renderers.
fn enforcement(rule: &RuleDescription) -> String {
    let gate = if rule.blocks { "blocks" } else { "advisory" };
    let mut facts = format!("{} ({gate})", rule.severity);
    if !rule.allow_inline_suppression {
        facts.push_str(", forbids inline suppression");
    }
    if rule.locality == omnicaliber_core::rules::Locality::Project.id() {
        facts.push_str(", can depend on other files");
    }
    let services = RuleServices::of(&rule.services);
    if !services.is_empty() {
        facts = format!("{facts}, needs {services}");
    }
    facts
}

/// What supplies the check: a built-in rule's analysis, or a plugin.
fn supplier(rule: &RuleDescription) -> String {
    match (&rule.plugin, &rule.analysis) {
        (Some(plugin), _) => format!("plugin {} {}", plugin.id, plugin.version),
        (None, analysis) => analysis.clone().unwrap_or_default(),
    }
}

fn origin(rule: &RuleDescription) -> Option<String> {
    let source = rule.source.as_ref()?;
    let mut label = format!("Enabled by {}", source.origin);
    if !source.configured_by.is_empty() && source.configured_by != [source.origin.as_str()] {
        label.push_str(", configured by ");
        label.push_str(&source.configured_by.join(", "));
    }
    Some(label)
}

fn render_text(document: &Description) -> String {
    let mut lines = Vec::new();
    for file in &document.files {
        lines.push(path_label(file).to_owned());
        if file.rules.is_empty() {
            lines.push("  (no rules enforced)".to_owned());
        }
        for rule in &file.rules {
            lines.push(format!(
                "  {}: {}, {}",
                rule.id,
                enforcement(rule),
                supplier(rule)
            ));
            if let Some(label) = origin(rule) {
                lines.push(format!("    {label}"));
            }
            if rule
                .options
                .as_object()
                .is_some_and(|options| !options.is_empty())
            {
                lines.push(format!("    options: {}", rule.options));
            }
            if let Some(threshold) = rule.confidence_threshold {
                lines.push(format!("    confidence threshold: {threshold}"));
            }
            if let Some(required) = &rule.requires {
                lines.push(format!("    requires conceptual type: {required}"));
            }
            if let Some(derivations) = &rule.derivations {
                lines.push(format!("    derivations: {}", derivations.join(", ")));
            }
            if let Some(projections) = &rule.projections {
                lines.push(format!("    projections: {projections}"));
            }
            if let Some(sets) = &rule.sets {
                lines.push(format!("    sets: {sets}"));
            }
            lines.extend(rule.summary.iter().map(|summary| format!("    {summary}")));
        }
        for facet in &file.facets {
            let how = if facet.model_classified {
                format!("model Choice (threshold {}) or signals", facet.threshold)
            } else {
                "deterministic signals only".to_owned()
            };
            lines.push(format!(
                "  facet {} @{}: {} [{}]",
                facet.namespace,
                facet.version,
                how,
                facet.options.join(", ")
            ));
            for signal in &facet.signals {
                lines.push(format!(
                    "    signal {} <- front_matter {:?} paths {:?} filenames {:?}",
                    signal.conceptual_type, signal.front_matter, signal.paths, signal.filenames
                ));
            }
            for activation in &facet.activates {
                lines.push(format!(
                    "    {} activates: {}",
                    activation.conceptual_type,
                    activation.rules.join(", ")
                ));
            }
        }
    }
    lines.join("\n")
}

fn render_markdown(document: &Description) -> String {
    let mut lines = vec![
        "## Enforced documentation rules".to_owned(),
        String::new(),
        "Generated by `omnicaliber describe`. Rules marked **blocks** fail the check; \
         address them before finishing. Advisory rules are reported but do not fail the run."
            .to_owned(),
    ];
    for file in &document.files {
        lines.push(String::new());
        lines.push(format!("### `{}`", path_label(file)));
        lines.push(String::new());
        if file.rules.is_empty() {
            lines.push("No rules are enforced here.".to_owned());
            continue;
        }
        for rule in &file.rules {
            let gate = if rule.blocks {
                "**blocks**"
            } else {
                "advisory"
            };
            let guidance = match (&rule.summary, &rule.fix) {
                (Some(summary), Some(fix)) => format!("{summary} _Fix:_ {fix}"),
                _ => format!("Supplied by {}.", supplier(rule)),
            };
            lines.push(format!(
                "- **`{}`** ({}, {gate}). {guidance}",
                rule.id, rule.severity
            ));
            if let Some(label) = origin(rule) {
                lines.push(format!("  - {label}."));
            }
            if !rule.allow_inline_suppression {
                lines.push("  - Comments cannot suppress this rule.".into());
            }
            if rule
                .options
                .as_object()
                .is_some_and(|options| !options.is_empty())
            {
                lines.push(format!("  - Options: `{}`", rule.options));
            }
            if let Some(threshold) = rule.confidence_threshold {
                lines.push(format!("  - Confidence threshold: {threshold}"));
            }
            if let Some(required) = &rule.requires {
                lines.push(format!("  - Requires conceptual type: `{required}`"));
            }
            if let Some(derivations) = &rule.derivations {
                lines.push(format!("  - Derivations: `{}`", derivations.join("`, `")));
            }
            if let Some(sets) = &rule.sets {
                lines.push(format!("  - Sets of files: `{sets}`"));
            }
        }
        for facet in &file.facets {
            let how = if facet.model_classified {
                format!("model `Choice` (threshold {})", facet.threshold)
            } else {
                "deterministic signals only".to_owned()
            };
            lines.push(format!(
                "- Facet `{}` (v{}): classified by {}; candidates: {}.",
                facet.namespace,
                facet.version,
                how,
                facet.options.join(", ")
            ));
            for activation in &facet.activates {
                lines.push(format!(
                    "  - `{}` activates: {}",
                    activation.conceptual_type,
                    activation.rules.join(", ")
                ));
            }
        }
    }
    lines.join("\n")
}
