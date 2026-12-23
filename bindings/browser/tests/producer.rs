//! Attribution is consistent across browser text entry points.
#[test]
fn browser_findings_identify_the_binding() -> Result<(), String> {
    let source = "An example—aside.";
    for report in [
        omnicaliber_browser::lint_json(
            source,
            r#"{"rules":{"omnicaliber/no-em-dash":{}}}"#,
            &omnicaliber_browser::RunOptions::default(),
        )?,
        omnicaliber_browser::lint_extracted_json(
            source,
            r#"{"rules":{"omnicaliber/no-em-dash":{}}}"#,
            &omnicaliber_browser::RunOptions::default(),
        )?,
    ] {
        assert_eq!(report["findings"][0]["producer"]["runner"], "browser");
        assert_eq!(
            report["report"]["artifacts"][0]["findings"][0]["producer"],
            report["findings"][0]["producer"]
        );
    }
    Ok(())
}

#[test]
fn extracted_text_uses_selected_options_and_finding_policy() -> Result<(), String> {
    let options = omnicaliber_browser::RunOptions::default();
    let report = omnicaliber_browser::lint_extracted_json(
        "Use the legacy name — literally.",
        r#"{"rules":{"omnicaliber/no-em-dash":{"enabled":false},"omnicaliber/preferred-terms":{"severity":"error","options":{"terms":{"legacy":"current"}}}}}"#,
        &options,
    )?;
    let findings = report["findings"].as_array().ok_or("missing findings")?;
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0]["rule_id"], "omnicaliber/preferred-terms");
    assert_eq!(findings[0]["severity"], "error");
    assert!(
        findings[0]["message"]
            .as_str()
            .is_some_and(|message| message.contains("current"))
    );
    let incomplete = omnicaliber_browser::lint_extracted_json(
        "A sentence — with words.",
        r#"{"rules":{"omnicaliber/no-em-dash":{},"omnicaliber/unslop-decision-model":{}}}"#,
        &options,
    )?;
    assert_eq!(incomplete["findings"].as_array().map(Vec::len), Some(1));
    assert_eq!(incomplete["report"]["completion"], "partial");
    assert_ne!(
        incomplete["errors"]
            .as_array()
            .ok_or("missing errors")?
            .len(),
        0
    );
    Ok(())
}
