//! Population semantics, source evidence, and failure preservation.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;
use omnicaliber_core::artifacts::text::TextSource;
use omnicaliber_core::rules::CheckResult;
use omnicaliber_core::{
    artifacts::structured::{Document, Input, Selection},
    config::Config,
    execution::incremental::IncrementalLint,
    execution::{self, AnalysisStage, RelatedLocation},
    rules::{Locality, Rule},
};
use serde_json::{Value, json};

fn rule(options: Value) -> Rule {
    let mut settings = json!({"rules":{"omnicaliber/unique-values":{}}});
    settings["rules"]["omnicaliber/unique-values"]["options"]["unique"] = options;
    let config: Config = serde_json::from_value(settings).unwrap();
    config.select(common::registry(), &[]).unwrap().remove(0)
}
async fn run(
    input: &Input<'_>,
    selection: Selection,
    options: Value,
) -> omnicaliber_core::execution::run_results::ArtifactReport {
    let report =
        execution::lint_structured(input, &selection.compile().unwrap(), &[rule(options)], None)
            .await;
    assert!(!report.planned());
    report.into_artifacts().remove(0)
}
async fn jsonl(
    source: &str,
    options: Value,
) -> omnicaliber_core::execution::run_results::ArtifactReport {
    run(&Input::parse_jsonl(source), Selection::default(), options).await
}

#[tokio::test]
async fn groups_are_complete_repeatable_and_linear_in_evidence() {
    let source =
        "{\"key\":\"b\"}\n{\"key\":\"a\"}\n{\"key\":\"b\"}\n{\"key\":\"a\"}\n{\"key\":\"b\"}\n";
    let first = jsonl(source, json!({"key":"$.key"})).await;
    let second = jsonl(source, json!({"key":"$.key"})).await;
    assert!(first.execution_errors().is_empty());
    assert_eq!(
        format!("{:?}", first.findings()),
        format!("{:?}", second.findings())
    );
    assert_eq!(first.findings().len(), 2);
    assert_eq!(
        first.findings()[0]
            .primary()
            .structured
            .as_ref()
            .unwrap()
            .record_line,
        Some(1)
    );
    assert_eq!(first.findings()[0].related.len(), 2);
    assert_eq!(first.findings()[1].related.len(), 1);
    let RelatedLocation::Structured { address, .. } = &first.findings()[0].related[1] else {
        panic!("structured evidence")
    };
    assert_eq!(address.record_line, Some(5));
    assert_eq!(address.field_pointer, "/key");
}

#[tokio::test]
async fn equality_is_typed_exact_and_does_not_normalize_text() {
    let source = "1\n1.0\n1e0\n\"1\"\ntrue\nfalse\n0\n-0.0\n9007199254740992.1\n9007199254740992.2\n\"é\"\n\"e\u{301}\"\n\"É\"\n\" é\"\n\"\"\n\"\"\n\"\\u00e9\"\n";
    let report = jsonl(source, json!({"key":"$"})).await;
    assert!(
        report.execution_errors().is_empty(),
        "{:?}",
        report.execution_errors()
    );
    assert_eq!(report.findings().len(), 4);
    assert_eq!(report.findings()[0].related.len(), 2);
    assert_eq!(
        report.findings()[1]
            .primary()
            .structured
            .as_ref()
            .unwrap()
            .record_line,
        Some(7)
    );
    assert_eq!(
        report.findings()[2]
            .primary()
            .structured
            .as_ref()
            .unwrap()
            .record_line,
        Some(11)
    );
    assert_eq!(
        report.findings()[3]
            .primary()
            .structured
            .as_ref()
            .unwrap()
            .record_line,
        Some(15)
    );
}

#[tokio::test]
async fn missing_null_and_invalid_selections_never_certify_uniqueness() {
    for (source, errors) in [
        ("{\"key\":\"x\"}\n{}\n{\"key\":null}\n{\"key\":\"x\"}", 2),
        (
            "{\"key\":\"x\"}\n{\"key\":[]}\n{\"key\":{}}\n{\"key\":\"x\"}",
            2,
        ),
    ] {
        let report = jsonl(source, json!({"key":"$.key"})).await;
        assert_eq!(report.findings().len(), 1);
        assert_eq!(report.execution_errors().len(), errors);
        for error in report.execution_errors() {
            let local = error.local.clone().unwrap();
            assert_eq!(local.stage, AnalysisStage::Evaluation);
            assert_eq!(local.rule_ids, ["omnicaliber/unique-values"]);
        }
    }
    let report = jsonl(
        "{}\n{\"key\":null}\n{\"key\":null}",
        json!({"key":"$.key","missing":"skip","null":"skip"}),
    )
    .await;
    assert!(report.execution_errors().is_empty() && report.findings().is_empty());
    let report = jsonl("{\"a\":1,\"b\":1}", json!({"key":"$.*"})).await;
    assert_eq!(report.execution_errors().len(), 1);
}

