//! Explicit, budgeted generation of review-only Markdown and MDX suggestions.
use omnicaliber_core::reporting::{escape_line, escape_lines};
use std::{ops::Range, path::PathBuf, time::Duration};

use omnicaliber_core::{
    accounting::{Account, Assumptions, RequestContext},
    artifacts::markdown::{Document, NodeKind, Syntax},
    cancellation::Cancellation,
    config::ScopedConfig,
    decisions::DecisionOutcome,
    execution::{
        fix::{Fix, FixSafety},
        lint_document_sync, lint_source_text,
        run_input::RunInput,
        run_results::Diagnostic,
    },
    formats::Format,
    proposals::{
        Proposal, ProposalCache, ProposalClient, ProposalConfig, ProposalRequest, Validation,
    },
    rules::{Rule, catalog::Analysis},
};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Clone, Copy, clap::ValueEnum)]
enum OutputFormat {
    Text,
    Json,
}

#[derive(clap::Args)]
pub(crate) struct Options {
    /// Markdown or MDX files, directories, or globs. Source files are never modified.
    #[arg(required = true)]
    files: Vec<PathBuf>,
    /// Normal rule configuration (JSON/JSON5); otherwise use directory discovery.
    #[arg(long, value_name = "FILE.json")]
    config: Option<PathBuf>,
    /// Generation model, endpoint, token cap, deadline, and style policy (JSON/JSON5).
    #[arg(long)]
    generation_config: PathBuf,
    /// Price assumptions with a mandatory finite run budget (JSON/JSON5).
    #[arg(long, value_name = "FILE.json5")]
    budget: PathBuf,
    /// Override the model identifier in the generation configuration.
    #[arg(long)]
    model: Option<String>,
    /// Select enabled rules by ID; repeat or separate with commas.
    #[arg(long = "rule", value_delimiter = ',', value_name = "ID")]
    selected: Vec<String>,
    /// Maximum generation attempts across the entire run.
    #[arg(long, default_value = "10", value_parser = clap::value_parser!(u32).range(1..=100))]
    max_candidates: u32,
    /// Estimate requests without contacting the provider or using cached candidates.
    #[arg(long)]
    plan: bool,
    /// Render findings, suggestions, failures, and accounting.
    #[arg(long, value_enum, default_value = "text")]
    output_format: OutputFormat,
    /// Persistent suggestion cache; stored replacements contain source-derived text.
    #[arg(long, default_value = ".omnicaliber-cache/proposals.sqlite3")]
    cache: PathBuf,
    /// Invalidate reuse when the validation implementation changes.
    #[arg(long, default_value = "suggest-v1")]
    cache_namespace: String,
    /// Read credentials from this dotenv file (default: .env).
    /// Conflicts with --no-env-file.
    #[arg(long, conflicts_with = "no_env_file")]
    env_file: Option<PathBuf>,
    /// Read credentials only from the process environment.
    #[arg(long)]
    no_env_file: bool,
    /// Ignore .gitignore and .ignore when expanding paths.
    #[arg(long)]
    no_ignore: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Generation {
    generation: ProposalConfig,
    style: String,
}

#[derive(Serialize)]
struct FileReport {
    path: String,
    findings: Vec<serde_json::Value>,
    suggestions: Vec<Proposal>,
    errors: Vec<String>,
    findings_without_suggestion: usize,
    planned: usize,
    #[serde(skip)]
    source: String,
    #[serde(skip)]
    fixes: Vec<(String, Fix)>,
}

fn read_json<T: serde::de::DeserializeOwned>(path: &std::path::Path) -> Result<T, String> {
    let source = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    json5::from_str(&source).map_err(|e| format!("{}: {e}", path.display()))
}

fn file_key(path: &std::path::Path) -> Result<PathBuf, String> {
    if path.exists() {
        return path.canonicalize().map_err(|e| e.to_string());
    }
    let absolute = std::path::absolute(path).map_err(|e| e.to_string())?;
    let parent = absolute.parent().ok_or("path has no parent")?;
    let name = absolute.file_name().ok_or("path has no filename")?;
    Ok(file_key(parent)?.join(name))
}

fn validate_cache(options: &Options, inputs: &[RunInput]) -> Result<(), String> {
    // SQLite owns sidecar files as well as the database itself.
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let mut name = options.cache.as_os_str().to_os_string();
        name.push(suffix);
        let cache = PathBuf::from(name);
        let cache_key = file_key(&cache)?;
        for path in inputs
            .iter()
            .filter_map(RunInput::path)
            .chain([&*options.generation_config, &*options.budget])
            .chain(options.config.as_deref())
        {
            if file_key(path)? == cache_key
                || (cache.exists()
                    && path.exists()
                    && same_file::is_same_file(path, &cache).map_err(|e| e.to_string())?)
            {
                return Err(
                    "suggestion cache must not overwrite an input or configuration file".into(),
                );
            }
        }
    }
    Ok(())
}

