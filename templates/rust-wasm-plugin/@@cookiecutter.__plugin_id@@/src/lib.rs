use serde_json::{Value, json};

wit_bindgen::generate!({ world: "plugin" });

struct Plugin;

impl exports::omnicaliber::plugin::worker::Guest for Plugin {
    fn check(request: String) -> Result<String, String> {
        let input: Value = serde_json::from_str(&request).map_err(|e| e.to_string())?;
        if input["protocol"] != 2 || input["operation"] != "check" {
            return Err("expected a protocol 2 check".into());
        }
        let checks = input["checks"].as_array().ok_or("missing checks")?;
        if checks.len() != 1 || checks[0]["export"] != "no-todo" {
            return Err("expected one no-todo check".into());
        }
        let prose = input["prose"]["text"].as_str().ok_or("missing prose")?;
        Ok(json!({
            "protocol": 2,
            "request": input["request"],
            "export": "no-todo",
            "id": env!("CARGO_PKG_NAME"),
            "version": env!("CARGO_PKG_VERSION"),
            "result": {"findings": no_todo(prose)}
        })
        .to_string())
    }

    fn adapt(_request: String) -> Result<String, String> {
        Err("this plugin only checks prose".into())
    }
}

export!(Plugin);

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
