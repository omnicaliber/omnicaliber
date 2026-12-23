//! Accepted findings carry over only while their own rule's identity holds.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;
use omnicaliber_core::{
    artifacts::{
        markdown::Document,
        structured::{self, Input, Selection},
    },
    execution::{
        Services, lint_document, lint_document_sync, lint_structured, run_results::RunReport, sdk,
    },
    finding_management::{baseline::Baseline, revisions::State},
    plugins::Cancellation,
    rules::Rule,
};
use serde_json::json;
use std::collections::BTreeMap;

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

fn configured(rules: &[(&str, serde_json::Value)]) -> Vec<Rule> {
    rules
        .iter()
        .map(|(id, options)| common::rule(id, options.clone()))
        .collect()
}

/// Accepted state of each finding, by rule, after matching `baseline`.
fn accepted(mut report: RunReport, baseline: &Baseline) -> BTreeMap<String, bool> {
    baseline.apply(&mut report).unwrap();
    report.artifacts()[0]
        .findings()
        .iter()
        .map(|finding| (finding.rule_id.to_string(), finding.accepted()))
        .collect()
}

#[test]
fn another_rule_s_configuration_leaves_accepted_findings_alone() {
    let document = Document::parse("Utilize it — now.");
    let dash = ("omnicaliber/no-em-dash", json!({}));
    let terms = |preferred: &str| {
        (
            "omnicaliber/preferred-terms",
            json!({"terms": {"utilize": preferred}}),
        )
    };
    let run =
        |rules: &[(&str, serde_json::Value)]| lint_document_sync(&document, &configured(rules));
    let baseline = Baseline::from_report(&run(std::slice::from_ref(&dash))).unwrap();
    let added = accepted(run(&[dash.clone(), terms("use")]), &baseline);
    assert!(added["omnicaliber/no-em-dash"]);
    assert!(!added["omnicaliber/preferred-terms"]);

    let baseline = Baseline::from_report(&run(&[dash.clone(), terms("use")])).unwrap();
    let changed = accepted(run(&[dash, terms("apply")]), &baseline);
    assert!(changed["omnicaliber/no-em-dash"]);
    assert!(!changed["omnicaliber/preferred-terms"]);
}

#[tokio::test]
async fn a_structured_selection_is_part_of_the_identity() {
    let source = r#"{"body":"one—two"}"#;
    let rules = configured(&[("omnicaliber/no-em-dash", json!({}))]);
    let run = async |selection: serde_json::Value| {
        let input = Input::from_document(structured::Document::parse_json(source).unwrap());
        let selection: Selection = serde_json::from_value(selection).unwrap();
        lint_structured(&input, &selection.compile().unwrap(), &rules, None).await
    };
    let baseline = Baseline::from_report(&run(json!({"fields": ["$.body"]})).await).unwrap();
    let same = accepted(run(json!({"fields": ["$.body"]})).await, &baseline);
    assert!(same["omnicaliber/no-em-dash"]);
    let other = accepted(run(json!({"fields": ["$.*"]})).await, &baseline);
    assert!(!other["omnicaliber/no-em-dash"]);
}

