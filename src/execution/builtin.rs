//! Adapt built-in checks to the shared run result contract.
use super::run_results::{Diagnostic, RunReport};
use crate::artifacts::structured;
use crate::config::Config;
use crate::formats::Format;

pub(crate) async fn check(
    registry: &crate::rule_definition::Registry,
    format: &str,
    source: &str,
    config: &Config,
    services: super::Services<'_>,
    cancellation: &crate::cancellation::Cancellation,
) -> Result<RunReport, String> {
    let provider = services.provider;
    let rules = config.select(registry, &[])?;
    let outcome = match Format::from_name(format) {
        Some(Format::Markdown) => {
            let document = crate::Document::parse_with_front_matter(source)
                .map_err(|error| error.to_string())?;
            crate::execution::lint_document(&document, &rules, services, None, cancellation).await
        }
        Some(Format::Html) => {
            let document = crate::artifacts::html::Document::parse(source)
                .map_err(|error| error.to_string())?;
            crate::semantic::lint_prose_async(&document, &rules, provider).await
        }
        Some(Format::Json | Format::Yaml) => {
            let document = if Format::from_name(format) == Some(Format::Yaml) {
                structured::Document::parse_yaml(source)?
            } else {
                structured::Document::parse_json(source)?
            };
            let input = structured::Input::from_document(document);
            crate::execution::lint_structured(
                &input,
                &config.structured.compile()?,
                &rules,
                provider,
            )
            .await
        }
        _ => return Err(format!("built-in checks do not support format {format}")),
    };
    let mut outcome = outcome;
    outcome.apply_policy(&config.finding_policy(registry));
    Ok(outcome)
}

pub(super) fn for_rule(report: &RunReport, id: &str) -> Vec<Result<Diagnostic, String>> {
    let mut results = Vec::new();
    for artifact in report.artifacts() {
        results.extend(
            artifact
                .findings()
                .iter()
                .filter(|finding| finding.rule_id == id)
                .cloned()
                .map(Ok),
        );
        results.extend(
            artifact
                .failures()
                .iter()
                .filter(|failure| {
                    failure.extension == id || !artifact.selected().contains(&failure.extension)
                })
                .map(|failure| Err(failure.message.clone())),
        );
    }
    if report.planned() {
        results.push(Err("built-in work was planned, not evaluated".into()));
    }
    results
}
