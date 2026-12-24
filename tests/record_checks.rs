//! Exact conversions, cross-format comparisons, and code-written record rules.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
use omnicaliber_core::rules::CheckResult;
mod common;
use omnicaliber_core::{
    artifacts::{
        structured::{Date, Decimal, Document, FieldSelector, Input, Record, Selection},
        text::TextSource,
    },
    config::Config,
    execution::{self, AnalysisStage, RelatedLocation},
    rules::{
        Rule,
        record::{RecordCheck, finding},
    },
};
use serde_json::{Value, json};

fn configured(id: &str, patch: Value) -> Rule {
    let Value::Object(patch) = patch else {
        panic!("expected bounds object")
    };
    let mut bounds = json!({"lower":"$.lower", "upper":"$.upper"});
    bounds.as_object_mut().unwrap().extend(patch);
    let config: Config =
        serde_json::from_value(json!({"rules":{id:{"options":{"bounds":bounds}}}})).unwrap();
    config.select(common::registry(), &[]).unwrap().remove(0)
}

#[tokio::test]
async fn record_checks_compose_with_preferred_terms_without_csv_edits() {
    let config: Config = serde_json::from_value(json!({
        "structured":{"fields":["$.text"]},
        "rules":{
            "omnicaliber/numeric-bound":{ "options": { "bounds":{"lower":"$.lower","upper":"$.upper","numeric_strings":true} } },
            "omnicaliber/preferred-terms":{ "options": {"terms":{"utilize":"use"} } }
        }
    }))
    .unwrap();
    let input = Input::parse_csv("text,lower,upper\nutilize,2,1\n");
    let report = execution::lint_structured(
        &input,
        &config.structured.compile().unwrap(),
        &config.select(common::registry(), &[]).unwrap(),
        None,
    )
    .await;
    assert!(!report.planned());
    let report = report.into_artifacts().remove(0);
    assert!(
        report.execution_errors().is_empty(),
        "{:?}",
        report.execution_errors()
    );
    assert_eq!(report.findings().len(), 2);
    for id in ["omnicaliber/numeric-bound", "omnicaliber/preferred-terms"] {
        assert!(
            report
                .findings()
                .iter()
                .any(|finding| finding.rule_id == id)
        );
    }
    assert!(
        report.findings().iter().all(|finding| finding.fix.is_none()
            && finding.primary().structured.as_ref().unwrap().coarse)
    );
}
async fn check(
    input: &Input<'_>,
    rule: Rule,
) -> omnicaliber_core::execution::run_results::ArtifactReport {
    let outcome = execution::lint_structured(
        input,
        &Selection::default().compile().unwrap(),
        &[rule],
        None,
    )
    .await;
    assert!(!outcome.planned());
    outcome.into_artifacts().remove(0)
}

#[test]
fn decimals_compare_exactly_without_expanding_exponents() {
    for (low, high) in [
        ("-10", "-2"),
        ("-0.01", "0"),
        ("0", "1e-10000"),
        ("9e9999", "1e10000"),
        ("9007199254740992.00000001", "9007199254740992.00000002"),
        ("18446744073709551615", "18446744073709551616"),
    ] {
        assert!(
            low.parse::<Decimal>().unwrap() < high.parse::<Decimal>().unwrap(),
            "{low} < {high}"
        );
    }
    for (left, right) in [("-0", "0.000"), ("1e2", "100.00"), ("-0.00100", "-1e-3")] {
        assert_eq!(left.parse::<Decimal>(), right.parse::<Decimal>());
    }
    for invalid in [
        "", " ", " 1", "+1", "01", "1.", ".1", "NaN", "inf", "1e", "1e+", "1e10001", "1e-10001",
        "1e1e1", "--1",
    ] {
        assert!(invalid.parse::<Decimal>().is_err(), "{invalid}");
    }
    assert!("1".repeat(4097).parse::<Decimal>().is_err());
}

#[test]
fn dates_validate_calendar_without_guessing_formats() {
    for valid in ["0001-01-01", "2000-02-29", "2024-02-29", "9999-12-31"] {
        assert!(valid.parse::<Date>().is_ok(), "{valid}");
    }
    for invalid in [
        "0000-01-01",
        "10000-01-01",
        "1900-02-29",
        "2023-02-29",
        "2024-04-31",
        "2024-00-01",
        "2024-13-01",
        "2024-01-00",
        "2024-1-01",
        "10-20",
        "2024-01-01T00:00:00Z",
        " 2024-01-01",
        "2024-01-01 ",
        "2024-01-01\n",
        "20240101",
        "2024-W01-1",
        "２０２４-01-01",
        "",
        "🦀2024",
    ] {
        assert!(invalid.parse::<Date>().is_err(), "{invalid}");
    }
    assert!("2024-02-29".parse::<Date>().unwrap() < "2024-03-01".parse().unwrap());
}