#[tokio::test]
async fn a_model_identifies_only_the_rules_that_call_it() {
    use omnicaliber_core::{
        accounting::{Account, Assumptions},
        decisions::{OpenRouter, OpenRouterConfig},
    };
    let rules = configured(&[
        ("omnicaliber/no-em-dash", json!({})),
        (
            "omnicaliber/documentation-decision-model",
            json!({"documentation": {
                "edition": "ASD-STE100 Issue 9",
                "document_type": "reference",
                "mode": "descriptive"
            }}),
        ),
    ]);
    let run = async |key: &str, model: &str| {
        // A planning account makes no requests.
        let price = json!({
            "per_request": 0, "input_per_million": 0, "output_per_million": 0,
            "bytes_per_token": 4, "output_tokens": 0
        });
        let assumptions = json!({
            "source": "offline fixture", "budget_usd": 1,
            "models": {"first": price, "second": price}
        });
        let assumptions = Assumptions::parse(&assumptions.to_string()).unwrap();
        let settings = OpenRouterConfig {
            model: model.into(),
            ..OpenRouterConfig::default()
        };
        let provider = OpenRouter::new(key, settings)
            .unwrap()
            .with_account(Account::new(assumptions, true).unwrap())
            .unwrap();
        let report = lint_document(
            &Document::parse("Plain text."),
            &rules,
            Services {
                provider: Some(&provider),
                ..Services::default()
            },
            &Cancellation::default(),
        )
        .await;
        report.artifacts()[0].evaluation_identities().clone()
    };
    let first = run("one", "first").await;
    assert_eq!(first, run("another key", "first").await);
    let other = run("one", "second").await;
    let changed: Vec<_> = first
        .keys()
        .filter(|id| first[*id] != other[*id])
        .map(ToString::to_string)
        .collect();
    assert_eq!(changed, ["omnicaliber/documentation-decision-model"]);
}

#[test]
fn caller_semantics_apply_only_to_callback_rules() {
    let run = |semantics: &str, baseline: Option<&str>| -> serde_json::Value {
        let request = json!({
            "path": "input.md", "source": "one — two", "semantics": semantics,
            "checks": [{"id": "test/check", "failures": [], "findings": [
                {"message": "flagged", "spans": [{"start": 0, "end": 3}]}
            ]}],
            "builtin_rules": {"omnicaliber/no-em-dash": {}}
        });
        let result = sdk::finish_json_with_registry(
            common::registry(),
            &request.to_string(),
            baseline,
            baseline.is_none(),
        );
        serde_json::from_str(&result.unwrap()).unwrap()
    };
    let baseline = run("v1", None)["baseline"].to_string();
    let changed = run("v2", Some(&baseline));
    let findings = changed["report"]["artifacts"][0]["findings"]
        .as_array()
        .unwrap();
    assert_eq!(findings.len(), 2);
    for finding in findings {
        assert_eq!(
            finding["accepted"],
            finding["rule_id"] == "omnicaliber/no-em-dash"
        );
    }
}

/// Two worker plugins that each flag the first byte of any file.
struct Workers(tempfile::TempDir);

impl Workers {
    fn new() -> Self {
        let workers = Self(tempfile::tempdir().unwrap());
        for name in ["first", "second"] {
            workers.write(
                &format!("{name}.json"),
                &json!({
                    "protocol": 2, "id": name, "version": "1.0.0",
                    "command": ["python3", format!("./{name}.py")],
                    "rules": {"check": {
                        "requires": ["prose"], "options_schema": {"type": "object"}
                    }}
                })
                .to_string(),
            );
            workers.script(name, "");
        }
        workers.policy(&json!({}), &json!({}));
        workers.write("input.md", "text");
        workers.write("reference.md", "reference");
        workers
    }

    fn write(&self, file: &str, content: &str) {
        std::fs::write(self.0.path().join(file), content).unwrap();
    }

    fn script(&self, name: &str, body: &str) {
        self.write(
            &format!("{name}.py"),
            &common::worker(
                name,
                &format!("{body}\nresult = {{'findings': [{{'message': 'flagged', 'location': {{'kind': 'file'}}}}]}}"),
            ),
        );
    }

    fn policy(&self, second: &serde_json::Value, sources: &serde_json::Value) {
        self.write(
            "policy.json",
            &json!({
                "plugins": [
                    {"manifest": "first.json", "version": "1.0.0"},
                    {"manifest": "second.json", "version": "1.0.0"}
                ],
                "sources": sources,
                "rules": {"first/check": {}, "second/check": {"options": second}}
            })
            .to_string(),
        );
    }

    async fn run(&self) -> RunReport {
        common::Checker::load(
            common::opt_in_registry(),
            &self.0.path().join("policy.json"),
        )
        .unwrap()
        .run(
            &[self.0.path().join("input.md")],
            &[],
            false,
            &Cancellation::default(),
        )
        .await
        .unwrap()
    }
}

