//! Browser composition root and JSON contract, also runnable natively for parity tests.
use core::{
    artifacts::markdown::Document,
    config::Config,
    execution::comments::Language,
    execution::input::{InputDocument, parse_text},
    execution::{
        applicability::Runner,
        run_results::{RunReport, SkippedRule},
    },
    formats::{Format, InputKind},
    rules::{Rule, catalog::Analysis},
};
use omnicaliber_core as core;
use serde_json::Value;
use std::future::Future;

mod output;

mod content;
pub use content::{lint_extracted_json, lint_records_json};
mod inspection;
mod linked;
mod project;
mod stages;
pub use project::Project;

#[cfg(target_arch = "wasm32")]
mod wasm;
#[cfg(target_arch = "wasm32")]
pub use wasm::{
    BrowserRun, lint, lint_async, lint_extracted, lint_records, list_rules, set_issue_transport,
    validate_rule_options,
};

/// Host identity and optional baseline policy for a browser run.
#[derive(Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RunOptions {
    /// Logical path used to match native baseline entries.
    pub path: Option<String>,
    /// Serialized shared baseline, supplied by the host.
    pub baseline: Option<String>,
    /// Generate a baseline from a complete evaluation.
    pub generate_baseline: bool,
    /// Interpret remote input as literal extracted prose instead of Markdown.
    pub extracted_text: bool,
    /// Project scope for Markdown references. Uploads default to partial.
    pub project: Option<Project>,
    /// Other loaded files by slash-separated path, each at most 256 KiB.
    #[serde(deserialize_with = "absent_as_empty")]
    pub files: std::collections::BTreeMap<String, String>,
    /// Linked paths the host checks separately with the same rule options.
    pub checked_peers: std::collections::BTreeSet<String>,
}

/// JavaScript hosts pass `undefined` or `null` for an omitted map.
fn absent_as_empty<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<std::collections::BTreeMap<String, String>, D::Error> {
    use serde::Deserialize;
    Ok(Option::deserialize(deserializer)?.unwrap_or_default())
}

impl RunOptions {
    fn validate(&self) -> Result<(), String> {
        if self.path.as_deref() == Some("") {
            return Err("an artifact path is required".into());
        }
        if self.baseline.is_some() && self.generate_baseline {
            return Err("baseline matching and generation are mutually exclusive".into());
        }
        if let Some(baseline) = &self.baseline {
            core::finding_management::baseline::Baseline::from_json(baseline)?;
        }
        Ok(())
    }
}

/// The path of every artifact in a report until it's serialized.
const UNNAMED: &str = "<input>";

/// Maximum UTF-8 document size, enforced before parsing.
pub const MAX_BYTES: usize = 256 * 1024;

fn prepare(
    source: &str,
    config: Config,
) -> Result<(Config, Vec<Rule>, core::finding_management::FindingPolicy), String> {
    if source.len() > MAX_BYTES {
        return Err("input exceeds the 256 KiB UTF-8 limit".into());
    }
    validate_config(&config)?;
    let registry = rule_registry()?;
    let config = config.with_defaults(&registry);
    let rules = config.select(&registry, &[])?;
    for rule in &rules {
        if !rule.metadata().available_in_browser() || !checks_text(rule.metadata().analysis()) {
            return Err(format!("{} is unavailable in the browser", rule.id()));
        }
    }
    let policy = config.finding_policy(&registry);
    Ok((config, rules, policy))
}

/// Leave out the rules that are only on by default and can't check the input, as
/// `check_file` does. `runner` reads the input's own view, and `whole_file` says
/// whether the source-text stage runs beside it.
fn skip_unrequested(
    rules: Vec<Rule>,
    runner: Runner,
    fields_selected: bool,
    whole_file: bool,
) -> (Vec<Rule>, Vec<SkippedRule>) {
    let mut skipped = Vec::new();
    let kept = rules.into_iter().filter(|rule| {
        let in_stage = whole_file && rule.metadata().analysis() == Analysis::SourceText;
        if !rule.unrequested() || in_stage {
            return true;
        }
        let result = runner.validate(std::slice::from_ref(rule), fields_selected);
        skipped.extend(result.as_ref().err().map(|error| SkippedRule {
            rule: rule.id().to_owned(),
            reason: error.reason.to_string(),
        }));
        result.is_ok()
    });
    (kept.collect(), skipped)
}