async fn client(
    options: &Options,
    generation: &Generation,
    account: Account,
) -> Result<ProposalClient, String> {
    let key = if options.plan {
        "planning".into()
    } else {
        crate::env_api_key_at(
            "OPENROUTER_API_KEY",
            options.no_env_file,
            options.env_file.as_deref(),
            std::path::Path::new("."),
        )?
    };
    let cache = ProposalCache::open(
        &options.cache,
        &options.cache_namespace,
        Duration::from_hours(336),
    )
    .await?;
    ProposalClient::new(&key, generation.generation.clone(), account, cache)
}

pub(crate) async fn run(options: Options) -> Result<u8, String> {
    let mut generation: Generation = read_json(&options.generation_config)?;
    if let Some(model) = &options.model {
        generation.generation.model.clone_from(model);
    }
    let assumptions: Assumptions = read_json(&options.budget)?;
    let account = Account::new(assumptions, options.plan)?;
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let crate::Loaded {
        config,
        root,
        notice,
        ..
    } = crate::read_config_from(options.config.as_deref(), &cwd)?;
    if let Some(notice) = notice {
        eprintln!("{notice}");
    }
    let config = config.compile(&crate::composition::registry()?, &root)?;
    let crate::discovery::Discovery {
        inputs,
        errors: mut setup_errors,
        ..
    } = crate::discovery::resolve(
        &options.files,
        &crate::discovery::Filters {
            respect_ignore: !options.no_ignore,
            accepts: &|path| syntax(path).is_some(),
            exclusions: config.exclusions(),
            literal_only: false,
            force_exclude: false,
            baselines: &[],
            reaches_set: &|_| Ok(false),
        },
        &cwd,
    )?;
    validate_cache(&options, &inputs)?;
    let client = client(&options, &generation, account.clone()).await;
    setup_errors.extend(client.as_ref().err().cloned());
    let cancel = Cancellation::default();
    let mut remaining = options.max_candidates;
    let mut reports = Vec::new();
    for input in inputs {
        let mut report = FileReport {
            path: input.display().into(),
            findings: Vec::new(),
            suggestions: Vec::new(),
            errors: Vec::new(),
            findings_without_suggestion: 0,
            planned: 0,
            source: String::new(),
            fixes: Vec::new(),
        };
        if let Err(error) = process_file(
            &mut report,
            &input,
            &config,
            &options,
            &generation,
            &client,
            &cancel,
            &mut remaining,
        )
        .await
        {
            report.errors.push(error);
        }
        report.findings_without_suggestion = report
            .findings
            .len()
            .saturating_sub(report.suggestions.len() + report.fixes.len());
        reports.push(report);
    }
    let failed = !setup_errors.is_empty()
        || reports.iter().any(|r| {
            !r.errors.is_empty()
                || r.suggestions
                    .iter()
                    .any(|p| !matches!(p.validation, Validation::Passed))
        });
    let accounting = account.report()?;
    match options.output_format {
        OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&json!({
            "version": 1, "planned": options.plan, "files": reports, "accounting": accounting, "errors": setup_errors,
            "validation_limit": "Only the declared deterministic checks ran. Meaning preservation requires human review. Suggestions use independent original snapshots; no files were changed."
        })).map_err(|e| e.to_string())?),
        OutputFormat::Text => {
            for error in &setup_errors { println!("error: {}", escape_lines(error)); }
            for report in &reports { print_report(report); }
            println!("No source files changed. Meaning preservation requires human review.");
            if !options.plan {
                println!("{}", super::cache_summary(accounting.cache_savings));
            }
            println!("Model: {}; budget: ${:.6}; accounted: ${:.8}; estimated: ${:.8}; provider-reported: ${:.8}", generation.generation.model, accounting.assumptions.budget_usd.unwrap_or_default(), accounting.accounted_usd, accounting.estimated_usd, accounting.reported_usd);
        }
    }
    Ok(if failed { 2 } else { 0 })
}

