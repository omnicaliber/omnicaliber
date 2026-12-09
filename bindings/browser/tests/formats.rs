//! Record aliases retain parsing behavior and unsupported-format errors.
#[tokio::test]
async fn record_aliases_match_canonical_formats() -> Result<(), String> {
    let options = omnicaliber_browser::RunOptions::default();
    let config = r#"{"rules":{"omnicaliber/no-em-dash":{}},"structured":{"fields":["$.text"]}}"#;
    for (canonical, alias, source) in [
        ("json", "JSONLD", r#"{"text":"An example—aside."}"#),
        ("jsonl", "NDJSON", "{\"text\":\"An example—aside.\"}\n"),
        ("yaml", "YML", "text: An example—aside.\n"),
    ] {
        let canonical =
            omnicaliber_browser::lint_records_json(source, canonical, config, &options).await?;
        let alias = omnicaliber_browser::lint_records_json(source, alias, config, &options).await?;
        assert_eq!(
            canonical["report"]["artifacts"][0]["findings"],
            alias["report"]["artifacts"][0]["findings"]
        );
        assert_eq!(
            alias["report"]["artifacts"][0]["findings"]
                .as_array()
                .map(Vec::len),
            Some(1)
        );
    }
    assert!(
        omnicaliber_browser::lint_records_json("# Text", "markdown", config, &options)
            .await
            .is_err()
    );
    Ok(())
}

#[test]
fn extracted_claims_retain_literal_text_and_utf16_evidence() -> Result<(), String> {
    let source = "🦀 Our **brand** guarantees results. `Customers save money.`";
    let result = omnicaliber_browser::lint_extracted_json(
        source,
        r#"{"rules":{"omnicaliber/preferred-terms":{"options":{"terms":{"guarantees":"aims for"}}}}}"#,
        &omnicaliber_browser::RunOptions::default(),
    )?;
    assert_eq!(result["findings"].as_array().map(Vec::len), Some(1));
    let captures = result["overlay"]["captures"]
        .as_array()
        .ok_or("missing captures")?;
    assert_eq!(captures.len(), 1);
    let concepts = captures[0]["concepts"]
        .as_array()
        .ok_or("missing concepts")?;
    assert!(!concepts.is_empty());
    assert!(concepts.iter().all(|item| item["kind"] == "claim/Claim@1"));
    assert!(concepts.iter().any(|item| {
        item["label"]
            .as_str()
            .is_some_and(|text| text.contains("**brand**"))
    }));
    assert!(concepts.iter().any(|item| {
        item["label"]
            .as_str()
            .is_some_and(|text| text.contains("Customers save money"))
    }));
    assert_eq!(concepts[0]["utf16"][0]["start"], 0);
    assert_eq!(concepts[0]["status"], "not_requested");
    Ok(())
}
