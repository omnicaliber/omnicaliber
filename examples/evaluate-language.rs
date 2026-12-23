//! Evaluate a configured glossary rule against labeled synthetic Markdown cases.
mod support;
use omnicaliber_core::execution::Services;
use std::{error::Error, path::PathBuf, process::ExitCode};

use clap::Parser;
use omnicaliber_core::{artifacts::markdown::Document, config::Config, semantic::lint_async};
use serde::Deserialize;

#[derive(Parser)]
struct Args {
    config: PathBuf,
    cases: PathBuf,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    text: String,
    violation: bool,
}

async fn evaluate(args: Args) -> Result<ExitCode, Box<dyn Error>> {
    let config: Config = serde_json::from_str(&std::fs::read_to_string(args.config)?)?;
    let rules = config.select(
        &support::registry()?,
        &["omnicaliber/ubiquitous-language-decision-model".into()],
    )?;
    dotenvy::dotenv().ok();
    let key = if let Some(variable) = config.decisions.credential_variable() {
        std::env::var(variable)?
    } else {
        String::new()
    };
    let client = config.decisions.clone().build(&key)?;
    println!("model: {}", config.decisions.settings.model);
    let mut false_positives = 0;
    let mut missed = 0;
    let mut errors = 0;
    let mut total = 0;
    for line in std::fs::read_to_string(args.cases)?
        .lines()
        .filter(|line| !line.trim().is_empty())
    {
        let case: Case = serde_json::from_str(line)?;
        total += 1;
        let report = lint_async(
            &Document::parse(&case.text),
            &rules,
            Services::new(Some(&client)),
            &omnicaliber_core::cancellation::Cancellation::default(),
        )
        .await;
        if report.planned() {
            return Err("evaluation requires completed judgments".into());
        }
        let report = &report.artifacts()[0];
        if !report.failures().is_empty() {
            errors += 1;
            eprintln!("ERROR {}: {:?}", case.name, report.failures());
            continue;
        }
        let found = !report.findings().is_empty();
        false_positives += usize::from(found && !case.violation);
        missed += usize::from(!found && case.violation);
        println!("{}: expected={}, found={found}", case.name, case.violation);
    }
    println!("cases={total}, false_positives={false_positives}, missed={missed}, errors={errors}");
    Ok(if false_positives + missed + errors == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    match evaluate(Args::parse()).await {
        Ok(code) => code,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(2)
        }
    }
}