/// Whether the text entry points run an analysis: in the Markdown view, or in a
/// stage beside the file's view.
fn checks_text(analysis: Analysis) -> bool {
    matches!(analysis, Analysis::LinkedSource | Analysis::SourceText)
        || InputKind::Markdown.analyses().contains(&analysis)
}

fn validate_config(config: &Config) -> Result<(), String> {
    if !config.overrides.is_empty()
        || !config.facets.is_empty()
        || config.rules.values().any(|rule| rule.requires.is_some())
    {
        return Err(
            "path overrides and conceptual-type classification are unavailable in the browser"
                .into(),
        );
    }
    Ok(())
}

/// Run supported deterministic checks without any provider or network access.
/// # Errors
/// Rejects unsupported configuration and oversized input.
pub fn lint_json(source: &str, config: &str, options: &RunOptions) -> Result<Value, String> {
    let config = serde_json::from_str(config).map_err(|_| "invalid configuration JSON")?;
    lint_config(source, config, options)
}

// Local checks have no asynchronous transport. Fail if a future needs one.
fn local_result<T>(run: impl Future<Output = T>) -> Result<T, String> {
    let mut run = std::pin::pin!(run);
    match run
        .as_mut()
        .poll(&mut std::task::Context::from_waker(std::task::Waker::noop()))
    {
        std::task::Poll::Ready(report) => Ok(report),
        std::task::Poll::Pending => Err("local checks did not complete synchronously".into()),
    }
}

fn lint_config(source: &str, config: Config, options: &RunOptions) -> Result<Value, String> {
    options.validate()?;
    let (config, rules, policy) = prepare(source, config)?;
    let (stage, mut rules) = stages::run(stages::format(options), source, &rules, options);
    if let Some(language) = code_language(options)? {
        let report = local_result(lint_code(
            source,
            &rules,
            language,
            core::execution::Services::default(),
            None,
        ))??;
        let report = stage.combine(report, &mut rules);
        return serialize_plain(source, report, &rules, &policy, options);
    }
    if is_plain_text(options) {
        // A `.txt` file has no comments, so linked-source rules don't apply.
        let document = content::Transcript::plain_text(source)?;
        let report = core::execution::lint_prose_sync(&document, &rules);
        let report = stage.combine(report, &mut rules);
        return content::serialize_literal(&document, report, &rules, &policy, options);
    }
    let document = match parse(source, options, &config) {
        Ok(document) => document,
        Err(message) => {
            let report = stage.unreadable(source, &mut rules, message)?;
            return serialize_plain(source, report, &rules, &policy, options);
        }
    };
    let report = local_result(project::lint(
        &document,
        &rules,
        options,
        core::execution::Services::default(),
        &core::cancellation::Cancellation::default(),
    ))?;
    let report = stage.combine(report, &mut rules);
    serialize_document(&document, report, &rules, &policy, options)
}

/// The document, read as MDX or Markdown like the CLI does for the same path.
fn parse<'a>(
    source: &'a str,
    options: &RunOptions,
    config: &Config,
) -> Result<Document<'a>, String> {
    let format = options
        .path
        .as_deref()
        .and_then(Format::from_path)
        .filter(|format| *format == Format::Mdx)
        .unwrap_or(Format::Markdown);
    match parse_text(format, source, &config.structured.front_matter_fields)? {
        InputDocument::Markdown(document) => Ok(document),
        _ => Err("the file has no Markdown document".into()),
    }
}

/// Whether the CLI would read the artifact path as plain text.
fn is_plain_text(options: &RunOptions) -> bool {
    options.path.as_deref().and_then(Format::from_path) == Some(Format::Text)
}

/// The linked grammar selected by the artifact path's extension, if any.
fn code_language(options: &RunOptions) -> Result<Option<Language>, String> {
    let language = options.path.as_deref().and_then(Language::from_path);
    if language.is_some() && options.extracted_text {
        return Err("extracted text cannot be checked as source code".into());
    }
    Ok(language)
}

