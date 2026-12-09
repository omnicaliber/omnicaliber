//! Browser composition root and JSON contract, also runnable natively for parity tests.
use core::{Document, config::Config, execution::run_results::RunReport, rules::Rule};
use omnicaliber_core as core;
use serde_json::Value;

mod output;

mod content;
pub use content::{lint_extracted_json, lint_records_json};
mod inspection;

#[cfg(target_arch = "wasm32")]
mod wasm;
#[cfg(target_arch = "wasm32")]
pub use wasm::{BrowserRun, lint, lint_extracted, lint_records, list_rules, validate_rule_options};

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
    let rules = config.select(&registry, &[])?;
    for rule in &rules {
        if !rule.metadata().available_in_browser()
            || rule.metadata().analysis() != core::rules::catalog::Analysis::Prose
        {
            return Err(format!("{} is unavailable in the browser", rule.id()));
        }
    }
    let policy = config.finding_policy(&registry);
    Ok((config, rules, policy))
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

fn lint_config(source: &str, config: Config, options: &RunOptions) -> Result<Value, String> {
    options.validate()?;
    let (_, rules, policy) = prepare(source, config)?;
    let document = Document::parse(source);
    let report = core::execution::lint_document_sync(&document, &rules);
    serialize_document(&document, report, &rules, &policy, options)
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
    let (_, rules, policy) = prepare(source, config)?;
    lint_remote_prepared(source, &rules, &policy, provider, cancel, options).await
}

async fn lint_remote_prepared(
    source: &str,
    rules: &[Rule],
    policy: &core::finding_management::FindingPolicy,
    provider: &core::decisions::OpenRouter,
    cancel: &core::cancellation::Cancellation,
    options: &RunOptions,
) -> Result<Value, String> {
    options.validate()?;
    if options.extracted_text {
        let document = content::Transcript::new(source)?;
        let outcome = core::semantic::lint_prose_async(&document, rules, Some(provider)).await;
        return content::serialize_extracted(&document, outcome, rules, policy, options);
    }
    let document = Document::parse(source);
    let outcome = core::semantic::lint_async(
        &document,
        rules,
        omnicaliber_core::execution::Services::new(Some(provider)),
        cancel,
    )
    .await;
    serialize_document(&document, outcome, rules, policy, options)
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
