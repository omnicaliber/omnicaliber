//! `describe` subcommand: report the effective ruleset for files or globs.
//!
//! The read-only inverse of a check (ADR 0024, internal/179). It resolves the
//! same rules `check` would run, through the shared `ScopedConfig::describe`
//! resolver, and reports them with resolved parameters, documentation, and the
//! blocks-vs-warns flag, without reading artifacts, calling a model, or
//! spending budget. The default JSON is a versioned agent contract; the
//! Markdown fragment is meant to be pasted into an agent-guidance file so the
//! guidance is derived from enforcement rather than hand-maintained.
use std::io::{self, Write};
use std::path::PathBuf;

use omnicaliber_core::describe::{Description, FileDescription, RuleDescription};

/// Serialization of the effective ruleset.
#[derive(Clone, Copy, Debug, clap::ValueEnum)]
pub(crate) enum DescribeFormat {
    /// Versioned JSON document (default), the machine-readable agent contract.
    Json,
    /// Human-readable text, one rule per block grouped by path.
    Text,
    /// A Markdown fragment suitable to paste into an agent-guidance file.
    Markdown,
}

/// Options for the `describe` subcommand.
#[derive(clap::Args)]
pub(crate) struct Options {
    /// Read rule configuration from a JSON or JSON5 file.
    #[arg(long, value_name = "FILE.json")]
    config: Option<PathBuf>,
    /// Report only these rules; repeat or separate IDs with commas.
    #[arg(long = "rule", value_name = "ID", value_delimiter = ',', value_parser = clap::builder::NonEmptyStringValueParser::new())]
    selected: Vec<String>,
    /// Serialization: json (default), text, or markdown.
    #[arg(long, value_enum, default_value_t = DescribeFormat::Json)]
    output_format: DescribeFormat,
    /// When expanding directory and glob inputs, do not read .gitignore or
    /// .ignore files. Hidden files and symlinks are still skipped.
    #[arg(long)]
    no_ignore: bool,
    /// Files or globs. With none, report the repository default ruleset.
    #[arg(value_name = "FILE")]
    files: Vec<PathBuf>,
}

/// Resolve the effective ruleset for each requested path and emit it.
pub(crate) fn run(options: Options) -> Result<u8, String> {
    let Options {
        config,
        selected,
        output_format,
        no_ignore,
        files: requested,
    } = options;
    // `describe` inspects paths, not content, so there is no stdin to read; the
    // MCP surface rejects "-" for the same reason. Guard before discovery, which
    // would otherwise pass "-" through as a literal file named "-".
    if requested.iter().any(|path| path.as_os_str() == "-") {
        return Err("describe inspects paths, not content; stdin ('-') is not supported".into());
    }
    let cwd = std::env::current_dir().map_err(|error| error.to_string())?;
    let (config, root) = crate::read_config_from(config.as_deref(), &cwd)?;
    let config = config.compile(&crate::composition::registry()?, &root)?;
    // No paths means the repository default set: base rules, no path overrides.
    // Given paths are expanded like `check`'s inputs so overrides resolve per
    // concrete file; a literal path passes through even if it does not exist
    // yet, which serves the "read the rules before writing the file" case.
    let files = if requested.is_empty() {
        vec![FileDescription {
            path: None,
            rules: config.describe(None, &selected)?,
            facets: config.describe_facets(None, &selected)?,
        }]
    } else {
        crate::discovery::resolve(&requested, !no_ignore, true)?
            .iter()
            .map(|path| {
                let absolute = cwd.join(path);
                let rules = config
                    .describe(Some(absolute.as_path()), &selected)
                    .map_err(|error| format!("{}: {error}", path.display()))?;
                let facets = config
                    .describe_facets(Some(absolute.as_path()), &selected)
                    .map_err(|error| format!("{}: {error}", path.display()))?;
                Ok::<_, String>(FileDescription {
                    path: Some(path.display().to_string()),
                    rules,
                    facets,
                })
            })
            .collect::<Result<Vec<_>, _>>()?
    };
    let document = Description::new(files);
    let rendered = match output_format {
        DescribeFormat::Json => {
            serde_json::to_string_pretty(&document).map_err(|error| error.to_string())?
        }
        DescribeFormat::Text => render_text(&document),
        DescribeFormat::Markdown => render_markdown(&document),
    };
    let mut out = io::stdout().lock();
    writeln!(out, "{rendered}").map_err(|error| error.to_string())?;
    Ok(0)
}

/// A path label for display; the repository default set has no path.
fn path_label(file: &FileDescription) -> &str {
    file.path.as_deref().unwrap_or("repository default")
}

/// One-line enforcement summary shared by the text and Markdown renderers.
fn enforcement(rule: &RuleDescription) -> String {
    let gate = if rule.blocks { "blocks" } else { "advisory" };
    let mut facts = format!("{} ({gate})", rule.severity);
    if rule.requires_remote_model {
        facts.push_str(", requires a remote model");
    }
    facts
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
                rule.analysis
            ));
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
            lines.push(format!("    {}", rule.summary));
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
            lines.push(format!(
                "- **`{}`** ({}, {}). {} _Fix:_ {}",
                rule.id, rule.severity, gate, rule.summary, rule.fix
            ));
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