/// How to parse a file that suggestions support.
fn syntax(path: &std::path::Path) -> Option<(Format, Syntax)> {
    let format = Format::from_path(path)?;
    match format {
        Format::Markdown => Some((format, Syntax::CommonMark)),
        Format::Mdx => Some((format, Syntax::Mdx)),
        _ => None,
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "shared run state and per-file report"
)]
async fn process_file(
    report: &mut FileReport,
    input: &RunInput,
    config: &ScopedConfig,
    options: &Options,
    generation: &Generation,
    client: &Result<ProposalClient, String>,
    cancel: &Cancellation,
    remaining: &mut u32,
) -> Result<(), String> {
    let (path, (format, syntax)) = input
        .path()
        .and_then(|path| Some((path, syntax(path)?)))
        .ok_or("suggest currently requires Markdown or MDX files (.md, .markdown, or .mdx)")?;
    report.source = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    if !config
        .describe_facets(Some(path), &options.selected)?
        .is_empty()
    {
        return Err("suggest does not yet support facet-routed rules".into());
    }
    let rules = crate::only_builtin(config.select(Some(path), &options.selected)?)?.builtin;
    // Unsupported checks fail individually; their failures block generation below.
    let fields = config.structured(Some(path))?.front_matter_fields;
    let document = parse(&report.source, syntax)?.with_front_matter_fields(&fields);
    let (findings, failures) = check(format, &document, &rules);
    report.errors.extend(failures);
    report.findings = findings
        .iter()
        .map(|f| serde_json::to_value(f).map_err(|e| e.to_string()))
        .collect::<Result<_, _>>()?;
    report.fixes = findings
        .iter()
        .filter_map(|f| f.fix.clone().map(|fix| (f.rule_id.to_string(), fix)))
        .collect();
    if !report.errors.is_empty() {
        return Ok(());
    }
    let scope: Vec<String> = rules
        .iter()
        .map(|r| r.id().to_owned())
        .chain(std::iter::once("proposal-block-structure".into()))
        .collect();
    let rule_config = json!({"revision": 2, "front_matter_fields": fields, "rules": config.describe(Some(path), &options.selected)?});
    let structure = structure(&document);
    for finding in &findings {
        if *remaining == 0 {
            break;
        }
        if cancel.cancelled() {
            return Err("suggestion generation cancelled".into());
        }
        // Deterministic remedies already carry their own applicability tier.
        if finding.fix.is_some() {
            continue;
        }
        // A model can't know why someone suppressed a finding, and no edit to one
        // block shortens the file enough to be a remedy for its length.
        if rules.iter().any(|rule| {
            *rule.rule_id() == finding.rule_id && rule.metadata().analysis() == Analysis::SourceText
        }) {
            continue;
        }
        let Some(editable) = editable(&document, &finding.primary().span) else {
            report.errors.push(format!(
                "{}: finding is not contained in an editable paragraph or heading",
                finding.rule_id
            ));
            continue;
        };
        *remaining -= 1;
        let request = ProposalRequest {
            source: &report.source,
            editable,
            finding,
            style: &generation.style,
            rule_config: rule_config.clone(),
            validation_scope: scope.clone(),
        };
        let context = RequestContext::new(report.path.clone(), finding.rule_id.as_str());
        let result = match client {
            Err(error) => {
                report.errors.push(format!("{}: {error}", finding.rule_id));
                continue;
            }
            Ok(client) => tokio::select! {
                result = client.propose(&context, &request, cancel, |text| {
                    let parsed = document.parse_alike(text).map_err(|error| error.to_string())?;
                    if structure != self::structure(&parsed) { return Err("replacement changed the document structure".into()); }
                    validated(format, &parsed, &rules)
                }) => result,
                signal = tokio::signal::ctrl_c() => {
                    cancel.cancel();
                    return Err(format!("suggestion generation interrupted: {signal:?}"));
                }
            },
        };
        match result {
            Ok(DecisionOutcome::Planned) => report.planned += 1,
            Ok(DecisionOutcome::Evaluated(proposal)) => report.suggestions.push(proposal),
            Err(error) => report.errors.push(error.to_string()),
        }
    }
    Ok(())
}