#[tokio::test]
async fn worker_findings_return_only_for_the_rule_that_changed() {
    let workers = Workers::new();
    let baseline = Baseline::from_report(&workers.run().await).unwrap();

    workers.policy(&json!({}), &json!({"unused": "reference.md"}));
    let unrelated = accepted(workers.run().await, &baseline);
    assert!(unrelated["first/check"] && unrelated["second/check"]);

    workers.policy(&json!({"level": 2}), &json!({}));
    let options = accepted(workers.run().await, &baseline);
    assert!(options["first/check"] && !options["second/check"]);

    workers.policy(&json!({}), &json!({}));
    workers.script("second", "# a new revision");
    let edited = accepted(workers.run().await, &baseline);
    assert!(edited["first/check"] && !edited["second/check"]);
}

#[tokio::test]
async fn one_worker_tracks_private_shared_and_unknown_dependencies() {
    let workers = Workers::new();
    let mut rules = json!({});
    for name in ["left", "right", "other", "unknown"] {
        rules[name] = json!({"requires": ["prose"], "options_schema": {"type": "object"}});
    }
    rules["left"]["implementation_files"] = json!(["left.py", "shared.py"]);
    rules["right"]["implementation_files"] = json!(["right.py", "shared.py"]);
    rules["other"]["implementation_files"] = json!(["other.py"]);
    workers.write(
        "first.json",
        &json!({
            "protocol": 2, "id": "first", "version": "1.0.0",
            "command": ["python3", "./first.py"], "rules": rules
        })
        .to_string(),
    );
    workers.write(
        "policy.json",
        &json!({
            "plugins": [{"manifest": "first.json", "version": "1.0.0"}],
            "rules": {"first/left": {}, "first/right": {}, "first/other": {}, "first/unknown": {}}
        })
        .to_string(),
    );
    workers.write("shared.py", "limit = 1");
    workers.write("left.py", "from shared import limit");
    workers.write("right.py", "from shared import limit");
    workers.write("other.py", "limit = 2");
    workers.script(
        "first",
        "if r['export'] != 'unknown': assert __import__(r['export']).limit > 0",
    );
    let baseline = Baseline::from_report(&workers.run().await).unwrap();
    let matches = |report| {
        let results = accepted(report, &baseline);
        ["first/left", "first/right", "first/other", "first/unknown"].map(|id| results[id])
    };
    assert_eq!(matches(workers.run().await), [true; 4]);
    workers.write("left.py", "from shared import limit\nlimit += 1");
    assert_eq!(matches(workers.run().await), [false, true, true, false]);
    workers.write("left.py", "from shared import limit");
    workers.write("shared.py", "limit = 100");
    let report = workers.run().await;
    let diff = baseline
        .diff(&Baseline::from_report(&report).unwrap())
        .unwrap();
    assert_eq!(diff.counts.unchanged, 1);
    assert_eq!(diff.counts.removed, 3);
    for change in diff.groups.iter().flat_map(|group| &group.removed) {
        assert_eq!(change.correspondence.state, State::Unassessed);
    }
    assert_eq!(matches(report), [false, false, true, false]);
    workers.write("shared.py", "limit = 1");
    workers.script("first", "import other");
    assert_eq!(matches(workers.run().await), [false; 4]);
    std::fs::remove_file(workers.0.path().join("shared.py")).unwrap();
    let report = workers.run().await;
    let failures = report.artifacts()[0].failures();
    assert_eq!(failures.len(), 3);
    assert!(
        failures
            .iter()
            .all(|failure| failure.message.contains("shared.py"))
    );
}

