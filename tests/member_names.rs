//! Check source evidence, incomplete judgments and reuse through the source runner.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;
#[path = "common/decision_server.rs"]
mod decision_server;

use decision_server::{local, server};
use omnicaliber_core::{
    cancellation::Cancellation,
    decision_cache::DecisionCache,
    decisions::OpenRouter,
    execution::{
        Services,
        linked_source::{Linked, LinkedFiles, LinkedInputs, lint_linked_source_async},
        run_results::RunReport,
    },
    formats::Format,
};
use serde_json::json;
use std::{sync::Arc, time::Duration};

struct NoFiles;
impl LinkedFiles for NoFiles {
    fn read(&self, _: &str) -> Linked {
        Linked::Missing
    }
}

async fn run(path: &str, source: &str, provider: &OpenRouter) -> RunReport {
    let rules = [common::rule("omnicaliber/member-names", json!({}))];
    lint_linked_source_async(
        Format::from_path(path).unwrap(),
        source,
        &rules,
        LinkedInputs {
            path,
            files: &NoFiles,
        },
        Services::new(Some(provider)),
        &Cancellation::default(),
    )
    .await
    .0
    .unwrap()
}

#[tokio::test]
async fn check_serialized_boolean_keys_and_reuse_scores() {
    let (url, calls) = server(
        "authorization: bearer test-key",
        Arc::new(|request| {
            let score = match request["state"]["name"].as_str().unwrap() {
                "case_sensitive" => 0.01,
                "case_insensitive" => {
                    let question = request["questions"]["negative-boolean"]["instructions"]
                        .as_str()
                        .unwrap();
                    assert!(question.contains("insensitive is in- plus sensitive"));
                    0.96
                }
                "disable_logging" => 0.85,
                "logging_enabled" => {
                    assert_eq!(request["state"]["context"]["description"], "Write logs");
                    assert_eq!(request["state"]["context"]["default"], false);
                    0.2
                }
                name => panic!("unexpected property {name}"),
            };
            json!({"answers":{"negative-boolean":{"type":"noul","noul":score}}})
        }),
    );
    let directory = tempfile::tempdir().unwrap();
    let cache = DecisionCache::open(
        directory.path().join("names.sqlite3"),
        Duration::from_hours(1),
        "test",
    )
    .await
    .unwrap();
    let provider = local(&url).with_cache(cache);
    let source = r#"{"properties":{"é/~":{"$defs":{"Comparison":{"properties":{
        "case_sensitive":{"type":"boolean","default":true},
        "case_insensiti\u0076e":{"type":["boolean","null"]},
        "disable_logging":{"type":"boolean"},
        "logging_enabled":{"type":"boolean","description":"Write logs","default":false},
        "skip":{"type":"string"}
    }}}}},"examples":[{"properties":{"fake":{"type":"boolean"}}}]}"#;
    for _ in 0..2 {
        let results =
            common::findings(run("options.schema.json", source, &provider).await).unwrap();
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].confidence, Some(0.96));
        assert_eq!(results[1].confidence, Some(0.85));
        assert_eq!(results[0].finding_code.as_deref(), Some("negative-boolean"));
        assert_eq!(results[0].primary().excerpt, r#""case_insensiti\u0076e""#);
    }
    assert_eq!(calls.lock().unwrap().len(), 4);
}

#[tokio::test]
async fn preserve_findings_alongside_uncertain_and_missing_answers() {
    let (url, calls) = server(
        "authorization: bearer test-key",
        Arc::new(|request| {
            let (code, score) = match request["state"]["name"].as_str().unwrap() {
                "shipment" | "title" => {
                    let state = &request["state"];
                    let context = &state["context"];
                    let action = state["name"] == "shipment";
                    assert_eq!(
                        context["documentation"],
                        if action {
                            "Sends a parcel to its destination."
                        } else {
                            "Returns the title."
                        }
                    );
                    assert!(
                        context["signature"]
                            .as_str()
                            .unwrap()
                            .starts_with("pub fn ")
                    );
                    assert!(!context["signature"].as_str().unwrap().contains('{'));
                    return json!({"answers":{
                        "method-action":{"type":"noul","noul":if action {0.75} else {0.25}},
                        "nonverb":{"type":"noul","noul":0.55}
                    }});
                }
                "item_list" => ("field-name", 0.5),
                "disabled" => return json!({"answers":{}}),
                name => panic!("unexpected member {name}"),
            };
            json!({"answers":{(code):{"type":"noul","noul":score}}})
        }),
    );
    let provider = local(&url);
    let source = r#"
        pub struct Parcel { pub item_list: Vec<Item>, pub disabled: bool, private: bool }
        impl Parcel {
            /// Sends a parcel
            /// to its destination.
            ///
            /// More details stay local.
            #[inline]
            pub fn shipment(&mut self, address: Address) { send(self, address); }
            // Internal note.
            /** Returns the title. */
            pub fn title(&self) -> &str { "title" }
            pub fn new() -> Self { todo!() }
            fn hidden(&self) {}
            // omnicaliber-disable-next-line omnicaliber/member-names: external interface
            pub fn ignored(&self) {}
        }
        impl Dispatch for Parcel { fn dispatch(&self) {} }
    "#;
    let report = run("parcel.rs", source, &provider).await;
    let artifact = &report.artifacts()[0];
    assert_eq!(artifact.findings().len(), 1);
    assert_eq!(artifact.findings()[0].confidence, Some(0.55));
    assert_eq!(artifact.findings()[0].primary().excerpt, "shipment");
    assert_eq!(artifact.failures().len(), 2);
    assert!(artifact.failures().iter().any(|f| {
        f.message.contains("uncertain")
            && f.status == omnicaliber_core::execution::run_results::OutcomeStatus::Inconclusive
            && f.location
                .as_ref()
                .is_some_and(|loc| &source[loc.span.clone()] == "item_list")
    }));
    assert!(
        common::findings(run("empty.rs", "fn main() {}", &provider).await)
            .unwrap()
            .is_empty()
    );
    assert_eq!(calls.lock().unwrap().len(), 4);
}

