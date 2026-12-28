//! Run a native comparison with explicit price assumptions and a shared account.
#[path = "native/compare.rs"]
mod comparison;
#[path = "support/decision_cache.rs"]
mod decision_cache;
mod support;
use omnicaliber_core::{
    accounting::{Account, Assumptions},
    decisions::{OpenRouter, OpenRouterConfig},
    execution::model_calls::ModelService,
    plugins::{Cancellation, Host},
};
use std::{collections::BTreeMap, path::Path};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), String> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let [policy, statement, prices] = args.as_slice() else {
        return Err("usage: native-compare-prose POLICY STATEMENT PRICE_ASSUMPTIONS".into());
    };
    let assumptions =
        Assumptions::parse(&std::fs::read_to_string(prices).map_err(|e| e.to_string())?)?;
    let account = Account::new(assumptions, false)?;
    let provider = OpenRouter::new(
        &std::env::var("OPENROUTER_API_KEY").map_err(|e| e.to_string())?,
        OpenRouterConfig::default(),
    )?
    .with_account(account)?
    .with_cache(decision_cache::open("native-compare-prose-v1").await?);
    let host = Host::load(&support::registry()?, Path::new(policy))?
        .with_models(ModelService::new(provider)?);
    let mut check = host
        .prepare_prose_check(
            "example/compare-prose",
            Path::new(statement),
            &BTreeMap::from([
                ("statement".into(), "primary".into()),
                ("reference".into(), "reference".into()),
            ]),
            &Cancellation::default(),
        )
        .await?;
    let result = comparison::compare(&host, &mut check).await;
    let report = check.finish(result);
    println!(
        "{}",
        serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
    );
    std::process::exit(i32::from(report.exit_code()));
}
