//! Local checks over browser-selected records and explicitly derived text.
use omnicaliber_core::{
    artifacts::{
        prose::{ProseBuilder, ProseView},
        text::{ProseArtifact, SourceComment, TextSource},
    },
    cancellation::Cancellation,
    config::Config,
    execution::{
        Services,
        applicability::Runner,
        input::{InputDocument, parse_text},
        lint_structured,
    },
    formats::{Format, InputKind},
    rule_services::RuleServices,
    rules::catalog::Analysis,
};
use serde_json::{Value, json};

fn bounded(source: &str) -> Result<(), String> {
    if source.len() > super::MAX_BYTES {
        return Err("input exceeds the 256 KiB UTF-8 limit".into());
    }
    Ok(())
}

/// Check selected records using the shared deterministic runner.
/// # Errors
/// Rejects oversized inputs, unsupported formats, and unsupported policies.
pub async fn lint_records_json(
    source: &str,
    format: &str,
    config: &str,
    options: &super::RunOptions,
) -> Result<Value, String> {
    bounded(config)?;
    let config: Config = serde_json::from_str(config).map_err(|error| error.to_string())?;
    let format = Format::from_name(format)
        .filter(is_records)
        .ok_or("choose JSON, JSONL, YAML, or CSV")?;
    lint_records_config(
        source,
        format,
        config,
        options,
        Services::default(),
        &Cancellation::default(),
    )
    .await
}

fn is_records(format: &Format) -> bool {
    matches!(
        format,
        Format::Json | Format::Jsonl | Format::Yaml | Format::Csv
    )
}

/// The record format that the artifact path names, if any. Extracted text has no
/// records, whatever its file is called.
pub(super) fn record_format(options: &super::RunOptions) -> Option<Format> {
    options
        .path
        .as_deref()
        .filter(|_| !options.extracted_text)
        .and_then(Format::from_path)
        .filter(is_records)
}

/// Run record, linked-source, and source-text rules. Only linked-source rules
/// may await `services`.
pub(super) async fn lint_records_config(
    source: &str,
    format: Format,
    config: Config,
    options: &super::RunOptions,
    services: Services<'_>,
    cancel: &Cancellation,
) -> Result<Value, String> {
    options.validate()?;
    bounded(source)?;
    super::validate_config(&config)?;
    let registry = super::rule_registry()?;
    let config = config.with_defaults(&registry);
    let selection = config.structured.compile()?;
    let (selected, skipped) = super::skip_unrequested(
        config.select(&registry, &[])?,
        Runner::synchronous(InputKind::Structured),
        selection.has_fields(),
        true,
    );
    let (linked, rules) = super::linked::split(&selected);
    for rule in &linked {
        if !rule.metadata().available_in_browser() {
            return Err(format!("{} is unavailable in the browser", rule.id()));
        }
    }
    for rule in &rules {
        let missing = rule.metadata().services().missing_from(RuleServices::NONE);
        if !missing.is_empty() {
            return Err(format!(
                "{} needs {missing}, which browser record checks don't offer",
                rule.id()
            ));
        }
        if !rule.metadata().available_in_browser()
            || rule.metadata().analysis() != Analysis::SourceText
                && !Runner::synchronous(InputKind::Structured).supports(rule.metadata())
        {
            return Err(format!(
                "{} is unavailable in browser record checks",
                rule.id()
            ));
        }
    }
    let (stage, mut rules) =
        super::stages::run_with(format, source, &selected, options, services, cancel).await;
    let report = match parse_text(format, source, &selection.front_matter_fields) {
        Ok(InputDocument::Structured(input)) => {
            lint_structured(&input, &selection, &rules, services.provider).await
        }
        Ok(_) => return Err("the file has no records".into()),
        // As in the CLI, the other stages don't need the records.
        Err(message) => {
            let mut report = stage.unreadable(source, &mut rules, message)?;
            report.record_skipped(super::UNNAMED, skipped);
            return super::serialize_plain(
                source,
                report,
                &rules,
                &config.finding_policy(&registry),
                options,
            );
        }
    };
    let mut report = stage.combine(report, &mut rules);
    report.record_skipped(super::UNNAMED, skipped);
    super::serialize_plain(
        source,
        report,
        &rules,
        &config.finding_policy(&registry),
        options,
    )
}

pub(super) struct Transcript<'a> {
    source: &'a str,
    prose: ProseView,
}
impl<'a> Transcript<'a> {
    pub(super) fn new(source: &'a str) -> Result<Self, String> {
        let mut prose = ProseBuilder::new(source);
        if !source.is_empty() {
            prose
                .push(source, 0..source.len())
                .map_err(|error| error.to_string())?;
        }
        Ok(Self {
            source,
            prose: prose.finish(),
        })
    }
}
impl<'a> Transcript<'a> {
    /// A `.txt` file, read as the CLI reads it.
    pub(super) fn plain_text(source: &'a str) -> Result<Self, String> {
        Ok(Self {
            source,
            prose: ProseView::plain_text(source).map_err(|error| error.to_string())?,
        })
    }
}
impl TextSource for Transcript<'_> {
    fn source(&self) -> &str {
        self.source
    }
    fn resolve_evidence(
        &self,
        span: std::ops::Range<usize>,
    ) -> Result<omnicaliber_core::artifacts::evidence::Evidence, String> {
        omnicaliber_core::artifacts::evidence::source(self.source, span)
    }
}
impl ProseArtifact for Transcript<'_> {
    fn prose(&self) -> ProseView {
        self.prose.clone()
    }
    fn comments(&self) -> Vec<SourceComment> {
        Vec::new()
    }
}

/// Check literal extracted text. The browser host owns its original-source map.
/// # Errors
/// Rejects oversized text and invalid prose representations.
pub fn lint_extracted_json(
    source: &str,
    config: &str,
    options: &super::RunOptions,
) -> Result<Value, String> {
    options.validate()?;
    bounded(source)?;
    let document = Transcript::new(source)?;
    let config: Config = serde_json::from_str(config).map_err(|error| error.to_string())?;
    let (_, rules, policy) = super::prepare(source, config)?;
    let runner = Runner::synchronous(InputKind::Prose);
    let (rules, skipped) = super::skip_unrequested(rules, runner, false, false);
    let mut report = omnicaliber_core::execution::lint_prose_sync(&document, &rules);
    report.record_skipped(super::UNNAMED, skipped);
    serialize_extracted(&document, report, &rules, &policy, options)
}

pub(super) fn serialize_extracted(
    document: &Transcript<'_>,
    report: omnicaliber_core::execution::run_results::RunReport,
    rules: &[omnicaliber_core::rules::Rule],
    policy: &omnicaliber_core::finding_management::FindingPolicy,
    options: &super::RunOptions,
) -> Result<Value, String> {
    let mut output = serialize_literal(document, report, rules, policy, options)?;
    output["representation"] = json!("extracted-text");
    Ok(output)
}

pub(super) fn serialize_literal(
    document: &Transcript<'_>,
    report: omnicaliber_core::execution::run_results::RunReport,
    rules: &[omnicaliber_core::rules::Rule],
    policy: &omnicaliber_core::finding_management::FindingPolicy,
    options: &super::RunOptions,
) -> Result<Value, String> {
    let captures = super::claim_captures(document, &report);
    let overlay = super::inspection::inspect_claims(document.source(), &captures);
    let mut output = super::output::serialize(document.source(), report, rules, policy, options)?;
    output["overlay"] = overlay;
    Ok(output)
}