/// Check comment bodies extracted with the engine's linked grammar for `language`.
async fn lint_code(
    source: &str,
    rules: &[Rule],
    language: Language,
    services: core::execution::Services<'_>,
    cancel: Option<&core::cancellation::Cancellation>,
) -> Result<RunReport, String> {
    let uncancelled = core::cancellation::Cancellation::default();
    core::execution::comments::lint_native(
        source,
        language,
        rules.to_vec(),
        services,
        None,
        cancel.unwrap_or(&uncancelled),
    )
    .await
}

/// Serialize a report without a claim overlay, which needs a document. Comment
/// bodies don't support one.
fn serialize_plain(
    source: &str,
    report: RunReport,
    rules: &[Rule],
    policy: &core::finding_management::FindingPolicy,
    options: &RunOptions,
) -> Result<Value, String> {
    let mut output = output::serialize(source, report, rules, policy, options)?;
    output["overlay"] = serde_json::json!({"captures": []});
    Ok(output)
}

/// Run the shared semantic pipeline using a host-supplied provider.
/// # Errors
/// Rejects unsupported configuration and oversized input.
pub async fn lint_remote_json(
    source: &str,
    config: &str,
    provider: &core::decisions::OpenRouter,
    cancel: &core::cancellation::Cancellation,
    options: &RunOptions,
) -> Result<Value, String> {
    let config = serde_json::from_str(config).map_err(|_| "invalid configuration JSON")?;
    lint_remote_config(source, config, provider, None, cancel, options).await
}

/// Run deterministic checks and the linked-source rules that await `issues`.
/// Model-backed rules need a provider and report an error here.
/// # Errors
/// Rejects unsupported configuration and oversized input.
pub async fn lint_local_json(
    source: &str,
    config: Config,
    options: &RunOptions,
    issues: Option<&core::issue_state::IssueStates>,
    cancel: &core::cancellation::Cancellation,
) -> Result<Value, String> {
    options.validate()?;
    let (config, rules, policy) = prepare(source, config)?;
    let services = core::execution::Services {
        issues,
        ..core::execution::Services::default()
    };
    let format = stages::format(options);
    let (stage, mut rules) =
        stages::run_with(format, source, &rules, options, services, cancel).await;
    if let Some(language) = code_language(options)? {
        let report = lint_code(
            source,
            &rules,
            language,
            core::execution::Services::new(None),
            Some(cancel),
        )
        .await?;
        let report = stage.combine(report, &mut rules);
        return serialize_plain(source, report, &rules, &policy, options);
    }
    if is_plain_text(options) {
        // A `.txt` file has no comments, so linked-source rules don't apply.
        let document = content::Transcript::plain_text(source)?;
        let report = core::execution::lint_prose_sync(&document, &rules);
        let report = stage.combine(report, &mut rules);
        return content::serialize_literal(&document, report, &rules, &policy, options);
    }
    let document = match parse(source, options, &config) {
        Ok(document) => document,
        Err(message) => {
            let report = stage.unreadable(source, &mut rules, message)?;
            return serialize_plain(source, report, &rules, &policy, options);
        }
    };
    let report = project::lint(&document, &rules, options, services, cancel).await;
    let report = stage.combine(report, &mut rules);
    serialize_document(&document, report, &rules, &policy, options)
}