#[tokio::test]
async fn documentation_changes_invalidate_only_the_affected_method() {
    let (url, calls) = server(
        "authorization: bearer test-key",
        Arc::new(|request| {
            let state = &request["state"];
            let docs = &state["context"]["documentation"];
            if state["name"] == "reset" {
                assert_eq!(docs, "");
            }
            let action = docs == "Records the latest result." || state["name"] == "reset";
            json!({"answers":{
                "method-action":{"type":"noul","noul":if action {0.97} else {0.01}},
                "nonverb":{"type":"noul","noul":if state["name"] == "reset" {0.02} else {0.98}}
            }})
        }),
    );
    let directory = tempfile::tempdir().unwrap();
    let cache = DecisionCache::open(
        directory.path().join("docs.sqlite3"),
        Duration::from_hours(1),
        "test",
    )
    .await
    .unwrap();
    let provider = local(&url).with_cache(cache);
    let source = "impl Log {\n/// Returns the latest result.\npub fn result(&mut self) -> Result { todo!() }\npub fn reset(&mut self) {}\n}";
    let edited = source.replace("Returns", "Records");
    for (input, expected) in [(source, 0), (edited.as_str(), 1), (edited.as_str(), 1)] {
        let findings = common::findings(run("log.rs", input, &provider).await).unwrap();
        assert_eq!(findings.len(), expected);
    }
    assert_eq!(calls.lock().unwrap().len(), 3);
}

#[tokio::test]
async fn typed_receiver_is_a_method_but_a_boxed_argument_is_not() {
    let (url, calls) = server(
        "authorization: bearer test-key",
        Arc::new(|_| {
            json!({"answers":{
                "method-action":{"type":"noul","noul":0.98},
                "nonverb":{"type":"noul","noul":0.99}
            }})
        }),
    );
    let provider = local(&url);
    let source = "impl Parcel {
        pub fn shipment(self: Box<Self>) {}
        pub fn from_box(parcel: Box<Self>) -> Self { *parcel }
    }";
    let findings = common::findings(run("parcel.rs", source, &provider).await).unwrap();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].primary().excerpt, "shipment");
    assert_eq!(calls.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn check_nested_boolean_keys_in_additional_and_unevaluated_schemas() {
    let (url, calls) = server(
        "authorization: bearer test-key",
        Arc::new(|_| json!({"answers":{"negative-boolean":{"type":"noul","noul":0.99}}})),
    );
    let provider = local(&url);
    let source = r#"{
        "unevaluatedProperties":{"properties":{"no_cache":{"type":"boolean"}}},
        "unevaluatedItems":{"properties":{"no_sort":{"type":"boolean"}}},
        "additionalItems":{"properties":{"no_filter":{"type":"boolean"}}},
        "dependencies":{"mode":{"properties":{"no_log":{"type":"boolean"}}},"other":["mode"]}
    }"#;
    let findings = common::findings(run("extra.schema.json", source, &provider).await).unwrap();
    let keys: Vec<_> = findings
        .iter()
        .map(|f| f.primary().excerpt.as_str())
        .collect();
    assert_eq!(
        keys,
        [
            r#""no_cache""#,
            r#""no_sort""#,
            r#""no_filter""#,
            r#""no_log""#
        ]
    );
    assert_eq!(calls.lock().unwrap().len(), 4);
}