#[tokio::test]
async fn unusable_keys_name_the_record_and_suggest_list_items() {
    let source = r#"[{"key":"a"},{},{"key":null},{"key":[]}]"#;
    let input = Input::from_document(Document::parse_json(source).unwrap());
    let messages = |report: &omnicaliber_core::execution::run_results::ArtifactReport| {
        report
            .execution_errors()
            .iter()
            .map(|error| error.message.clone())
            .collect::<Vec<_>>()
    };
    let items = Selection {
        records: "$[*]".into(),
        ..Selection::default()
    };
    assert_eq!(
        messages(&run(&input, items, json!({"key":"$.key"})).await),
        [
            "record \"/1\": $.key is missing",
            "record \"/2\": $.key is null",
            "record \"/3\": $.key selected a collection",
        ]
    );
    let hint = ". Its root is a list, so set structured.records to \"$[*]\" to check each item.";
    for (key, problem) in [
        ("$.key", ": $.key is missing"),
        ("$[2].key", ": $[2].key is null"),
        ("$[3].key", ": $[3].key selected a collection"),
    ] {
        assert_eq!(
            messages(&run(&input, Selection::default(), json!({"key":key})).await),
            [format!("the document{problem}{hint}")]
        );
    }
    assert_eq!(
        messages(&jsonl("{\"key\":1}\n{}\n[]", json!({"key":"$.key"})).await),
        [
            "record at JSONL line 2: $.key is missing".to_owned(),
            "record at JSONL line 3: $.key is missing".to_owned(),
        ]
    );
    let identified = Selection {
        record_id: Some("$.id".into()),
        ..Selection::default()
    };
    let input = Input::parse_csv("id,other\none,x\n");
    assert_eq!(
        messages(&run(&input, identified, json!({"key":"$.key"})).await),
        ["record (ID \"one\") at CSV line 2: $.key is missing"]
    );
}