#[tokio::test]
async fn a_planned_rule_depends_on_the_diagnostics_adapter() {
    let workers = Workers::new();
    workers.write(
        "first.json",
        &json!({
            "protocol": 2, "id": "first", "version": "1.0.0",
            "command": ["python3", "./first.py"],
            "rules": {"check": {
                "requires": ["omnicaliber/plan-inputs@1"], "options_schema": {"type": "object"}
            }},
            "adapters": {"scan": {
                "provides": ["omnicaliber/code-diagnostics@1"],
                "options_schema": {"type": "object"}
            }}
        })
        .to_string(),
    );
    let identity = async |options: serde_json::Value| {
        workers.write(
            "policy.json",
            &json!({
                "plugins": [{"manifest": "first.json", "version": "1.0.0"}],
                "adapters": {"omnicaliber/code-diagnostics@1": {
                    "id": "first/scan", "options": options
                }},
                "rules": {"first/check": {}}
            })
            .to_string(),
        );
        let report = workers.run().await;
        report.artifacts()[0].evaluation_identities().clone()
    };
    let first = identity(json!({})).await;
    assert_eq!(first, identity(json!({})).await);
    assert_ne!(first, identity(json!({"level": 2})).await);
}

#[tokio::test]
async fn a_worker_that_changes_during_the_run_fails_only_its_own_rules() {
    let workers = Workers::new();
    workers.script(
        "second",
        "path = pathlib.Path(__file__)\npath.write_text(path.read_text() + '\\n# changed')",
    );
    let report = workers.run().await;
    let artifact = &report.artifacts()[0];
    assert_eq!(artifact.findings().len(), 2);
    assert_eq!(artifact.completed(), ["first/check"]);
    let failed: Vec<_> = artifact
        .failures()
        .iter()
        .map(|failure| failure.subject.as_str())
        .collect();
    assert_eq!(failed, ["second/check"]);
}

#[test]
fn missing_sections_at_the_same_position_have_independent_acceptances() {
    let document = Document::parse("# Hello\n");
    let run = |names: &[&str], level| {
        let rule = rules_standard::required_sections(
            names.iter().map(|name| (*name).to_owned()).collect(),
            level,
        )
        .unwrap();
        lint_document_sync(&document, &[rule])
    };
    let names = ["Behavior", "Out of scope"];
    let report = run(&names, 2);
    let baseline = Baseline::from_report(&report).unwrap();
    let mut json = serde_json::to_value(&baseline).unwrap();
    let path = report.artifacts()[0].path().as_str();
    let entry = &mut json["entries"][path];
    let occurrences = &mut entry["revision"]["occurrences"];
    assert_eq!(occurrences.as_array().unwrap().len(), 2);
    let first = occurrences[0]["id"].as_str().unwrap().to_owned();
    occurrences[0]["message"] = json!("Old wording");
    let states = |baseline: &Baseline, mut report: RunReport| {
        baseline.apply(&mut report).unwrap();
        report.artifacts()[0]
            .findings()
            .iter()
            .map(omnicaliber_core::execution::run_results::Diagnostic::accepted)
            .collect::<Vec<_>>()
    };
    let read = |value: &serde_json::Value| Baseline::from_json(&value.to_string()).unwrap();
    assert_eq!(states(&read(&json), run(&names, 2)), [true, true]);
    json["entries"][path]["accepted"] = json!([first]);
    let partial = read(&json);
    assert_eq!(states(&partial, run(&names, 2)), [true, false]);
    assert_eq!(
        states(&partial, run(&["Examples", "Out of scope"], 2)),
        [false, false]
    );
    assert_eq!(states(&partial, run(&names, 3)), [false, false]);
}

#[test]
fn section_acceptance_follows_unchanged_heading_evidence_only() {
    let rule = rules_standard::required_sections(vec!["Decision".into()], 2).unwrap();
    let run =
        |source: &str| lint_document_sync(&Document::parse(source), std::slice::from_ref(&rule));
    let baseline = Baseline::from_report(&run("# Title\n### Decision\n")).unwrap();
    for (source, accepted) in [
        ("# Title\n\nMore text.\n\n### Decision\n", true),
        ("# Title\n## decision\n", false),
        ("# Title\n", false),
        ("# Title\n### Decision\n### Decision\n", false),
    ] {
        let mut report = run(source);
        baseline.apply(&mut report).unwrap();
        let findings = report.artifacts()[0].findings();
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].accepted(), accepted, "{source}");
    }
}
