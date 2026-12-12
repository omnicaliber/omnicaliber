//! Check an explicit Markdown capture manifest; no filesystem or web discovery.
use omnicaliber_core::{
    accounting::{Account, Assumptions},
    artifacts::markdown::Document,
    decisions::{OpenRouter, OpenRouterConfig},
    references::{ArtifactRef, Inventory, ReferenceIndex},
    rules::citation_integrity::{self, CapturedSource, Policy, Status},
};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    markdown: String,
    from: ArtifactRef,
    inventory: Inventory,
    sources: Vec<CapturedSource>,
    sharing_policy: String,
    model: String,
    assumptions: Assumptions,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args()
        .nth(1)
        .ok_or("usage: citation_integrity MANIFEST.json [--execute]")?;
    let execute = std::env::args().any(|arg| arg == "--execute");
    let input: Input = serde_json::from_str(&std::fs::read_to_string(path)?)?;
    let account = Account::new(input.assumptions, !execute)?;
    let key = if execute {
        dotenvy::dotenv().ok();
        std::env::var("OPENROUTER_API_KEY")?
    } else {
        "planning-only".into()
    };
    let provider = OpenRouter::new(
        &key,
        OpenRouterConfig {
            model: input.model,
            ..OpenRouterConfig::default()
        },
    )?
    .with_account(account.clone())?;
    let index = ReferenceIndex::new(input.inventory)?;
    let report = citation_integrity::check(
        &Document::parse(&input.markdown),
        &input.from,
        &index,
        &input.sources,
        &provider,
        &Policy {
            sharing_policy: input.sharing_policy,
            ..Policy::default()
        },
    )
    .await;
    println!(
        "{}",
        serde_json::to_string_pretty(&output(&report, &account)?)?
    );
    if !report.lint.errors.is_empty() {
        std::process::exit(2);
    }
    if report
        .evaluations
        .iter()
        .any(|e| matches!(e.status, Status::Planned))
    {
        return Ok(());
    }
    if !report.lint.findings.is_empty() {
        std::process::exit(1);
    }
    Ok(())
}

fn output(
    report: &citation_integrity::Report,
    account: &Account,
) -> Result<serde_json::Value, String> {
    let findings: Vec<_> = report.lint.findings.iter().map(|finding| serde_json::json!({
        "rule_id": finding.rule_id, "finding_code": finding.finding_code, "message": finding.message,
        "span": finding.span, "related": finding.related, "confidence": finding.confidence,
    })).collect();
    let errors: Vec<_> = report.lint.errors.iter().map(ToString::to_string).collect();
    Ok(serde_json::json!({
        "snapshot": report.snapshot, "model": report.model, "evaluations": report.evaluations,
        "findings": findings, "errors": errors, "accounting": account.report()?,
    }))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test fixtures")]
mod tests {
    use super::*;

    #[tokio::test]
    async fn json_retains_findings_and_respects_suppression() {
        for suppressed in [false, true] {
            let input: Input =
                serde_json::from_str(include_str!("citation-integrity/manifest.json")).unwrap();
            let markdown = format!(
                "{}A [citation](missing.md).",
                if suppressed {
                    "<!-- omnicaliber-disable omnicaliber/citation-integrity -->\n"
                } else {
                    ""
                }
            );
            let account = Account::new(input.assumptions, true).unwrap();
            let provider = OpenRouter::new("unused", OpenRouterConfig::default()).unwrap();
            let report = citation_integrity::check(
                &Document::parse(&markdown),
                &input.from,
                &ReferenceIndex::new(input.inventory).unwrap(),
                &input.sources,
                &provider,
                &Policy {
                    sharing_policy: input.sharing_policy,
                    ..Policy::default()
                },
            )
            .await;
            let json = output(&report, &account).unwrap();
            assert_eq!(json["evaluations"][0]["status"]["status"], "missing");
            if suppressed {
                assert_eq!(json["findings"], serde_json::json!([]));
            } else {
                assert_eq!(json["findings"][0]["finding_code"], "missing");
                assert_eq!(json["findings"][0]["related"].as_array().unwrap().len(), 1);
                assert_eq!(
                    json["findings"][0]["span"],
                    json["evaluations"][0]["citation"]
                );
            }
        }
    }
}
