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
    assert_ne!(concepts.len(), 0);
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

/// Markdown would read the indented line as code and the comment as a directive.
#[tokio::test]
async fn text_files_are_read_as_plain_text() -> Result<(), String> {
    let source = "<!-- omnicaliber-disable omnicaliber/no-em-dash -->\nOne \u{2014} two.\n\n    Three \u{2014} four.\n";
    let config = r#"{"rules":{"omnicaliber/no-em-dash":{}}}"#;
    let options = omnicaliber_browser::RunOptions {
        path: Some("notes.txt".into()),
        ..omnicaliber_browser::RunOptions::default()
    };
    let cancel = omnicaliber_core::cancellation::Cancellation::default();
    let parsed = serde_json::from_str(config).map_err(|error| error.to_string())?;
    let local =
        omnicaliber_browser::lint_local_json(source, parsed, &options, None, &cancel).await?;
    for result in [
        omnicaliber_browser::lint_json(source, config, &options)?,
        local,
    ] {
        let lines: Vec<_> = result["findings"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|finding| finding["line"].as_u64())
            .collect();
        assert_eq!(lines, [Some(2), Some(4)], "{result}");
    }
    Ok(())
}
