//! Generate native results for cross-runtime browser parity tests.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let fixtures: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("../tests/fixtures.json"))?;
    let results: Vec<_> = fixtures
        .into_iter()
        .map(|fixture| {
            let result = omnicaliber_browser::lint_json(
                fixture["source"].as_str().unwrap_or_default(),
                &fixture["config"].to_string(),
                &omnicaliber_browser::RunOptions::default(),
            );
            serde_json::json!({"fixture": fixture, "result": result})
        })
        .collect();
    println!("{}", serde_json::to_string(&results)?);
    Ok(())
}
