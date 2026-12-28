//! Review a document's claims against a caller-approved corpus.
//!
//! [`document_review::review`] splits the target into sentence claims. For each
//! suitable claim, Rust selects evidence from the approved corpus locally.
//! Calibrated
//! decisions then classify the claim as supported, insufficient, irrelevant, or
//! contradicted by that evidence, or the report records why it could not
//! (for example `unsuitable`, `no_evidence`, or `failed`). Every claim keeps its
//! status, the evidence and its source ranges, and the retrieval trace.
//!
//! The target and corpus here are synthetic. The target says backups are kept
//! for 90 days and stored in two regions; the approved handbook and policy say
//! 30 days and one region.
//!
//! By default this is a planning run: no credentials are read and no network
//! request is made. The report shows each selected claim as `planned`. The cost
//! estimate covers only the first stage, which judges whether each claim is
//! worth reviewing, because later requests depend on its answers. Pass `--execute` to
//! run the review with `OPENROUTER_API_KEY` from the environment, which can incur
//! model charges up to the budget below. Live runs reuse exact decisions for
//! 30 days. Generation requests can still incur charges on each run.
//!
//! Run with `cargo run --example approved-document-review [-- --execute]`.
#[path = "support/decision_cache.rs"]
mod decision_cache;
use std::collections::BTreeMap;

use omnicaliber_core::{
    accounting::{Account, Assumptions, ModelAssumptions},
    cancellation::Cancellation,
    decisions::{OpenRouter, OpenRouterConfig},
    document_review::{self, Policy},
    generation,
    retrieval::{Corpus, Source},
};

const GENERATION_MODEL: &str = "openai/gpt-4.1-mini";
const DECISION_MODEL: &str = "typesafe/jev-1.14";

const TARGET: &str = "\
# Service overview

Nightly backups are retained for 90 days. Backup copies are stored in two regions.
";

const HANDBOOK: &str = "\
# Operations handbook

## Backups

Nightly backups run at 02:00 UTC and are retained for 30 days.
";

const POLICY: &str = "\
# Data policy

Customer data is stored in the EU region. Backup copies stay in the same region.
";

fn source(path: &str, text: &str, authority: &str) -> Source {
    Source {
        path: path.to_owned(),
        text: text.to_owned(),
        markdown: true,
        authority: authority.to_owned(),
        scope: "current operations".to_owned(),
    }
}

/// Prices from the provider's public model pages, assuming one byte per token
/// so the budget errs high.
fn assumptions() -> Assumptions {
    let generation = ModelAssumptions {
        per_request: 0.0,
        input_per_million: 0.4,
        output_per_million: 1.6,
        bytes_per_token: 1.0,
        output_tokens: 2048.0,
    };
    let decisions = ModelAssumptions {
        per_request: 0.0,
        input_per_million: 0.042,
        output_per_million: 0.0,
        bytes_per_token: 1.0,
        output_tokens: 100.0,
    };
    Assumptions {
        source: "OpenRouter public model pages checked 2026-12-07".to_owned(),
        budget_usd: Some(0.25),
        models: BTreeMap::from([
            (GENERATION_MODEL.to_owned(), generation),
            (DECISION_MODEL.to_owned(), decisions),
        ]),
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let execute = match std::env::args().nth(1).as_deref() {
        None => false,
        Some("--execute") => true,
        Some(_) => return Err("usage: approved-document-review [--execute]".into()),
    };
    let key = if execute {
        std::env::var("OPENROUTER_API_KEY").map_err(|_| "--execute requires OPENROUTER_API_KEY")?
    } else {
        "planning-only".to_owned()
    };
    let account = Account::new(assumptions(), !execute)?;
    let generator = generation::Client::new(
        &key,
        generation::Config {
            model: GENERATION_MODEL.to_owned(),
            endpoint: "https://openrouter.ai/api/v1/chat/completions".to_owned(),
            max_tokens: 2048,
            timeout_seconds: 120,
        },
        account.clone(),
    )?;
    // Both clients share one account, so the budget covers the whole review.
    let decisions = OpenRouter::new(
        &key,
        OpenRouterConfig {
            model: DECISION_MODEL.to_owned(),
            ..OpenRouterConfig::default()
        },
    )?
    .with_account(account.clone())?;
    let decisions = if execute {
        decisions.with_cache(decision_cache::open("approved-document-review-v1").await?)
    } else {
        decisions
    };

    let target = source("overview.md", TARGET, "review target");
    let corpus = Corpus::new(vec![
        source("handbook.md", HANDBOOK, "operations runbook"),
        source("policy.md", POLICY, "approved policy"),
    ])?;
    let report = document_review::review(
        &target,
        &corpus,
        &Policy::default(),
        &generator,
        &decisions,
        &Cancellation::default(),
    )
    .await?;

    println!(
        "{} candidates, {} omitted, errors {:?}",
        report.candidates, report.omitted, report.errors
    );
    for evaluation in &report.evaluations {
        println!("[{}] {}", evaluation.status, evaluation.claim);
        if !evaluation.reason.is_empty() {
            println!("    {}", evaluation.reason);
        }
        for evidence in &evaluation.evidence {
            for passage in &evidence.passages {
                println!(
                    "    evidence {} bytes {}..{}",
                    evidence.path, passage.span.start, passage.span.end
                );
            }
        }
    }
    let accounting = account.report()?;
    println!(
        "planning: {}, estimated ${:.4}, accounted ${:.4}",
        accounting.planning, accounting.estimated_usd, accounting.accounted_usd
    );
    std::process::exit(report.exit_status());
}
