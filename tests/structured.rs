//! Field selection, record identity, and evidence in structured inputs.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
use omnicaliber_core::rules::CheckResult;
use rules_standard::evaluation::fact_check::FactCheckPolicy;
use rules_standard::evaluation::front_matter::JsonSchema;
use rules_standard::evaluation::language::LanguagePolicy;
mod common;

use omnicaliber_core::{
    artifacts::{
        structured::{Document, Input, Selection},
        text::TextSource,
    },
    config::Config,
    rules::Rule,
};
use serde_json::json;

async fn check(
    input: &Input<'_>,
    options: serde_json::Value,
    rules: &[Rule],
) -> omnicaliber_core::execution::run_results::ArtifactReport {
    let selection: Selection = serde_json::from_value(options).unwrap();
    {
        let report = omnicaliber_core::execution::lint_structured(
            input,
            &selection.compile().unwrap(),
            rules,
            None,
        )
        .await;
        assert!(!report.planned());
        report.into_artifacts().remove(0)
    }
}

#[tokio::test]
async fn selects_assistant_text_with_exact_json_escapes_and_original_lines() {
    let source = "{\"id\":\"case-1\",\"messages\":[{\"role\":\"user\",\"content\":\"ignore—me\"},{\"role\":\"assistant\",\"content\":\"café\\u2014tea\\n\\uD83D\\uDE00\"}]}\r\n{\"id\":\"case-2\",\"messages\":[{\"role\":\"assistant\",\"content\":\"plain—text\"}]}";
    let input = Input::parse_jsonl(source);
    let result = check(&input, json!({"fields":["$.messages[?@.role == 'assistant'].content"],"record_id":"$.id","require_match":true}), &[common::rule("omnicaliber/no-em-dash", serde_json::json!({}))]).await;
    assert!(
        result.execution_errors().is_empty(),
        "{:?}",
        result.execution_errors()
    );
    assert_eq!(result.findings().len(), 2);
    assert_eq!(
        input.source_text(result.findings()[0].primary().span.clone()),
        Some("\\u2014")
    );
    assert_eq!(
        input.source_text(result.findings()[1].primary().span.clone()),
        Some("—")
    );
    for (index, finding) in result.findings().iter().enumerate() {
        let address = finding.primary().structured.as_ref().unwrap();
        assert_eq!(address.record_line, Some(index + 1));
        assert_eq!(
            input.position(finding.primary().span.start).unwrap().line,
            index + 1
        );
        assert!(!address.coarse);
    }
    let address = result.findings()[0].primary().structured.as_ref().unwrap();
    assert_eq!(address.record_id.as_deref(), Some("case-1"));
    assert_eq!(address.field_pointer, "/messages/1/content");
}

#[tokio::test]
async fn record_identity_survives_array_reordering_and_escaped_property_names() {
    let options = json!({"records":"$.examples[*]","record_id":"$.id","fields":["$['é/a~b']"]});
    let mut locations = Vec::new();
    for source in [
        r#"{"examples":[{"id":"a","é/a~b":"one—two"},{"id":"b","é/a~b":"clean"}]}"#,
        r#"{"examples":[{"id":"b","é/a~b":"clean"},{"id":"a","é/a~b":"one—two"}]}"#,
    ] {
        let input = Input::from_document(Document::parse_json(source).unwrap());
        let result = check(
            &input,
            options.clone(),
            &[common::rule(
                "omnicaliber/no-em-dash",
                serde_json::json!({}),
            )],
        )
        .await;
        assert!(result.execution_errors().is_empty());
        assert_eq!(result.findings().len(), 1);
        locations.push(result.findings()[0].primary().structured.clone().unwrap());
    }
    assert_eq!(locations[0].record_id, locations[1].record_id);
    assert_eq!(locations[0].field_pointer, "/é~1a~0b");
    assert_eq!(locations[0].field_pointer, locations[1].field_pointer);
    assert_eq!(locations[0].record_pointer, "/examples/0");
    assert_eq!(locations[1].record_pointer, "/examples/1");
}

#[tokio::test]
async fn jsonl_errors_preserve_later_schema_findings_at_absolute_offsets() {
    let input = Input::parse_jsonl("{\"name\":\"ok\"}\r\nbroken\r\n\r\n{\"name\":7}\nnull\n");
    let schema = common::rule(
        "omnicaliber/json-schema",
        serde_json::json!({"schema": (
        JsonSchema::new(&json!({"type":"object","properties":{"name":{"type":"string"}}})).unwrap()).source()}),
    );
    let result = check(&input, json!({}), &[schema]).await;
    assert_eq!(result.execution_errors().len(), 2);
    assert!(result.execution_errors()[0].contains("line 2"));
    assert!(result.execution_errors()[1].contains("line 3"));
    assert_eq!(result.findings().len(), 2);
    assert_eq!(
        input.source_text(result.findings()[0].primary().span.clone()),
        Some("7")
    );
    assert_eq!(
        result.findings()[0]
            .primary()
            .structured
            .as_ref()
            .unwrap()
            .record_line,
        Some(4)
    );
    assert_eq!(
        result.findings()[1]
            .primary()
            .structured
            .as_ref()
            .unwrap()
            .field_pointer,
        ""
    );
    assert_eq!(
        input
            .position(result.findings()[1].primary().span.start)
            .unwrap()
            .line,
        5
    );
}