fn parse(source: &str, syntax: Syntax) -> Result<Document<'_>, String> {
    match syntax {
        Syntax::CommonMark => {
            Document::parse_with_front_matter(source).map_err(|error| error.to_string())
        }
        Syntax::Mdx => Document::parse_mdx(source).map_err(|error| error.to_string()),
    }
}

/// Findings and per-check failures of one synchronous run.
fn check(
    format: Format,
    document: &Document<'_>,
    rules: &[Rule],
) -> (Vec<Diagnostic>, Vec<String>) {
    let (text, rules) = lint_source_text(format, document.source(), rules, false);
    let mut report = lint_document_sync(document, &rules);
    if let Some(text) = text {
        report = report.combine(text);
    }
    let mut findings = Vec::new();
    let mut failures = Vec::new();
    for artifact in report.into_artifacts() {
        findings.extend_from_slice(artifact.findings());
        failures.extend(
            artifact
                .failures()
                .iter()
                .map(|failure| format!("{}: {}", failure.subject, failure.message)),
        );
    }
    (findings, failures)
}

/// A candidate validates only when every check in scope completed.
fn validated(
    format: Format,
    document: &Document<'_>,
    rules: &[Rule],
) -> Result<Vec<Diagnostic>, String> {
    let (findings, failures) = check(format, document, rules);
    if !failures.is_empty() {
        return Err(failures.join("; "));
    }
    Ok(findings)
}

fn editable(document: &Document<'_>, span: &Range<usize>) -> Option<Range<usize>> {
    document
        .nodes()
        .iter()
        .filter(|node| matches!(node.kind(), NodeKind::Paragraph | NodeKind::Heading(_)))
        .map(|node| {
            let span = node.span();
            let text = &document.source()[span.clone()];
            // Keep block separators, and the indentation that MDX counts as part
            // of a paragraph, outside the model-owned replacement.
            let start = span.start + text.len() - text.trim_start_matches([' ', '\t']).len();
            start..span.start + text.trim_end_matches(['\r', '\n']).len()
        })
        .filter(|range| range.start <= span.start && span.end <= range.end)
        .min_by_key(std::iter::ExactSizeIterator::len)
}

/// Block structure, with the components and JavaScript of MDX. Those run as
/// code wherever they are, so a replacement can't add, remove, or change them.
fn structure(document: &Document<'_>) -> Vec<String> {
    document
        .nodes()
        .iter()
        .enumerate()
        .filter_map(|(id, node)| {
            let part = match node.kind() {
                NodeKind::Paragraph
                | NodeKind::Heading(_)
                | NodeKind::Item
                | NodeKind::List(_)
                | NodeKind::CodeBlock(_)
                | NodeKind::HtmlBlock
                | NodeKind::FootnoteDefinition(_)
                | NodeKind::BlockQuote
                | NodeKind::Table
                | NodeKind::TableHead
                | NodeKind::TableRow
                | NodeKind::TableCell
                | NodeKind::ThematicBreak
                | NodeKind::Esm(_)
                | NodeKind::ExpressionBlock(_)
                | NodeKind::InlineExpression(_) => format!("{:?}", node.kind()),
                NodeKind::JsxBlock(_) | NodeKind::InlineJsx(_) => {
                    let span = node.span();
                    // The opening tag, whose attributes aren't in the node.
                    let end = document
                        .children(id)
                        .next()
                        .map_or(span.end, |child| child.span().start);
                    document.source()[span.start..end].to_owned()
                }
                _ => return None,
            };
            let depth =
                std::iter::successors(node.parent(), |&id| document.nodes()[id].parent()).count();
            Some(format!("{depth}:{part}"))
        })
        .collect()
}