/// Run any file that the CLI reads as text. The path selects the reader, so
/// record files keep their record rules beside rules that use the provider.
async fn lint_remote_config(
    source: &str,
    config: Config,
    provider: &core::decisions::OpenRouter,
    issues: Option<&core::issue_state::IssueStates>,
    cancel: &core::cancellation::Cancellation,
    options: &RunOptions,
) -> Result<Value, String> {
    options.validate()?;
    let services = core::execution::Services {
        issues,
        ..core::execution::Services::new(Some(provider))
    };
    if let Some(format) = content::record_format(options) {
        return content::lint_records_config(source, format, config, options, services, cancel)
            .await;
    }
    let (config, rules, policy) = prepare(source, config)?;
    let language = code_language(options)?;
    if options.extracted_text {
        // Extracted media text has no source facts and isn't a file, so the
        // linked-source and source-text stages don't apply to it.
        let (_, rules) = linked::split(&rules);
        let runner = Runner::asynchronous(InputKind::Prose);
        let (rules, skipped) = skip_unrequested(rules, runner, false, false);
        let document = content::Transcript::new(source)?;
        let mut outcome = core::semantic::lint_prose_async(&document, &rules, Some(provider)).await;
        outcome.record_skipped(UNNAMED, skipped);
        return content::serialize_extracted(&document, outcome, &rules, &policy, options);
    }
    let format = stages::format(options);
    let (stage, mut rules) =
        stages::run_with(format, source, &rules, options, services, cancel).await;
    if let Some(language) = language {
        let report = lint_code(
            source,
            &rules,
            language,
            core::execution::Services::new(Some(provider)),
            Some(cancel),
        )
        .await?;
        let report = stage.combine(report, &mut rules);
        return serialize_plain(source, report, &rules, &policy, options);
    }
    if is_plain_text(options) {
        let document = content::Transcript::plain_text(source)?;
        let outcome = core::semantic::lint_prose_async(&document, &rules, Some(provider)).await;
        let outcome = stage.combine(outcome, &mut rules);
        return content::serialize_literal(&document, outcome, &rules, &policy, options);
    }
    let document = match parse(source, options, &config) {
        Ok(document) => document,
        Err(message) => {
            let report = stage.unreadable(source, &mut rules, message)?;
            return serialize_plain(source, report, &rules, &policy, options);
        }
    };
    let outcome = project::lint(&document, &rules, options, services, cancel).await;
    let outcome = stage.combine(outcome, &mut rules);
    serialize_document(&document, outcome, &rules, &policy, options)
}

fn serialize_document(
    document: &Document<'_>,
    report: RunReport,
    rules: &[Rule],
    policy: &core::finding_management::FindingPolicy,
    options: &RunOptions,
) -> Result<Value, String> {
    let captures = claim_captures(document, &report);
    let overlay = inspection::inspect(document, &captures);
    let mut output = output::serialize(document.source(), report, rules, policy, options)?;
    output["overlay"] = overlay;
    Ok(output)
}

fn claim_captures(
    document: &(impl core::artifacts::text::ProseArtifact + ?Sized),
    report: &RunReport,
) -> Vec<core::claims::ClaimAnalysis> {
    let mut captures: Vec<_> = report
        .artifacts()
        .iter()
        .flat_map(core::execution::run_results::ArtifactReport::claim_analyses)
        .cloned()
        .collect();
    if captures.is_empty() {
        captures.push(rules_standard::evaluation::fact_check::inspect_claims(
            document,
        ));
    }
    captures
}

fn rule_registry() -> Result<core::rule_definition::Registry, String> {
    static REGISTRY: std::sync::OnceLock<Result<core::rule_definition::Registry, String>> =
        std::sync::OnceLock::new();
    REGISTRY
        .get_or_init(|| {
            core::rule_definition::Registry::new(
                core::rules::suite()
                    .into_iter()
                    .chain(rules_standard::suite())
                    .chain(rules_engineering::suite())
                    .chain(rules_contrib::suite())
                    .chain(rules_unslop::suite()),
            )
            .map(|registry| registry.for_browser())
        })
        .clone()
}

/// List all known definitions, including explicit browser unavailability.
///
/// # Errors
/// Reports invalid host composition before evaluator construction.
pub fn rule_catalog_json() -> Result<Value, String> {
    Ok(rule_registry()?.catalog())
}

#[cfg(test)]
mod composition_tests {
    #[test]
    fn host_exposes_its_complete_declared_catalog() -> Result<(), String> {
        let registry = super::rule_registry()?;
        let expected: serde_json::Value =
            serde_json::from_str(include_str!("../../../schemas/rules-browser.json"))
                .map_err(|error| error.to_string())?;
        let expected: std::collections::BTreeSet<_> = expected
            .as_array()
            .ok_or("catalog must be an array")?
            .iter()
            .map(|entry| entry["id"].as_str().ok_or("catalog identity missing"))
            .collect::<Result<_, _>>()?;
        let actual: std::collections::BTreeSet<_> = registry
            .definitions()
            .map(|descriptor| descriptor.metadata().id())
            .collect();
        assert_eq!(actual, expected);
        Ok(())
    }
}