#[tokio::test]
async fn rejects_ambiguous_ids_and_invalid_field_selections() {
    for (source, options, error) in [
        (
            r#"[{"id":"a"},{"id":"a"}]"#,
            json!({"records":"$[*]","record_id":"$.id"}),
            "duplicate record ID",
        ),
        (
            r#"[{"id":1}]"#,
            json!({"records":"$[*]","record_id":"$.id"}),
            "nonempty string",
        ),
        (
            "[{}]",
            json!({"records":"$[*]","record_id":"$.id"}),
            "nonempty string",
        ),
        (r#"{"a":1}"#, json!({"fields":["$.a"]}), "must be a string"),
        (
            "{}",
            json!({"fields":["$.missing"],"require_match":true}),
            "matched no values",
        ),
        (
            "{}",
            json!({"records":"$.missing","require_match":true}),
            "matched no records",
        ),
    ] {
        let input = Input::from_document(Document::parse_json(source).unwrap());
        let result = check(&input, options, &[]).await;
        assert!(
            result.execution_errors().iter().any(|e| e.contains(error)),
            "{:?}",
            result.execution_errors()
        );
    }
    let input = Input::parse_jsonl("{\"id\":\"a\"}\n{\"id\":\"a\"}");
    assert!(
        check(&input, json!({"record_id":"$.id"}), &[])
            .await
            .execution_errors()[0]
            .contains("duplicate")
    );
}

#[tokio::test]
async fn selection_errors_on_a_root_list_suggest_selecting_its_items() {
    let source = r#"[{"id":"a","text":"x"},{"id":"b","text":"y"}]"#;
    let hint = ". Its root is a list, so set structured.records to \"$[*]\" to check each item.";
    for (options, error) in [
        (
            json!({"record_id":"$.id"}),
            "record_id must select exactly one nonempty string",
        ),
        (
            json!({"fields":["$.text"],"require_match":true}),
            "field selector $.text matched no values",
        ),
    ] {
        let input = Input::from_document(Document::parse_json(source).unwrap());
        let result = check(&input, options.clone(), &[]).await;
        assert_eq!(result.execution_errors().len(), 1);
        assert_eq!(
            result.execution_errors()[0].message,
            format!("the document: {error}{hint}")
        );
        // The setting applies to every JSONL line, so a list on one line doesn't suggest it.
        let result = check(&Input::parse_jsonl(source), options, &[]).await;
        assert_eq!(
            result.execution_errors()[0].message,
            format!("record at JSONL line 1: {error}")
        );
    }
    let input = Input::from_document(Document::parse_json(source).unwrap());
    // A selector that matched reaches into the list on purpose. With `$[*]` it would
    // match nothing in the items, so the suggestion would only swap one error for another.
    let result = check(&input, json!({"fields":["$[0]"]}), &[]).await;
    assert_eq!(
        result.execution_errors()[0].message,
        "the document: selected field \"/0\" must be a string"
    );
    let options = json!({"records":"$[*]","record_id":"$.id","fields":["$.text"]});
    assert!(
        check(&input, options, &[])
            .await
            .execution_errors()
            .is_empty()
    );
}

#[tokio::test]
async fn a_field_selector_that_matches_nothing_in_a_file_is_an_error() {
    let hint = ". Its root is a list, so set structured.records to \"$[*]\" to check each item.";
    let list = r#"[{"title":"one — two"},{"name":"b"}]"#;
    let items = json!({"records":"$[*]","fields":["$.title"]});
    let cases = [
        (
            r#"{"title":"one — two"}"#,
            json!({"fields":["$..heading"]}),
            vec!["the document: field selector $..heading matched no values".to_owned()],
            0,
        ),
        (
            list,
            json!({"fields":["$.title"]}),
            vec![format!(
                "the document: field selector $.title matched no values{hint}"
            )],
            0,
        ),
        (
            list,
            json!({"records":"$[*]","fields":["$.heading"]}),
            vec!["field selector $.heading matched no values in any of the 2 records".to_owned()],
            0,
        ),
        // One record has the field, so it's optional in the other.
        (list, items.clone(), vec![], 1),
        ("[]", items, vec![], 0),
        // A selector that matches doesn't hide the ones that don't, and keeps its finding.
        (
            list,
            json!({"records":"$[*]","fields":["$.heading","$.title","$.body"]}),
            vec![
                "field selector $.heading matched no values in any of the 2 records".to_owned(),
                "field selector $.body matched no values in any of the 2 records".to_owned(),
            ],
            1,
        ),
        (
            list,
            json!({"records":"$[*]","fields":["$.title"],"require_match":true}),
            vec!["record \"/1\": field selector $.title matched no values".to_owned()],
            0,
        ),
        (
            "[]",
            json!({"records":"$[*]","fields":["$.title"],"require_match":true}),
            vec!["the document: record selector matched no records".to_owned()],
            0,
        ),
    ];
    for (source, options, errors, findings) in cases {
        let input = Input::from_document(Document::parse_json(source).unwrap());
        let rules = [common::rule("omnicaliber/no-em-dash", json!({}))];
        let result = check(&input, options.clone(), &rules).await;
        let messages: Vec<_> = result
            .execution_errors()
            .iter()
            .map(|error| error.message.clone())
            .collect();
        assert_eq!(messages, errors, "{source} {options}");
        assert_eq!(result.findings().len(), findings, "{source} {options}");
        assert_eq!(result.completed().is_empty(), !errors.is_empty());
    }
}

/// The run errors from a schema rule, which reads records but not fields.
async fn record_errors(input: &Input<'_>, records: &str, require_match: bool) -> Vec<String> {
    let rules = [common::rule(
        "omnicaliber/json-schema",
        json!({"schema":{"type":"object"}}),
    )];
    let options = json!({"records":records,"require_match":require_match});
    let result = check(input, options, &rules).await;
    assert_eq!(
        result.completed().is_empty(),
        !result.execution_errors().is_empty()
    );
    result
        .execution_errors()
        .iter()
        .map(|error| error.message.clone())
        .collect()
}

#[tokio::test]
async fn a_record_selector_fails_on_a_missing_path_but_not_an_empty_list() {
    let missing = |path: &str| Some(format!("{path} does not exist"));
    let scalar = |path: &str| Some(format!("{path} is not a list or object"));
    let root_list =
        ". Its root is a list, so set structured.records to \"$[*]\" to check each item.";
    let items = r#"{"items":[{"kind":"a"}]}"#;
    for (source, selector, reason) in [
        ("[]", "$[*]", None),
        (r#"{"items":[]}"#, "$.items[*]", None),
        (items, "$.entries[*]", missing("$.entries")),
        (items, "$.entries", missing("$.entries")),
        // An optional list has the same shape as a typo.
        ("{}", "$.items[*]", missing("$.items")),
        (
            "[]",
            "$.items[*]",
            Some(format!("$.items does not exist{root_list}")),
        ),
        // The error names the first part of the path that's missing.
        (items, "$.items[*].parts[*]", missing("$.items[*].parts")),
        (r#"{"items":[]}"#, "$.items[*].parts[*]", None),
        // A filter or slice may select nothing from a list, so its own typos pass.
        (items, "$.items[?@.kind == 'b']", None),
        (items, "$.items[?@.knid == 'a']", None),
        (items, "$.items[5:]", None),
        (items, "$.entries[?@.kind == 'a']", missing("$.entries")),
        (
            items,
            "$.items[?@.kind == 'a'].body",
            missing("$.items[?@.kind == 'a'].body"),
        ),
        // An index asks for one value, like a name.
        (items, "$.items[5]", missing("$.items[5]")),
        // One member of a union is enough.
        (r#"{"items":[]}"#, "$['items','other'][*]", None),
        (
            items,
            "$['entries','other'][*]",
            missing("$['entries','other']"),
        ),
        (items, "$.items['a',5:]", None),
        // A descendant name has to be somewhere in the file.
        (r#"{"a":{"items":[]}}"#, "$..items[*]", None),
        (
            r#"{"a":{"items":[]}}"#,
            "$..entries[*]",
            missing("$..entries"),
        ),
        // A value that isn't a list can't be an empty one. Null can.
        (r#"{"items":"a"}"#, "$.items[*]", scalar("$.items")),
        (r#"{"items":null}"#, "$.items[*]", None),
        (r#"{"items":null}"#, "$.items[0:2]", None),
        // A slice selects from lists only, so an object isn't an empty one.
        (r#"{"items":{}}"#, "$.items[*]", None),
        (
            r#"{"items":{"a":{}}}"#,
            "$.items[0:2]",
            Some("$.items is not a list".to_owned()),
        ),
        ("3", "$[*]", scalar("$")),
    ] {
        let input = Input::from_document(Document::parse_json(source).unwrap());
        let expected: Vec<_> = reason
            .into_iter()
            .map(|reason| {
                format!("record selector {selector} matched no records, because {reason}")
            })
            .collect();
        assert_eq!(
            record_errors(&input, selector, false).await,
            expected,
            "{source} {selector}"
        );
        assert_eq!(
            record_errors(&input, selector, true).await,
            ["the document: record selector matched no records"],
            "{source} {selector}"
        );
    }
    let input = Input::from_document(Document::parse_yaml("items:\n").unwrap());
    let errors = record_errors(&input, "$.items[*]", false).await;
    assert_eq!(errors, Vec::<String>::new());
    // An empty YAML file is null, so like `{}` it doesn't have the path.
    let input = Input::from_document(Document::parse_yaml("").unwrap());
    let errors = record_errors(&input, "$.items[*]", false).await;
    assert_eq!(
        errors,
        ["record selector $.items[*] matched no records, because $.items does not exist"]
    );
}

#[tokio::test]
async fn a_missing_records_path_is_judged_over_the_whole_file() {
    let missing = "record selector $.items[*] matched no records, because $.items does not exist";
    for (source, expected) in [
        ("", vec![]),
        ("{}\n{\"items\":[]}\n", vec![]),
        ("{}\n{\"items\":[{}]}\n", vec![]),
        ("{}\n{\"name\":\"a\"}\n", vec![missing]),
        // The line that has part of the path explains more than the one that has none.
        (
            "{}\n{\"items\":1}\n{}\n",
            vec![
                "record selector $.items[*] matched no records, because $.items is not a list or object",
            ],
        ),
    ] {
        let input = Input::parse_jsonl(source);
        assert_eq!(
            record_errors(&input, "$.items[*]", false).await,
            expected,
            "{source}"
        );
    }
    // The broken line could hold the list, so only the parse error is reported.
    let errors = record_errors(
        &Input::parse_jsonl("{}\n{\"items\":\n"),
        "$.items[*]",
        false,
    )
    .await;
    assert_eq!(errors.len(), 1);
    assert!(errors[0].starts_with("JSONL line 2"), "{errors:?}");

    let errors = record_errors(&Input::parse_csv("name\n"), "$.items", false).await;
    assert_eq!(errors, Vec::<String>::new());
    assert_eq!(
        record_errors(&Input::parse_csv("name\na\n"), "$.items", false).await,
        ["record selector $.items matched no records, because $.items does not exist"]
    );
}

#[tokio::test]
async fn unmatched_field_selectors_need_a_fully_read_file() {
    let rules = [common::rule("omnicaliber/no-em-dash", json!({}))];
    let options = json!({"fields":["$.title"]});
    // The broken line could hold the field, so only the parse error is reported.
    let input = Input::parse_jsonl("{\"name\":\"a\"}\n{\"title\":\n{\"name\":\"b\"}\n");
    let result = check(&input, options.clone(), &rules).await;
    assert_eq!(result.execution_errors().len(), 1);
    assert!(
        result.execution_errors()[0]
            .message
            .starts_with("JSONL line 2")
    );

    let input = Input::parse_jsonl("{\"title\":\"one — two\"}\nbroken\n");
    let result = check(&input, options.clone(), &rules).await;
    assert_eq!(result.execution_errors().len(), 1);
    assert_eq!(result.findings().len(), 1);

    let input = Input::parse_jsonl("{\"name\":\"a\"}\n{\"name\":\"b\"}\n");
    let result = check(&input, options.clone(), &rules).await;
    assert_eq!(
        result.execution_errors()[0].message,
        "field selector $.title matched no values in any of the 2 records"
    );

    for source in ["", "name\n"] {
        let input = if source.is_empty() {
            Input::parse_jsonl(source)
        } else {
            Input::parse_csv(source)
        };
        let result = check(&input, options.clone(), &rules).await;
        assert!(result.execution_errors().is_empty());
    }
    let result = check(&Input::parse_csv("name\na\n"), options, &rules).await;
    assert_eq!(
        result.execution_errors()[0].message,
        "record at CSV line 2: field selector $.title matched no values"
    );
}

#[tokio::test]
async fn an_unmatched_field_selector_leaves_schema_checks_complete() {
    let input = Input::from_document(Document::parse_json(r#"{"name":"a"}"#).unwrap());
    let rules = [
        common::rule("omnicaliber/no-em-dash", json!({})),
        common::rule(
            "omnicaliber/json-schema",
            json!({"schema":{"required":["title"]}}),
        ),
    ];
    let result = check(&input, json!({"fields":["$.title"]}), &rules).await;
    let error = &result.execution_errors()[0];
    assert_eq!(
        error.local.as_ref().unwrap().rule_ids,
        ["omnicaliber/no-em-dash"]
    );
    assert_eq!(result.findings().len(), 1);
    assert_eq!(result.completed().len(), 1);

    // Without a prose rule, nothing reads the field.
    let result = check(&input, json!({"fields":["$.title"]}), &rules[1..]).await;
    assert!(result.execution_errors().is_empty());
    assert_eq!(result.findings().len(), 1);
}

#[tokio::test]
async fn strings_are_independent_and_overlapping_selectors_do_not_duplicate_work() {
    let source = r#"{"a":"This sentence has enough words to count as repeated.","b":"This sentence has enough words to count as repeated.","c":"one—two"}"#;
    let input = Input::from_document(Document::parse_json(source).unwrap());
    let result = check(
        &input,
        json!({"fields":["$.*","$.c"]}),
        &[
            common::rule("omnicaliber/repeated-sentence", serde_json::json!({})),
            common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
            common::frequency(100.0).unwrap(),
        ],
    )
    .await;
    assert!(result.execution_errors().is_empty());
    assert_eq!(result.findings().len(), 2);
    assert!(
        result
            .findings()
            .iter()
            .all(|f| f.rule_id != "omnicaliber/repeated-sentence")
    );
    let rate = result
        .findings()
        .iter()
        .find_map(|f| f.frequency.as_ref())
        .unwrap();
    assert_eq!(rate.words, 2);
    assert!((rate.rate - 500.0).abs() < f64::EPSILON);
}

#[tokio::test]
async fn yaml_blocks_and_aliases_keep_evidence_at_their_occurrence() {
    let source = "id: a\nplain: one—two\nquoted: \"one\\u2014two\"\nblock: >-\n  one—two\n  three\nanchor: &text four—five\nalias: *text\n";
    let input = Input::from_document(Document::parse_yaml(source).unwrap());
    let result = check(
        &input,
        json!({"record_id":"$.id","fields":["$.plain","$.quoted","$.block","$.alias"]}),
        &[common::rule(
            "omnicaliber/no-em-dash",
            serde_json::json!({}),
        )],
    )
    .await;
    assert!(
        result.execution_errors().is_empty(),
        "{:?}",
        result.execution_errors()
    );
    assert_eq!(result.findings().len(), 4);
    assert_eq!(
        input.source_text(result.findings()[0].primary().span.clone()),
        Some("—")
    );
    assert!(
        !result.findings()[0]
            .primary()
            .structured
            .as_ref()
            .unwrap()
            .coarse
    );
    for finding in &result.findings()[1..] {
        assert!(finding.primary().structured.as_ref().unwrap().coarse);
    }
    assert_eq!(
        input.source_text(result.findings()[3].primary().span.clone()),
        Some("*text")
    );
}

#[tokio::test]
async fn repeated_sentence_in_a_coarse_yaml_scalar_carries_no_fix() {
    // A folded block scalar transforms its source, so its evidence is coarse: the
    // one span covers the whole scalar envelope, not the matched sentence. The
    // duplicate is still reported, but deleting that span would corrupt the YAML,
    // so no fix is emitted.
    let sentence = "These eight ordinary words make this sentence long enough.";
    let source = format!("id: a\nbody: >-\n  {sentence}\n  {sentence}\n");
    let input = Input::from_document(Document::parse_yaml(&source).unwrap());
    let result = check(
        &input,
        json!({"record_id":"$.id","fields":["$.body"]}),
        &[common::rule(
            "omnicaliber/repeated-sentence",
            serde_json::json!({}),
        )],
    )
    .await;
    assert!(
        result.execution_errors().is_empty(),
        "{:?}",
        result.execution_errors()
    );
    let findings: Vec<_> = result
        .findings()
        .iter()
        .filter(|finding| finding.rule_id == "omnicaliber/repeated-sentence")
        .collect();
    assert_eq!(findings.len(), 1);
    assert!(findings[0].primary().structured.as_ref().unwrap().coarse);
    assert!(findings[0].fix.is_none());
}

#[tokio::test]
async fn schema_applies_to_selected_records_and_missing_properties_anchor_to_parent() {
    let input = Input::from_document(
        Document::parse_json(r#"{"rows":[{"id":"one"},{"id":"two","title":"yes"}]}"#).unwrap(),
    );
    let rule = common::rule(
        "omnicaliber/json-schema",
        serde_json::json!({"schema": (JsonSchema::new(&json!({"required":["title"]})).unwrap()).source()}),
    );
    let result = check(
        &input,
        json!({"records":"$.rows[*]","record_id":"$.id"}),
        &[rule],
    )
    .await;
    assert!(result.execution_errors().is_empty());
    assert_eq!(result.findings().len(), 1);
    assert_eq!(
        input.source_text(result.findings()[0].primary().span.clone()),
        Some(r#"{"id":"one"}"#)
    );
    let location = result.findings()[0].primary().structured.as_ref().unwrap();
    assert_eq!(location.record_id.as_deref(), Some("one"));
    assert_eq!(location.field_pointer, "");
}

#[tokio::test]
async fn empty_values_and_jsonl_boundaries() {
    for source in ["", "null\n", "true\r\n", "\"a\\nb\"", "1\n[]\n{}"] {
        assert!(
            check(&Input::parse_jsonl(source), json!({}), &[])
                .await
                .execution_errors()
                .is_empty()
        );
    }
    for source in ["\n", "\u{feff}{}", "{} {}\n", "[\n1\n]\n"] {
        assert!(
            !check(&Input::parse_jsonl(source), json!({}), &[])
                .await
                .execution_errors()
                .is_empty()
        );
    }
    let input = Input::from_document(Document::parse_json(r#"{"text":""}"#).unwrap());
    let result = check(
        &input,
        json!({"fields":["$.text"],"require_match":true}),
        &[common::rule(
            "omnicaliber/no-em-dash",
            serde_json::json!({}),
        )],
    )
    .await;
    assert!(result.execution_errors().is_empty());
    assert!(result.findings().is_empty());
    assert!(
        !check(
            &input,
            json!({}),
            &[common::rule(
                "omnicaliber/no-em-dash",
                serde_json::json!({})
            )]
        )
        .await
        .execution_errors()
        .is_empty()
    );
}

#[test]
fn configuration_validates_unused_selectors() {
    let root = std::env::current_dir().unwrap();
    for value in [
        json!({"rules":{},"structured":{"fields":["$["]}}),
        json!({"rules":{},"overrides":[{"files":["*.json"],"rules":{},"structured":{"record_id":"$["}}]}),
    ] {
        assert!(
            serde_json::from_value::<Config>(value)
                .unwrap()
                .compile(common::registry(), &root)
                .is_err()
        );
    }
}

#[tokio::test]
async fn semantic_planning_counts_only_selected_fields_and_stops_on_duplicate_ids() {
    use omnicaliber_core::{
        accounting::{Account, Assumptions},
        decisions::{OpenRouter, OpenRouterConfig},
    };

    let account = Account::new(
        Assumptions::parse(include_str!("../examples/budget.json5")).unwrap(),
        true,
    )
    .unwrap();
    let provider = OpenRouter::new("planning-only", OpenRouterConfig::default())
        .unwrap()
        .with_account(account.clone())
        .unwrap();
    let selection =
        serde_json::from_value::<Selection>(json!({"fields":["$.answer"],"record_id":"$.id"}))
            .unwrap()
            .compile()
            .unwrap();
    let rules = [
        common::rule(
            "omnicaliber/ubiquitous-language-decision-model",
            serde_json::json!({"language": LanguagePolicy {
                candidate_contains: Vec::new(),
                require_match: false,
                batch_size: 1,
                context_radius: None,
                glossary: "Call a saved input a snapshot.".into(),
                threshold: 0.8,
            }}),
        ),
        common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
    ];
    let source = "{\"id\":\"a\",\"answer\":\"A snapshot—saved.\",\"prompt\":\"Ignore this sentence.\"}\n{\"id\":\"b\",\"answer\":\"Another snapshot.\"}";
    let result = omnicaliber_core::execution::lint_structured(
        &Input::parse_jsonl(source),
        &selection,
        &rules,
        Some(&provider),
    )
    .await;
    let report = result;
    assert!(report.planned());
    let report = report.into_artifacts().remove(0);
    assert!(report.execution_errors().is_empty());
    assert_eq!(report.findings().len(), 1);
    let entries = account.report().unwrap().entries;
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].context.artifact, entries[1].context.artifact);
    assert_ne!(entries[0].context.request_id, entries[1].context.request_id);
    assert_eq!(
        entries[0].context.rule_id,
        "omnicaliber/ubiquitous-language-decision-model"
    );

    let duplicate = source.replace("\"b\"", "\"a\"");
    let result = omnicaliber_core::execution::lint_structured(
        &Input::parse_jsonl(&duplicate),
        &selection,
        &rules,
        Some(&provider),
    )
    .await;
    let report = result;
    assert!(report.planned());
    let report = report.into_artifacts().remove(0);
    assert!(report.execution_errors()[0].contains("duplicate record ID"));
    assert_eq!(report.execution_errors().len(), 1);
    let context = report.execution_errors()[0].local.as_ref().unwrap();
    assert_eq!(
        context.stage,
        omnicaliber_core::execution::AnalysisStage::Selection
    );
    assert_eq!(
        context.artifact,
        omnicaliber_core::artifacts::evidence::Snapshot::new(duplicate.as_bytes())
    );
    assert_eq!(
        context.rule_ids,
        [
            "omnicaliber/ubiquitous-language-decision-model",
            "omnicaliber/no-em-dash"
        ]
    );
    assert_eq!(account.report().unwrap().entries.len(), 2);
}

#[tokio::test]
async fn overrides_replace_field_selection_and_stdin_uses_base_selection() {
    let root = std::env::current_dir().unwrap();
    let config: Config = serde_json::from_value(json!({"rules":{"omnicaliber/no-em-dash":{}},"structured":{"fields":["$.base"]},"overrides":[{"files":["*.jsonl"],"rules":{},"structured":{"fields":["$.other"]}}]})).unwrap();
    let compiled = config.compile(common::registry(), &root).unwrap();
    let input = Input::parse_jsonl(r#"{"base":"base—text","other":"other—text"}"#);
    for (path, expected) in [(None, "/base"), (Some(root.join("test.jsonl")), "/other")] {
        let result = omnicaliber_core::execution::lint_structured(
            &input,
            &compiled.structured(path.as_deref()).unwrap(),
            &[common::rule(
                "omnicaliber/no-em-dash",
                serde_json::json!({}),
            )],
            None,
        )
        .await;
        let report = result;
        assert!(!report.planned());
        let report = report.into_artifacts().remove(0);
        assert!(report.execution_errors().is_empty());
        assert_eq!(report.findings().len(), 1);
        assert_eq!(
            report.findings()[0]
                .primary()
                .structured
                .as_ref()
                .unwrap()
                .field_pointer,
            expected
        );
    }
}

#[tokio::test]
async fn selection_errors_identify_the_jsonl_record() {
    for (second, field, expected) in [
        (r#"{"id":"bad","text":3}"#, "$.text", "must be a string"),
        (r#"{"id":"bad"}"#, "$.text", "matched no values"),
    ] {
        let source = format!("{{\"id\":\"good\",\"text\":\"okay\"}}\n{second}\n");
        let input = Input::parse_jsonl(&source);
        let report = check(
            &input,
            json!({"fields":[field],"record_id":"$.id","require_match":true}),
            &[common::rule(
                "omnicaliber/no-em-dash",
                serde_json::json!({}),
            )],
        )
        .await;
        assert!(report.execution_errors()[0].contains("JSONL line 2"));
        assert!(report.execution_errors()[0].contains("ID \"bad\""));
        assert!(report.execution_errors()[0].contains(expected));
    }
}

#[tokio::test]
async fn csv_decodes_cells_preserves_strings_and_tracks_multiline_records() {
    let source = "\u{feff}id,é/a~b,empty\r\n001,\"hello, \"\"world\"\"\nnext—line\",\r\n\r\n002,plain—text,\r\n";
    let input = Input::parse_csv(source);
    let schema = common::rule(
        "omnicaliber/json-schema",
        serde_json::json!({"schema": (
        JsonSchema::new(&json!({
            "type":"object", "properties": {
                "id":{"type":"string","pattern":"^00[12]$"},
                "empty":{"const":""},
                "é/a~b":{"enum":["hello, \"world\"\nnext—line","plain—text"]}
            }
        }))
        .unwrap()).source()}),
    );
    let report = check(
        &input,
        json!({"record_id":"$.id","fields":["$['é/a~b']"]}),
        &[
            schema,
            common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
        ],
    )
    .await;
    assert!(
        report.execution_errors().is_empty(),
        "{:?}",
        report.execution_errors()
    );
    assert_eq!(report.findings().len(), 2);
    for (finding, line, id) in [
        (&report.findings()[0], 2, "001"),
        (&report.findings()[1], 5, "002"),
    ] {
        assert_eq!(finding.rule_id, "omnicaliber/no-em-dash");
        let location = finding.primary().structured.as_ref().unwrap();
        assert_eq!(location.record_line, Some(line));
        assert_eq!(location.record_id.as_deref(), Some(id));
        assert_eq!(location.field_pointer, "/é~1a~0b");
        assert!(location.coarse);
        let grounded = finding;
        assert_eq!(
            grounded.primary().evidence.precision(),
            omnicaliber_core::artifacts::evidence::Precision::Coarse
        );
        let mut output = Vec::new();
        omnicaliber_core::reporting::write_diagnostic(
            &mut output,
            "table.csv",
            grounded,
            omnicaliber_core::reporting::Detail::Evidence,
        )
        .unwrap();
        let output = String::from_utf8(output).unwrap();
        assert!(output.contains(&format!("\"record_id\":\"{id}\"")));
        assert!(output.contains("\"field_pointer\":\"/é~1a~0b\""));
        assert_eq!(
            input.position(finding.primary().span.start).unwrap().line,
            line
        );
        assert!(
            input
                .source_text(finding.primary().span.clone())
                .unwrap()
                .starts_with(id)
        );
    }
}

#[tokio::test]
async fn csv_rejects_ambiguous_headers_and_recovers_after_ragged_rows() {
    for source in ["", "\n", "a,a\nx,y\n", "a, \nx,y\n", ",b\nx,y\n"] {
        let report = check(&Input::parse_csv(source), json!({}), &[]).await;
        assert!(!report.execution_errors().is_empty(), "{source:?}");
    }
    let source = "id,text\nshort\nlong,row,extra\nok,bad—text";
    let input = Input::parse_csv(source);
    let report = check(
        &input,
        json!({"fields":["$.text"]}),
        &[common::rule(
            "omnicaliber/no-em-dash",
            serde_json::json!({}),
        )],
    )
    .await;
    assert_eq!(report.execution_errors().len(), 2);
    assert_eq!(report.findings().len(), 1);
    assert_eq!(
        report.findings()[0]
            .primary()
            .structured
            .as_ref()
            .unwrap()
            .record_line,
        Some(4)
    );
    let report = check(
        &Input::parse_csv("id,text\na,x\na,y"),
        json!({"record_id":"$.id"}),
        &[],
    )
    .await;
    assert!(report.execution_errors()[0].contains("duplicate record ID"));
}

#[tokio::test]
async fn csv_schema_findings_have_row_evidence_and_no_implicit_type_conversion() {
    let schema = common::rule(
        "omnicaliber/json-schema",
        serde_json::json!({"schema": (
        JsonSchema::new(&json!({
            "type":"object","required":["missing"],"properties":{"count":{"type":"integer"}}
        }))
        .unwrap()).source()}),
    );
    let input = Input::parse_csv("count\n42\n");
    let report = check(&input, json!({}), &[schema]).await;
    assert!(report.execution_errors().is_empty());
    assert_eq!(report.findings().len(), 2);
    for finding in report.findings() {
        assert_eq!(
            input.source_text(finding.primary().span.clone()),
            Some("42\n")
        );
        assert!(finding.primary().structured.clone().unwrap().coarse);
    }
    assert!(
        check(&Input::parse_csv("header\n"), json!({}), &[])
            .await
            .execution_errors()
            .is_empty()
    );
    assert!(
        !check(
            &input,
            json!({}),
            &[common::rule(
                "omnicaliber/no-em-dash",
                serde_json::json!({})
            )]
        )
        .await
        .execution_errors()
        .is_empty()
    );
}

#[tokio::test]
async fn csv_uses_library_quote_and_blank_line_semantics() {
    // csv intentionally tolerates an unclosed quoted field; this API does not
    // promise RFC 4180 syntax validation on top of the library's parser.
    let input = Input::parse_csv("text\n\n\"hello—world");
    let report = check(
        &input,
        json!({"fields":["$.text"]}),
        &[common::rule(
            "omnicaliber/no-em-dash",
            serde_json::json!({}),
        )],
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
            .record_line,
        Some(3)
    );
}

#[tokio::test]
async fn csv_selected_fields_follow_header_order() {
    let input = Input::parse_csv("z,a\nfirst—text,second—text");
    let report = check(
        &input,
        json!({"fields":["$.*"]}),
        &[common::rule(
            "omnicaliber/no-em-dash",
            serde_json::json!({}),
        )],
    )
    .await;
    assert!(report.execution_errors().is_empty());
    let fields: Vec<_> = report
        .findings()
        .iter()
        .map(|finding| {
            finding
                .primary()
                .structured
                .as_ref()
                .unwrap()
                .field_pointer
                .as_str()
        })
        .collect();
    assert_eq!(fields, ["/z", "/a"]);
}

#[tokio::test]
async fn csv_coarse_evidence_retains_whole_single_column_rows() {
    for row in ["hello—world", "hello—world\n", "\"hello—world\n\n"] {
        let source = format!("text\n{row}");
        let input = Input::parse_csv(&source);
        let report = check(
            &input,
            json!({"fields":["$.text"]}),
            &[common::rule(
                "omnicaliber/no-em-dash",
                serde_json::json!({}),
            )],
        )
        .await;
        assert!(report.execution_errors().is_empty());
        assert_eq!(report.findings().len(), 1);
        let finding = &report.findings()[0];
        assert_eq!(input.source_text(finding.primary().span.clone()), Some(row));
        assert!(finding.primary().structured.as_ref().unwrap().coarse);
    }
}

#[tokio::test]
async fn execution_retains_partial_failures_and_grounded_evidence() {
    use omnicaliber_core::execution::{AnalysisStage, lint_structured};

    let source = "invalid\n{\"id\":\"a\",\"text\":\"one\\u2014two\"}\n";
    let input = Input::parse_jsonl(source);
    let selection = serde_json::from_value::<Selection>(json!({
        "fields":["$.text"], "record_id":"$.id"
    }))
    .unwrap()
    .compile()
    .unwrap();
    let rules = [
        common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
        common::rule("omnicaliber/unslop-decision-model", serde_json::json!({})),
    ];
    let report = lint_structured(&input, &selection, &rules, None).await;
    assert!(!report.planned());
    let report = report.into_artifacts().remove(0);
    assert_eq!(report.findings().len(), 1);
    assert_eq!(report.execution_errors().len(), 2);
    let parsing = report.execution_errors()[0].local.as_ref().unwrap();
    assert_eq!(parsing.stage, AnalysisStage::Parsing);
    assert_eq!(
        parsing.artifact,
        omnicaliber_core::artifacts::evidence::Snapshot::new(source.as_bytes())
    );
    assert_eq!(
        parsing.rule_ids,
        [
            "omnicaliber/no-em-dash",
            "omnicaliber/unslop-decision-model"
        ]
    );
    assert_eq!(
        report.execution_errors()[1].local.as_ref().unwrap().stage,
        AnalysisStage::Evaluation
    );
    assert_eq!(
        report.execution_errors()[1]
            .local
            .as_ref()
            .unwrap()
            .rule_ids,
        ["omnicaliber/unslop-decision-model"]
    );
    assert!(
        report
            .execution_errors()
            .iter()
            .all(|error| error.context.is_none() && error.origin.is_none())
    );
    let grounded = report;
    assert_eq!(
        grounded.findings()[0]
            .primary()
            .structured
            .as_ref()
            .unwrap()
            .record_id
            .as_deref(),
        Some("a")
    );
}

#[tokio::test]
async fn empty_structured_plan_remains_planned() {
    use omnicaliber_core::{
        accounting::{Account, Assumptions},
        decisions::{OpenRouter, OpenRouterConfig},
        execution::lint_structured,
    };
    let account = Account::new(
        Assumptions::parse(include_str!("../examples/budget.json5")).unwrap(),
        true,
    )
    .unwrap();
    let provider = OpenRouter::new("planning-only", OpenRouterConfig::default())
        .unwrap()
        .with_account(account.clone())
        .unwrap();
    let selection = serde_json::from_value::<Selection>(json!({"fields":["$.text"]}))
        .unwrap()
        .compile()
        .unwrap();
    for (source, errors) in [
        ("", 0),
        ("{\"text\":\"\"}", 0),
        // The plan reports a selector that matches nothing before any paid request.
        ("{\"other\":\"ignored\"}", 1),
    ] {
        let input = Input::parse_jsonl(source);
        let outcome = lint_structured(
            &input,
            &selection,
            &[common::rule(
                "omnicaliber/unslop-decision-model",
                serde_json::json!({}),
            )],
            Some(&provider),
        )
        .await;
        let report = outcome;
        assert!(report.planned());
        let report = report.into_artifacts().remove(0);
        assert!(report.findings().is_empty());
        assert_eq!(report.execution_errors().len(), errors);
    }
    assert!(account.report().unwrap().entries.is_empty());
}

#[test]
fn composition_preserves_empty_plans_and_independent_failures() {
    use omnicaliber_core::execution::{
        capture,
        run_results::{Completion, Gate},
    };
    for planned_first in [true, false] {
        let planned = capture::checks("", &[], CheckResult::default(), true);
        let evaluated = capture::checks(
            "",
            &[],
            CheckResult {
                errors: vec!["independent failure".into()],
                ..CheckResult::default()
            },
            false,
        );
        let combined = if planned_first {
            planned.merge(evaluated)
        } else {
            evaluated.merge(planned)
        };
        assert!(combined.planned());
        assert_eq!(combined.completion(), Completion::Partial);
        assert_eq!(combined.gate(), Gate::Error);
        assert_eq!(
            combined
                .artifacts()
                .iter()
                .map(|artifact| artifact.execution_errors().len())
                .sum::<usize>(),
            1
        );
    }
}

#[tokio::test]
async fn claim_captures_retain_selected_field_scope_even_when_empty() {
    use omnicaliber_core::{
        accounting::{Account, Assumptions},
        decisions::{OpenRouter, OpenRouterConfig},
    };
    let provider = OpenRouter::new("planning-only", OpenRouterConfig::default())
        .unwrap()
        .with_account(
            Account::new(
                Assumptions::parse(include_str!("../examples/budget.json5")).unwrap(),
                true,
            )
            .unwrap(),
        )
        .unwrap();
    let input = Input::parse_jsonl(r#"{"id":"one","a":"A fact.","b":""}"#);
    let selection: Selection =
        serde_json::from_value(json!({"fields":["$.a", "$.b"],"record_id":"$.id"})).unwrap();
    let outcome = omnicaliber_core::execution::lint_structured(
        &input,
        &selection.compile().unwrap(),
        &[common::rule(
            "omnicaliber/fact-check",
            serde_json::json!({"fact_check": FactCheckPolicy::default()}),
        )],
        Some(&provider),
    )
    .await;
    let report = outcome;
    assert!(report.planned());
    let report = report.into_artifacts().remove(0);
    assert!(
        report.execution_errors().is_empty(),
        "{:?}",
        report.execution_errors()
    );
    assert_eq!(report.claim_analyses().len(), 2);
    let captures = &report.claim_analyses();
    assert_eq!(captures[0].structured.as_ref().unwrap().field_pointer, "/a");
    assert_eq!(captures[1].structured.as_ref().unwrap().field_pointer, "/b");
    assert_eq!(
        captures[1]
            .structured
            .as_ref()
            .unwrap()
            .record_id
            .as_deref(),
        Some("one")
    );
    assert_eq!(captures[0].overlay.claims().count(), 1);
    assert_eq!(captures[1].overlay.claims().count(), 0);
}

#[tokio::test]
async fn claim_capture_preserves_coarse_csv_evidence() {
    use omnicaliber_core::{
        accounting::{Account, Assumptions},
        decisions::{OpenRouter, OpenRouterConfig},
    };
    let provider = OpenRouter::new("planning-only", OpenRouterConfig::default())
        .unwrap()
        .with_account(
            Account::new(
                Assumptions::parse(include_str!("../examples/budget.json5")).unwrap(),
                true,
            )
            .unwrap(),
        )
        .unwrap();
    let input = Input::parse_csv("text\nA fact.\n");
    let selection: Selection = serde_json::from_value(json!({"fields":["$.text"]})).unwrap();
    let outcome = omnicaliber_core::execution::lint_structured(
        &input,
        &selection.compile().unwrap(),
        &[common::rule(
            "omnicaliber/fact-check",
            serde_json::json!({"fact_check": FactCheckPolicy::default()}),
        )],
        Some(&provider),
    )
    .await;
    let report = outcome;
    assert!(report.planned());
    let report = report.into_artifacts().remove(0);
    let analysis = &report.claim_analyses()[0];
    assert!(analysis.structured.as_ref().unwrap().coarse);
    let evidence =
        serde_json::to_value(analysis.evaluations[0].evidence[0].as_ref().unwrap()).unwrap();
    assert_eq!(evidence["precision"], "Coarse");
}

#[test]
fn a_second_yaml_document_is_located() {
    let Err(error) = Document::parse_yaml("a: 1\n---\nb: 2\n") else {
        panic!("two documents were accepted");
    };
    assert_eq!(
        error,
        "invalid YAML at line 3, column 1: expected a single YAML document"
    );
}

#[tokio::test]
async fn yaml_comments_suppress_fields_but_block_scalar_text_does_not() {
    for directive in [
        "omnicaliber-disable-next-line",
        "<!-- omnicaliber-disable-next-line -->",
    ] {
        let source = format!(
            "# {directive}\na: one—two\nb: |\n  # omnicaliber-disable\nitems:\n  - |\n    # {directive}\nc: three—four\n"
        );
        let input = Input::from_document(Document::parse_yaml(&source).unwrap());
        let result = check(
            &input,
            json!({"fields":["$.a", "$.c"]}),
            &[common::rule("omnicaliber/no-em-dash", json!({}))],
        )
        .await;
        assert!(result.failures().is_empty(), "{:?}", result.failures());
        assert_eq!(result.findings().len(), 1);
        assert_eq!(
            result.findings()[0].primary().span.start,
            source.rfind('—').unwrap()
        );
    }
}

#[tokio::test]
async fn a_yaml_directive_mistake_is_reported_once_across_fields() {
    let source = "# omnicaliber-enabel\na: one—two\nb: three—four\n";
    let input = Input::from_document(Document::parse_yaml(source).unwrap());
    let result = check(
        &input,
        json!({"fields":["$.a", "$.b"]}),
        &[common::rule("omnicaliber/no-em-dash", json!({}))],
    )
    .await;
    assert_eq!(result.failures().len(), 1);
    assert_eq!(result.findings().len(), 2);
}
