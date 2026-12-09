//! Retired rule identities cannot silently carry accepted findings into a new run.
use omnicaliber_core::finding_management::baseline::Baseline;
use serde_json::json;

fn record(check: &str) -> serde_json::Value {
    json!({
        "version": 4,
        "entries": {
            "input.md": {
                "version": 1,
                "revision": {
                    "document": {"namespace": "path", "id": "input.md"},
                    "snapshot": "snapshot",
                    "representation": "source",
                    "evaluations": [{
                        "check": check, "semantics": "v1", "extraction": "v1",
                        "scope": "source", "complete": true, "absence_complete": true
                    }],
                    "failures": [], "occurrences": []
                },
                "accepted": []
            }
        }
    })
}

#[test]
fn baseline_reads_reject_old_first_party_ids() {
    for id in ["no-em-dash", "builtin/no-em-dash"] {
        let check = format!("{}:{id}-", id.len());
        let result = Baseline::from_json(&record(&check).to_string());
        assert!(result.is_err(), "old identity {id} must fail");
    }
}

#[test]
fn canonical_and_caller_owned_checks_remain_readable() -> Result<(), String> {
    for id in ["omnicaliber/no-em-dash", "acme/style"] {
        Baseline::from_json(&record(&format!("{}:{id}-", id.len())).to_string())?;
    }
    Baseline::from_json(&record("caller/custom-check").to_string())?;
    Ok(())
}

#[test]
fn malformed_encoded_lengths_are_not_reinterpreted() {
    assert!(Baseline::from_json(&record("6:omnicaliber/no-em-dash-").to_string()).is_err());
}
