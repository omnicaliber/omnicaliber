//! Native Rust worker implementing the same contract as plugins/rule.py.
use serde_json::{Value, json};
use std::io::Read;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input)?;
    let request: Value = serde_json::from_str(&input)?;
    if request["protocol"] != 1 || request["operation"] != "check" {
        return Err("expected protocol-1 check request".into());
    }
    let text = request["prose"]["text"]
        .as_str()
        .ok_or("missing prose text")?;
    let phrase = request["options"]["phrase"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("missing phrase")?;
    let findings: Vec<_> = text.match_indices(phrase).map(|(start, value)| json!({"span": {"start": start, "end": start + value.len()}, "message": "Avoid this phrase"})).collect();
    println!(
        "{}",
        json!({"protocol": 1, "id": "rust-phrases", "version": "1.0.0", "result": {"findings": findings}})
    );
    Ok(())
}
