//! Native Rust worker implementing the same contract as plugins/rule.py.
use serde_json::{Value, json};
use std::io::{BufRead, Write};

fn avoid(text: &str, options: &Value) -> Result<Value, &'static str> {
    let phrase = options["phrase"]
        .as_str()
        .filter(|phrase| !phrase.is_empty())
        .ok_or("missing phrase")?;
    let findings: Vec<_> = text
        .match_indices(phrase)
        .map(|(start, value)| {
            let span = json!({"start": start, "end": start + value.len()});
            json!({
                "location": {"kind": "prose", "span": span},
                "code": "avoid-phrase",
                "message": "Avoid this phrase",
            })
        })
        .collect();
    Ok(json!({ "findings": findings }))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut output = std::io::stdout().lock();
    // The host sends one request on each line, and closes the pipe when it's done.
    for line in std::io::stdin().lock().lines() {
        let request: Value = serde_json::from_str(&line?)?;
        if request["protocol"] != 2 || request["operation"] != "check" {
            return Err("expected protocol-2 check request".into());
        }
        let text = request["prose"]["text"]
            .as_str()
            .ok_or("missing prose text")?;
        // Each rule gets its own response, so a failure leaves the others' findings.
        for check in request["checks"].as_array().ok_or("missing checks")? {
            let mut response = json!({
                "protocol": 2,
                "request": request["request"],
                "export": check["export"],
                "id": "rust-phrases",
                "version": "1.0.0",
            });
            match avoid(text, &check["options"]) {
                Ok(result) => response["result"] = result,
                Err(error) => response["error"] = error.into(),
            }
            writeln!(output, "{response}")?;
            output.flush()?;
        }
    }
    Ok(())
}