#[tokio::test]
async fn equivalent_string_populations_across_formats_retain_evidence() {
    let inputs = [
        (
            Input::from_document(
                Document::parse_json(r#"[{"key":"a"},{"key":"b"},{"key":"a"}]"#).unwrap(),
            ),
            "$[*]",
            false,
        ),
        (
            Input::from_document(Document::parse_yaml("- key: a\n- key: b\n- key: a\n").unwrap()),
            "$[*]",
            false,
        ),
        (
            Input::parse_jsonl("{\"key\":\"a\"}\n{\"key\":\"b\"}\n{\"key\":\"a\"}"),
            "$",
            false,
        ),
        (Input::parse_csv("key\na\nb\na\n"), "$", true),
    ];
    for (input, records, coarse) in inputs {
        let report = run(
            &input,
            Selection {
                records: records.into(),
                ..Selection::default()
            },
            json!({"key":"$.key"}),
        )
        .await;
        assert!(
            report.execution_errors().is_empty(),
            "{:?}",
            report.execution_errors()
        );
        assert_eq!(report.findings().len(), 1);
        let finding = &report.findings()[0];
        assert_eq!(finding.related.len(), 1);
        assert_eq!(
            finding.primary().structured.as_ref().unwrap().coarse,
            coarse
        );
        let RelatedLocation::Structured { address, .. } = &finding.related[0] else {
            panic!("structured evidence")
        };
        assert_eq!(address.coarse, coarse);
        assert_eq!(address.field_pointer, "/key");
        assert_eq!(
            finding.primary().evidence.representation().original(),
            &omnicaliber_core::artifacts::evidence::Snapshot::new(input.source().as_bytes())
        );
    }
    let report = run(
        &Input::parse_csv("key\n1\n1.0\ntrue\n"),
        Selection::default(),
        json!({"key":"$.key"}),
    )
    .await;
    assert!(report.execution_errors().is_empty() && report.findings().is_empty());
}

#[tokio::test]
async fn parse_errors_preserve_proven_duplicates_and_selection_errors_block_checks() {
    for input in [
        Input::parse_jsonl("{\"key\":1}\nbroken\n{\"key\":1}"),
        Input::parse_csv("key\na\nb,c\na\n"),
    ] {
        let report = run(&input, Selection::default(), json!({"key":"$.key"})).await;
        assert_eq!(report.execution_errors().len(), 1);
        assert_eq!(
            report.execution_errors()[0].local.as_ref().unwrap().stage,
            AnalysisStage::Parsing
        );
        assert_eq!(report.findings().len(), 1);
    }
    let report = run(
        &Input::parse_jsonl("{\"key\":\"a\"}\n{\"key\":\"a\"}"),
        Selection {
            record_id: Some("$.key".into()),
            ..Selection::default()
        },
        json!({"key":"$.key"}),
    )
    .await;
    assert_eq!(report.execution_errors().len(), 1);
    assert_eq!(
        report.execution_errors()[0].local.as_ref().unwrap().stage,
        AnalysisStage::Selection
    );
    assert!(report.findings().is_empty());
}

#[tokio::test]
async fn empty_populations_and_whole_population_invalidation() {
    let check = rule(json!({"key":"$.key"}));
    assert_eq!(check.metadata().locality(), Locality::Document);
    assert!(IncrementalLint::new(vec![check]).is_err());
    for source in ["", "{\"key\":1}", "{\"key\":1}\n{\"key\":2}"] {
        let report = jsonl(source, json!({"key":"$.key"})).await;
        assert!(report.execution_errors().is_empty() && report.findings().is_empty());
    }
    // Changing the second record creates a finding on the unchanged first record.
    let report = jsonl("{\"key\":1}\n{\"key\":1}", json!({"key":"$.key"})).await;
    assert_eq!(
        report.findings()[0]
            .primary()
            .structured
            .as_ref()
            .unwrap()
            .record_line,
        Some(1)
    );
    let report = jsonl("{\"key\":1}\n{\"key\":2}", json!({"key":"$.key"})).await;
    assert!(report.findings().is_empty());
}

#[tokio::test]
async fn reordering_preserves_group_membership_with_separate_record_identity() {
    for source in [
        "{\"id\":\"one\",\"key\":1}\n{\"id\":\"two\",\"key\":1}",
        "{\"id\":\"two\",\"key\":1}\n{\"id\":\"one\",\"key\":1}",
    ] {
        let report = run(
            &Input::parse_jsonl(source),
            Selection {
                record_id: Some("$.id".into()),
                ..Selection::default()
            },
            json!({"key":"$.key"}),
        )
        .await;
        assert!(report.execution_errors().is_empty());
        assert_eq!(report.findings().len(), 1);
        let finding = &report.findings()[0];
        let RelatedLocation::Structured { address, .. } = &finding.related[0] else {
            panic!("structured evidence")
        };
        let mut ids = [
            finding
                .primary()
                .structured
                .as_ref()
                .unwrap()
                .record_id
                .as_deref()
                .unwrap(),
            address.record_id.as_deref().unwrap(),
        ];
        ids.sort_unstable();
        assert_eq!(ids, ["one", "two"]);
    }
}

#[test]
fn config_schema_overrides_and_descriptions_agree() {
    use rules_standard::evaluation::front_matter::JsonSchema;
    let root = std::env::current_dir().unwrap();
    let base = json!({"rules":{"omnicaliber/unique-values":{ "options": { "unique":{"key":"$.key","missing":"skip"} } }},"overrides":[{"files":["special.json"],"rules":{"omnicaliber/unique-values":{ "options": { "unique":{"key":"$.other"} } }}}]});
    let validator = JsonSchema::new(
        &serde_json::from_str(include_str!("../schemas/omnicaliber.schema.json")).unwrap(),
    )
    .unwrap();
    assert!(
        validator
            .validate(&Document::parse_json(&base.to_string()).unwrap())
            .is_empty()
    );
    let scoped = serde_json::from_value::<Config>(base.clone())
        .unwrap()
        .compile(common::opt_in_registry(), &root)
        .unwrap();
    let rules = scoped
        .select(Some(&root.join("special.json")), &[])
        .unwrap();
    let params = serde_json::to_value(rules.builtin[0].options().clone()).unwrap();
    assert_eq!(
        params["unique"],
        json!({"key":"$.other","missing":"error","null":"error"})
    );
    let mut inherited = base.clone();
    inherited["overrides"][0]["rules"]["omnicaliber/unique-values"]["options"] = Value::Null;
    assert!(
        validator
            .validate(&Document::parse_json(&inherited.to_string()).unwrap())
            .is_empty()
    );
    let scoped = serde_json::from_value::<Config>(inherited)
        .unwrap()
        .compile(common::opt_in_registry(), &root)
        .unwrap();
    let rules = scoped
        .select(Some(&root.join("special.json")), &[])
        .unwrap();
    let params = serde_json::to_value(rules.builtin[0].options().clone()).unwrap();
    assert_eq!(params["unique"]["missing"], "skip");
    let mut invalid = base;
    invalid["overrides"][0]["rules"]["omnicaliber/unique-values"]["options"]["unique"]["key"] =
        json!("[");
    assert!(
        serde_json::from_value::<Config>(invalid)
            .unwrap()
            .compile(common::opt_in_registry(), &root)
            .is_err()
    );
    for settings in [
        json!({}),
        json!({"enabled":false,"unique":{"key":"["}}),
        json!({"unique":{"key":"$.key","null":"equal"}}),
        json!({"unique":{"key":"$.key","case_fold":true}}),
    ] {
        let config = serde_json::from_value::<Config>(
            json!({"rules":{"omnicaliber/unique-values":settings}}),
        );
        assert!(
            config.is_err()
                || config
                    .unwrap()
                    .compile(common::opt_in_registry(), &root)
                    .is_err()
        );
    }
}

#[tokio::test]
async fn native_collection_checks_compose_with_record_rules_and_attribute_errors() {
    use omnicaliber_core::{
        artifacts::structured::Record, execution::ExecutionError,
        rules::collection::CollectionCheck,
    };
    struct Count;
    impl CollectionCheck for Count {
        fn id(&self) -> &'static str {
            "custom/population-count"
        }
        fn check(&self, records: &[Record<'_>]) -> CheckResult {
            assert_eq!(records.len(), 2);
            CheckResult {
                target_selections: Vec::new(),
                claim_analyses: Vec::new(),
                unread: Vec::new(),
                findings: vec![],
                errors: vec![ExecutionError::from("count unavailable".to_owned())],
            }
        }
    }
    let input = Input::parse_jsonl("{\"key\":1}\n{\"key\":1}");
    let report = execution::lint_structured_with_collection(
        &input,
        &Selection::default().compile().unwrap(),
        &[rule(json!({"key":"$.key"}))],
        &[],
        &[&Count],
        None,
    )
    .await;
    assert!(!report.planned());
    let report = report.into_artifacts().remove(0);
    assert_eq!(report.findings().len(), 1);
    assert_eq!(
        report.execution_errors()[0]
            .local
            .as_ref()
            .unwrap()
            .rule_ids,
        ["custom/population-count"]
    );
}

#[tokio::test]
async fn selected_population_and_missing_records_are_explicit() {
    let input = Input::from_document(
        Document::parse_json(r#"{"include":[{"key":"a"},{"key":"b"}],"exclude":[{"key":"a"}]}"#)
            .unwrap(),
    );
    let report = run(
        &input,
        Selection {
            records: "$.include[*]".into(),
            ..Selection::default()
        },
        json!({"key":"$.key"}),
    )
    .await;
    assert!(report.execution_errors().is_empty() && report.findings().is_empty());
    for require_match in [false, true] {
        let report = run(
            &input,
            Selection {
                records: "$.absent[*]".into(),
                require_match,
                ..Selection::default()
            },
            json!({"key":"$.key"}),
        )
        .await;
        assert_eq!(report.execution_errors().len(), 1);
        assert_eq!(report.completed().len(), 0);
        assert!(report.findings().is_empty());
    }
    let report = run(
        &Input::parse_csv("key\n"),
        Selection::default(),
        json!({"key":"$.key"}),
    )
    .await;
    assert!(report.execution_errors().is_empty() && report.findings().is_empty());
    let report = run(
        &Input::from_document(Document::parse_yaml("- key: 1\n- key: 1.0\n").unwrap()),
        Selection {
            records: "$[*]".into(),
            ..Selection::default()
        },
        json!({"key":"$.key"}),
    )
    .await;
    assert!(report.execution_errors().is_empty());
    assert_eq!(report.findings().len(), 1);
}