#[tokio::test]
async fn equivalent_values_have_equivalent_outcomes_across_adapters() {
    for (lower, upper, fails) in [
        ("-2.5", "0", false),
        ("2", "2", false),
        ("9007199254740993.0", "9007199254740992.0", true),
        ("-0.01", "-0.1", true),
    ] {
        let json_source = format!(r#"{{"lower":{lower},"upper":{upper}}}"#);
        let yaml_source = format!("lower: {lower}\nupper: {upper}\n");
        let csv_source = format!("lower,upper\n{lower},{upper}\n");
        let inputs = [
            Input::from_document(Document::parse_json(&json_source).unwrap()),
            Input::from_document(Document::parse_yaml(&yaml_source).unwrap()),
            Input::parse_jsonl(&json_source),
            Input::parse_csv(&csv_source),
        ];
        for (index, input) in inputs.iter().enumerate() {
            let report = check(
                input,
                configured("omnicaliber/numeric-bound", json!({"numeric_strings":true})),
            )
            .await;
            assert!(
                report.execution_errors().is_empty(),
                "format {index}: {:?}",
                report.execution_errors()
            );
            assert_eq!(
                report.findings().len(),
                usize::from(fails),
                "format {index}"
            );
            if let Some(finding) = report.findings().first() {
                let primary = finding.primary().structured.as_ref().unwrap();
                assert_eq!(primary.field_pointer, "/lower");
                let RelatedLocation::Structured { address, span } = &finding.related[0] else {
                    panic!("missing operand address")
                };
                assert_eq!(address.field_pointer, "/upper");
                assert_eq!(address.coarse, index == 3);
                if index == 3 {
                    assert_eq!(finding.primary().span, *span);
                } else {
                    assert_eq!(
                        input.source_text(finding.primary().span.clone()),
                        Some(lower)
                    );
                }
                let encoded = serde_json::to_value(finding.fragments()).unwrap();
                assert!(encoded.to_string().contains("/upper"));
            }
        }
    }
}

#[tokio::test]
async fn date_intervals_and_exclusive_boundaries_work_in_every_format() {
    for (lower, upper, fails) in [
        ("2024-02-29", "2024-03-01", false),
        ("2024-03-01", "2024-02-29", true),
        ("2024-02-29", "2024-02-29", true),
    ] {
        let json_source = json!({"lower":lower,"upper":upper}).to_string();
        let yaml_source = format!("lower: {lower}\nupper: {upper}\n");
        let csv_source = format!("lower,upper\n{lower},{upper}\n");
        for input in [
            Input::from_document(Document::parse_json(&json_source).unwrap()),
            Input::from_document(Document::parse_yaml(&yaml_source).unwrap()),
            Input::parse_jsonl(&json_source),
            Input::parse_csv(&csv_source),
        ] {
            let report = check(
                &input,
                configured("omnicaliber/date-interval", json!({"allow_equal":false})),
            )
            .await;
            assert!(
                report.execution_errors().is_empty(),
                "{:?}",
                report.execution_errors()
            );
            assert_eq!(report.findings().len(), usize::from(fails));
        }
    }
    let input = Input::parse_jsonl(r#"{"lower":0,"upper":0}"#);
    assert_eq!(
        check(
            &input,
            configured("omnicaliber/numeric-bound", json!({"allow_equal":false}))
        )
        .await
        .findings()
        .len(),
        1
    );
}

#[tokio::test]
async fn absence_policies_do_not_hide_invalid_present_values() {
    for missing in ["error", "skip"] {
        for null_policy in ["error", "skip"] {
            for (source, errors) in [
                (r#"{"upper":1}"#, usize::from(missing == "error")),
                (
                    r#"{"lower":null,"upper":1}"#,
                    usize::from(null_policy == "error"),
                ),
                (r#"{"lower":0,"upper":1}"#, 0),
                (r#"{"lower":false,"upper":1}"#, 1),
                (r#"{"lower":"","upper":1}"#, 1),
                (r#"{"upper":"garbage"}"#, 1),
            ] {
                let report = check(
                    &Input::parse_jsonl(source),
                    configured(
                        "omnicaliber/numeric-bound",
                        json!({"missing":missing,"null":null_policy,"numeric_strings":true}),
                    ),
                )
                .await;
                assert_eq!(
                    report.execution_errors().len(),
                    errors,
                    "{source}, {missing}, {null_policy}"
                );
                assert!(report.findings().is_empty());
            }
        }
    }
    for (source, patch) in [
        (
            r#"{"lower":[1,2],"upper":3}"#,
            json!({"lower":"$.lower[*]"}),
        ),
        (r#"{"lower":{},"upper":3}"#, json!({})),
        (r#"{"lower":"1","upper":3}"#, json!({})),
    ] {
        let report = check(
            &Input::parse_jsonl(source),
            configured("omnicaliber/numeric-bound", patch),
        )
        .await;
        assert_eq!(report.execution_errors().len(), 1);
        assert_eq!(
            report.execution_errors()[0].local.as_ref().unwrap().stage,
            AnalysisStage::Evaluation
        );
    }
}

#[tokio::test]
async fn unusable_operands_name_the_record_and_suggest_list_items() {
    let hint = ". Its root is a list, so set structured.records to \"$[*]\" to check each item.";
    for (id, valid, wrong, expected) in [
        (
            "omnicaliber/numeric-bound",
            json!(1),
            json!(true),
            "expected a number (numeric strings require explicit conversion)",
        ),
        (
            "omnicaliber/date-interval",
            json!("2024-01-01"),
            json!(1),
            "expected a date string",
        ),
    ] {
        for (item, problem) in [
            (json!({"upper":valid}), ": $.lower is missing".to_owned()),
            (
                json!({"lower":null,"upper":valid}),
                ": $.lower is null".to_owned(),
            ),
            (
                json!({"lower":wrong,"upper":valid}),
                format!(": $.lower: {expected}"),
            ),
        ] {
            let source = json!([{"lower":valid,"upper":valid}, item]).to_string();
            let input = Input::from_document(Document::parse_json(&source).unwrap());
            let selection = Selection {
                records: "$[*]".into(),
                ..Selection::default()
            };
            let report = execution::lint_structured(
                &input,
                &selection.compile().unwrap(),
                &[configured(id, json!({}))],
                None,
            )
            .await
            .into_artifacts()
            .remove(0);
            let messages: Vec<_> = report
                .execution_errors()
                .iter()
                .map(|error| error.message.as_str())
                .collect();
            assert_eq!(messages, [format!("record \"/1\"{problem}")]);
        }
        let input = Input::from_document(Document::parse_yaml("- lower: 1\n").unwrap());
        for (patch, problem) in [
            (json!({}), ": $.lower is missing"),
            (json!({"lower":"$[0]"}), ": $[0] selected a collection"),
        ] {
            let report = check(&input, configured(id, patch)).await;
            assert_eq!(report.execution_errors().len(), 1);
            assert_eq!(
                report.execution_errors()[0].message,
                format!("the document{problem}{hint}")
            );
        }
    }
}

#[tokio::test]
async fn findings_for_another_rule_fail_with_the_record_named() {
    struct Foreign(FieldSelector);
    impl RecordCheck for Foreign {
        fn id(&self) -> &'static str {
            "custom/foreign"
        }
        fn check(&self, record: &Record<'_>) -> CheckResult {
            let cell = self.0.select(record).unwrap().unwrap();
            CheckResult {
                findings: vec![finding(
                    omnicaliber_core::rule_id::RuleId::from_static("custom/other"),
                    "wrong rule",
                    &cell,
                    &[],
                )],
                ..CheckResult::default()
            }
        }
    }
    let report = execution::lint_structured_with(
        &Input::parse_jsonl("{\"a\":1}\n"),
        &Selection::default().compile().unwrap(),
        &[],
        &[&Foreign(FieldSelector::new("$.a").unwrap())],
        None,
    )
    .await
    .into_artifacts()
    .remove(0);
    assert!(report.findings().is_empty());
    assert_eq!(report.execution_errors().len(), 1);
    assert_eq!(
        report.execution_errors()[0].message,
        "record at JSONL line 1: evaluator emitted a finding for another rule: custom/other"
    );
}

#[tokio::test]
async fn unsupported_yaml_numeric_spelling_is_incomplete_not_rounded() {
    let input = Input::from_document(
        Document::parse_yaml(
            "anchor: &number 9007199254740993.0\nlower: 9007199254740993.0\nupper: *number\n",
        )
        .unwrap(),
    );
    let report = check(&input, configured("omnicaliber/numeric-bound", json!({}))).await;
    assert_eq!(report.execution_errors().len(), 1);
    assert!(report.findings().is_empty());
}

#[tokio::test]
async fn grounding_preserves_each_operands_precision() {
    let input = Input::from_document(Document::parse_yaml("lower: '2'\nupper: 1\n").unwrap());
    let report = check(
        &input,
        configured("omnicaliber/numeric-bound", json!({"numeric_strings":true})),
    )
    .await;
    assert!(report.execution_errors().is_empty());
    let evidence = serde_json::to_value(report.findings()[0].fragments()).unwrap();
    assert_eq!(evidence[0]["evidence"]["precision"], "Coarse");
    assert_eq!(evidence[1]["evidence"]["precision"], "Exact");
}

struct CodeRule {
    lower: FieldSelector,
    upper: FieldSelector,
}
impl RecordCheck for CodeRule {
    fn id(&self) -> &'static str {
        "custom/equal"
    }
    fn check(&self, record: &Record<'_>) -> CheckResult {
        let mut report = CheckResult::default();
        report.evaluate("bounds", |report| {
            let lower = self.lower.select(record)?.ok_or("missing lower")?;
            let upper = self.upper.select(record)?.ok_or("missing upper")?;
            if lower.decimal(true)? == upper.decimal(true)? {
                report.findings.push(finding(
                    omnicaliber_core::rule_id::RuleId::new(self.id())?,
                    "values must differ",
                    &lower,
                    &[&upper],
                ));
            }
            Ok(())
        });
        report
    }
}

#[tokio::test]
async fn code_rules_keep_record_identity_after_skips_and_errors() {
    let input = Input::parse_jsonl(
        "{\"id\":\"pass\",\"lower\":1,\"upper\":2}\ninvalid\n{\"id\":\"error\",\"lower\":null,\"upper\":3}\n{\"id\":\"fail\",\"lower\":2,\"upper\":2}\n",
    );
    let rule = CodeRule {
        lower: FieldSelector::new("$.lower").unwrap(),
        upper: FieldSelector::new("$.upper").unwrap(),
    };
    let selection = Selection {
        record_id: Some("$.id".into()),
        ..Selection::default()
    }
    .compile()
    .unwrap();
    let report = execution::lint_structured_with(&input, &selection, &[], &[&rule], None).await;
    assert!(!report.planned());
    let report = report.into_artifacts().remove(0);
    assert_eq!(report.execution_errors().len(), 2);
    assert_eq!(
        report.execution_errors()[1].message,
        "record (ID \"error\") at JSONL line 3: bounds: expected a number (numeric strings require explicit conversion)"
    );
    assert!(
        report
            .execution_errors()
            .iter()
            .all(|e| e.local.as_ref().unwrap().rule_ids == ["custom/equal"])
    );
    assert_eq!(report.findings().len(), 1);
    let address = report.findings()[0].primary().structured.as_ref().unwrap();
    assert_eq!(address.record_id.as_deref(), Some("fail"));
    assert_eq!(address.record_line, Some(4));
}

#[test]
fn configuration_validates_disabled_rules_and_describes_effective_bounds() {
    let id = "omnicaliber/numeric-bound";
    let disabled: Config = serde_json::from_value(json!({"rules":{id:{"enabled":false}}})).unwrap();
    assert!(
        disabled
            .select(common::opt_in_registry(), &[])
            .unwrap()
            .is_empty()
    );

    for options in [
        json!({}),
        json!({"bounds":{"lower":"[","upper":"$.upper"}}),
        json!({"bounds":{"lower":"$.lower","upper":"$.upper","missing":"pass"}}),
    ] {
        let config: Config = serde_json::from_value(json!({
            "rules": {id: {"enabled": false, "options": options}}
        }))
        .unwrap();
        assert!(config.select(common::registry(), &[]).is_err(), "{options}");
    }
    let rule = configured(id, json!({"numeric_strings":true,"allow_equal":false}));
    let params = serde_json::to_value(rule.options().clone()).unwrap();
    assert_eq!(params["bounds"]["allow_equal"], false);
    assert_eq!(params["bounds"]["numeric_strings"], true);
}

#[test]
fn overrides_replace_bounds_and_compile_unmatched_selectors() {
    let root = std::env::current_dir().unwrap();
    let base = json!({"rules":{"omnicaliber/numeric-bound":{ "options": { "bounds":{"lower":"$.lower","upper":"$.upper"} } }},"overrides":[{"files":["special.json"],"rules":{"omnicaliber/numeric-bound":{ "options": { "bounds":{"lower":"$.a","upper":"$.b","allow_equal":false} } }}}]});
    let config: Config = serde_json::from_value(base.clone()).unwrap();
    let scoped = config.compile(common::opt_in_registry(), &root).unwrap();
    let rules = scoped
        .select(Some(&root.join("special.json")), &[])
        .unwrap();
    let params = serde_json::to_value(rules.builtin[0].options().clone()).unwrap();
    assert_eq!(params["bounds"]["lower"], "$.a");
    assert_eq!(params["bounds"]["allow_equal"], false);
    let mut invalid = base;
    invalid["overrides"][0]["rules"]["omnicaliber/numeric-bound"]["options"]["bounds"]["lower"] =
        json!("[");
    assert!(
        serde_json::from_value::<Config>(invalid)
            .unwrap()
            .compile(common::opt_in_registry(), &root)
            .is_err()
    );
}

#[tokio::test]
async fn selectors_deduplicate_nodes_and_escape_field_addresses() {
    let input = Input::parse_jsonl(r#"{"a/b":2,"~x":1}"#);
    let report = check(
        &input,
        configured(
            "omnicaliber/numeric-bound",
            json!({"lower":"$['a/b','a/b']","upper":"$['~x']"}),
        ),
    )
    .await;
    assert!(report.execution_errors().is_empty());
    assert_eq!(report.findings().len(), 1);
    assert_eq!(
        report.findings()[0]
            .primary()
            .structured
            .as_ref()
            .unwrap()
            .field_pointer,
        "/a~1b"
    );
    let RelatedLocation::Structured { address, .. } = &report.findings()[0].related[0] else {
        panic!("missing address")
    };
    assert_eq!(address.field_pointer, "/~0x");
}

#[test]
fn shared_scalar_comparison_cases_for_all_native_bindings() {
    use omnicaliber_core::artifacts::structured::{compare_dates, compare_decimal};
    let cases: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/scalar-comparisons.json")).unwrap();
    for case in cases["valid"].as_array().unwrap() {
        let compare = if case["kind"] == "decimal" {
            compare_decimal
        } else {
            compare_dates
        };
        assert_eq!(
            compare(
                case["left"].as_str().unwrap(),
                case["right"].as_str().unwrap()
            )
            .unwrap() as i64,
            case["ordering"].as_i64().unwrap(),
            "{case}"
        );
    }
    for case in cases["invalid"].as_array().unwrap() {
        let compare = if case["kind"] == "decimal" {
            compare_decimal
        } else {
            compare_dates
        };
        let valid = if case["kind"] == "decimal" {
            "1"
        } else {
            "2027-01-15"
        };
        let invalid = case["value"].as_str().unwrap();
        assert!(compare(invalid, valid).is_err(), "{case}");
        assert!(compare(valid, invalid).is_err(), "{case}");
    }
    assert!(compare_decimal(&"1".repeat(4097), "1").is_err());
}

#[tokio::test]
async fn malformed_callback_identity_preserves_valid_sibling_findings() {
    struct Invalid(&'static str);
    impl RecordCheck for Invalid {
        fn id(&self) -> &'static str {
            self.0
        }
        fn check(&self, _: &Record<'_>) -> CheckResult {
            panic!("invalid callback must not execute")
        }
    }
    let valid = CodeRule {
        lower: FieldSelector::new("$.lower").unwrap(),
        upper: FieldSelector::new("$.upper").unwrap(),
    };
    let input = Input::parse_jsonl("{\"lower\":2,\"upper\":2}\n");
    for id in ["unqualified", "omnicaliber/no-em-dash"] {
        let report = execution::lint_structured_with(
            &input,
            &Selection::default().compile().unwrap(),
            &[],
            &[&Invalid(id), &valid],
            None,
        )
        .await;
        assert_ne!(
            report.completion(),
            execution::run_results::Completion::Complete
        );
        let artifact = &report.artifacts()[0];
        assert_eq!(artifact.findings().len(), 1);
        assert_eq!(artifact.findings()[0].rule_id, "custom/equal");
        if id.contains('/') {
            // A reserved but well-formed identity is the rule's own failure.
            assert!(
                artifact
                    .failures()
                    .iter()
                    .any(|failure| failure.rule_id().is_some_and(|rule| *rule == id))
            );
        } else {
            // A malformed identity cannot be a rule: selection reports it by name.
            assert!(artifact.failures().iter().any(|failure| {
                failure.subject == execution::run_results::FailureSubject::Selection
                    && failure.message.contains(id)
            }));
            assert!(!artifact.selected().iter().any(|selected| *selected == id));
        }
    }
}
