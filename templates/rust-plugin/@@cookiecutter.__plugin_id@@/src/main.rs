use serde_json::{json, Value};
use std::io::{BufRead, Write};

fn no_todo(prose: &str) -> Vec<Value> {
    prose
        .match_indices("TODO")
        .map(|(start, marker)| {
            json!({
                "location": {
                    "kind": "prose",
                    "span": {"start": start, "end": start + marker.len()}
                },
                "message": "Resolve the TODO."
            })
        })
        .collect()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut output = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let request: Value = serde_json::from_str(&line?)?;
        if request["protocol"] != 2 || request["operation"] != "check" {
            return Err("expected a protocol 2 check".into());
        }
        let text = request["prose"]["text"].as_str().ok_or("missing prose")?;
        for check in request["checks"].as_array().ok_or("missing checks")? {
            let mut response = json!({
                "protocol": 2,
                "request": request["request"],
                "export": check["export"],
                "id": env!("CARGO_PKG_NAME"),
                "version": env!("CARGO_PKG_VERSION")
            });
            if check["export"] == "no-todo" {
                response["result"] = json!({"findings": no_todo(text)});
            } else {
                response["error"] = "unknown rule".into();
            }
            writeln!(output, "{response}")?;
            output.flush()?;
        }
    }
    Ok(())
}