fn print_report(report: &FileReport) {
    let path = escape_line(&report.path);
    for finding in &report.findings {
        let offset = finding["fragments"][0]["span"]["start"]
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .unwrap_or_default();
        let prefix = &report.source[..offset];
        let line = prefix.bytes().filter(|b| *b == b'\n').count() + 1;
        let column = prefix
            .rsplit('\n')
            .next()
            .unwrap_or_default()
            .chars()
            .count()
            + 1;
        println!(
            "{}:{line}:{column} {}: {}",
            path,
            finding["rule_id"].as_str().unwrap_or_default(),
            escape_line(finding["message"].as_str().unwrap_or_default())
        );
    }
    for (rule, fix) in &report.fixes {
        print!("{}", render_deterministic(rule, &report.source, fix));
    }
    for proposal in &report.suggestions {
        println!(
            "Suggestion for {} · model-generated · review required",
            proposal.rule_id
        );
        print!("{}", render_edits(&report.source, &proposal.fix));
        println!(
            "Model: {} (requested {}); cached: {}; validation: {:?}",
            proposal.reported_model, proposal.requested_model, proposal.cached, proposal.validation
        );
    }
    for error in &report.errors {
        println!("{path}: error: {}", escape_lines(error));
    }
    println!(
        "{}: {} findings without suggestions; {} planned requests",
        path, report.findings_without_suggestion, report.planned
    );
}

fn render_edits(source: &str, fix: &Fix) -> String {
    let mut output = String::new();
    for edit in &fix.edits {
        let Some(original) = source.get(edit.span.clone()) else {
            output.push_str("error: edit is outside the source snapshot\n");
            continue;
        };
        for line in original.lines() {
            output.push_str("- ");
            output.push_str(&escape_lines(line));
            output.push('\n');
        }
        for line in edit.replacement.lines() {
            output.push_str("+ ");
            output.push_str(&escape_lines(line));
            output.push('\n');
        }
    }
    output
}

fn render_deterministic(rule: &str, source: &str, fix: &Fix) -> String {
    let safety = match fix.safety {
        FixSafety::Safe => "safe",
        FixSafety::Unsafe => "unsafe",
        FixSafety::Display => "display",
    };
    format!(
        "Deterministic fix for {rule} · {safety} · not applied\n{}",
        render_edits(source, fix)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use omnicaliber_core::execution::fix::Edit;

    #[test]
    fn deterministic_previews_include_every_safety_tier() {
        for (safety, label) in [
            (FixSafety::Safe, "safe"),
            (FixSafety::Unsafe, "unsafe"),
            (FixSafety::Display, "display"),
        ] {
            let fix = Fix {
                safety,
                edits: vec![Edit {
                    span: 0..3,
                    replacement: "new".into(),
                }],
            };
            let preview = render_deterministic("example", "old", &fix);
            assert!(preview.contains(&format!("{label} · not applied")));
            assert!(preview.contains("- old\n+ new\n"));
        }
    }

    #[test]
    fn editable_range_excludes_paragraph_separator() -> Result<(), &'static str> {
        let source = "One—sentence.\n\nAnother paragraph.\n";
        let document = Document::parse(source);
        let span = editable(&document, &(3..6)).ok_or("paragraph")?;
        assert_eq!(&source[span.clone()], "One—sentence.");
        let candidate = format!(
            "{}One, sentence.{}",
            &source[..span.start],
            &source[span.end..]
        );
        assert_eq!(
            structure(&document),
            structure(&Document::parse(&candidate))
        );
        Ok(())
    }

    #[test]
    fn structural_guard_covers_quotes_breaks_and_nesting() {
        let original = structure(&Document::parse("One paragraph.\n"));
        for changed in ["> One paragraph.\n", "One paragraph.\n\n---\n"] {
            assert_ne!(original, structure(&Document::parse(changed)));
        }
        assert_ne!(
            structure(&Document::parse("> One.\n\nTwo.\n")),
            structure(&Document::parse("> One.\n>\n> Two.\n"))
        );
    }

    #[test]
    fn structural_guard_covers_mdx_components_and_javascript() {
        let read = |source: &str| {
            structure(&Document::parse_mdx(source).unwrap_or_else(|error| panic!("{error}")))
        };
        let original = read("One <Badge kind=\"a\">two</Badge> {three}.\n");
        assert_eq!(
            original,
            read("Changed <Badge kind=\"a\">words</Badge> {three} here.\n")
        );
        for changed in [
            "One <Badge kind=\"b\">two</Badge> {three}.\n",
            "One <Badge kind=\"a\">two</Badge> {four}.\n",
            "One two {three}.\n",
        ] {
            assert_ne!(original, read(changed), "{changed}");
        }
        assert_ne!(
            read("<A>two</A> or <B>three</B>.\n"),
            read("<A>two or <B>three</B></A>.\n")
        );
    }
}
