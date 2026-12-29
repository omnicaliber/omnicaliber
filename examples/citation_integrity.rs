//! Check an explicit Markdown capture manifest; no filesystem or web discovery.
//! Execution reuses exact decisions for 30 days. Planning skips storage.
#[path = "support/decision_cache.rs"]
mod decision_cache;
use omnicaliber_core::{
    accounting::{Account, Assumptions},
    artifacts::markdown::Document,
    config::{CachePolicy, CacheScope},
    decision_cache::{
        DecisionCache,
        adapter::{Publication, Session, staging_directory},
    },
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
    #[serde(default)]
    cache: CachePolicy,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> std::process::ExitCode {
    match supervised().await {
        Ok(code) => std::process::ExitCode::from(code),
        Err(error) => {
            eprintln!("{error}");
            std::process::ExitCode::from(2)
        }
    }
}

#[cfg(not(unix))]
async fn supervised() -> Result<u8, Box<dyn std::error::Error>> {
    run().await
}

#[cfg(unix)]
async fn supervised() -> Result<u8, Box<dyn std::error::Error>> {
    use omnicaliber_core::process_groups;
    use tokio::signal::unix::{SignalKind, signal};

    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut quit = signal(SignalKind::quit())?;
    let mut hangup = signal(SignalKind::hangup())?;
    process_groups::contain();
    // Cancelling run drops the private staging directory even during a pull.
    let result = tokio::select! {
        result = run() => result,
        _ = terminate.recv() => Ok(143),
        _ = interrupt.recv() => Ok(130),
        _ = quit.recv() => Ok(131),
        _ = hangup.recv() => Ok(129),
    };
    process_groups::stop_all();
    result
}

fn provider_key() -> Result<String, Box<dyn std::error::Error>> {
    const KEY: &str = "OPENROUTER_API_KEY";
    if let Ok(key) = std::env::var(KEY) {
        return Ok(key);
    }
    // Keep checkout settings out of the adapter's process environment.
    if let Ok(entries) = dotenvy::dotenv_iter() {
        for entry in entries {
            let (name, value) = entry.map_err(|_| "invalid .env entry")?;
            if name == KEY {
                return Ok(value);
            }
        }
    }
    Err("missing OPENROUTER_API_KEY".into())
}

async fn run() -> Result<u8, Box<dyn std::error::Error>> {
    let path = std::env::args()
        .nth(1)
        .ok_or("usage: citation_integrity MANIFEST.json [--execute]")?;
    let execute = std::env::args().any(|arg| arg == "--execute");
    let input: Input = serde_json::from_str(&std::fs::read_to_string(path)?)?;
    let account = Account::new(input.assumptions, !execute)?;
    let mut session = None;
    let cache = if execute {
        Some(match input.cache {
            CachePolicy::Remote { remote } => {
                let directory = staging_directory()?;
                let (active, lookup) = Session::open(&remote, directory.path().to_owned()).await?;
                let cache = DecisionCache::open(
                    active.cache_dir().join("decisions.sqlite3"),
                    std::time::Duration::from_hours(720),
                    &remote,
                )
                .await?
                .with_remote_lookup(move |key| lookup.clone().get(key));
                session = Some((active, directory));
                cache
            }
            CachePolicy::Local {
                scope: CacheScope::Worktree,
            } => decision_cache::open("citation-integrity-v1").await?,
            CachePolicy::Local {
                scope: CacheScope::Repository,
            } => return Err("citation example requires worktree or named storage".into()),
        })
    } else {
        None
    };
    let key = if execute {
        provider_key()?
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
    let provider = if let Some(cache) = cache {
        provider.with_cache(cache)
    } else {
        provider
    };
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
    drop(provider);
    if let Some((active, _directory)) = session
        && report.evaluations.iter().any(|e| !e.scores.is_empty())
        && !report
            .evaluations
            .iter()
            .any(|e| matches!(e.status, Status::Failed(_)))
    {
        match active.finish(true).await? {
            Publication::Published(_) | Publication::Skipped => {}
            _ => return Err("citation cache publication unconfirmed".into()),
        }
    }
    if !report.lint.errors.is_empty() {
        return Ok(2);
    }
    if report
        .evaluations
        .iter()
        .any(|e| matches!(e.status, Status::Planned))
    {
        return Ok(0);
    }
    if !report.lint.findings.is_empty() {
        return Ok(1);
    }
    Ok(0)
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
