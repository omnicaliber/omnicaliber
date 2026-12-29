//! Browser policy matches the native run contract, including baseline identity.
use omnicaliber_browser::{RunOptions, lint_json, lint_records_json};
use omnicaliber_core::execution::Services;
use omnicaliber_core::{
    artifacts::markdown::Document, config::Config, execution::lint_document_sync,
    finding_management::baseline::Baseline,
};
use serde_json::json;

#[test]
fn browser_matches_native_baseline_and_gate() -> Result<(), String> {
    let source = "🦀 An example—aside.";
    let config = r#"{"rules":{"omnicaliber/no-em-dash":{"severity":"error"}}}"#;
    let parsed: Config = serde_json::from_str(config).map_err(|error| error.to_string())?;
    let registry = omnicaliber_core::rule_definition::Registry::new(
        omnicaliber_core::rules::suite()
            .into_iter()
            .chain(rules_standard::suite())
            .chain(rules_engineering::suite())
            .chain(rules_contrib::suite())
            .chain(rules_unslop::suite()),
    )?;
    let rules = parsed.select(&registry, &[])?;
    let mut native = lint_document_sync(&Document::parse(source), &rules);
    native.identify("doc.md");
    native.apply_policy(&parsed.finding_policy(&registry));
    let baseline = Baseline::from_report(&native)?;
    let baseline_json = serde_json::to_string(&baseline).map_err(|error| error.to_string())?;
    baseline.apply(&mut native)?;
    let mut options = RunOptions {
        path: Some("doc.md".into()),
        baseline: Some(baseline_json),
        generate_baseline: false,
        ..RunOptions::default()
    };
    let browser = lint_json(source, config, &options)?;
    assert_eq!(browser["report"]["gate"], json!(native.gate()));
    assert_eq!(browser["report"]["completion"], json!(native.completion()));
    assert_eq!(browser["findings"][0]["accepted"], true);
    assert_eq!(
        browser["findings"][0]["utf16"],
        json!({"start":13,"end":14})
    );
    options.path = Some("other.md".into());
    let other = lint_json(source, config, &options)?;
    assert_eq!(other["report"]["gate"], "findings");
    assert_eq!(other["findings"][0]["accepted"], false);
    Ok(())
}

#[test]
fn local_run_preserves_findings_and_missing_provider_coverage() -> Result<(), String> {
    let result = lint_json(
        "An example—aside.",
        r#"{"rules":{"omnicaliber/no-em-dash":{},"omnicaliber/unslop-decision-model":{}}}"#,
        &RunOptions {
            generate_baseline: true,
            ..RunOptions::default()
        },
    )?;
    assert_eq!(result["report"]["gate"], "error");
    assert_eq!(result["report"]["completion"], "partial");
    assert_eq!(result["findings"].as_array().map(Vec::len), Some(1));
    assert!(result["baseline_error"].is_string());
    assert!(
        result["report"]["artifacts"][0]["selected"]
            .as_array()
            .is_some_and(|selected| selected.contains(&json!("omnicaliber/unslop-decision-model")))
    );
    assert_eq!(
        result["report"]["artifacts"][0]["completed"],
        json!([
            "omnicaliber/front-matter-truncated-value",
            "omnicaliber/no-em-dash",
            "omnicaliber/suppression-reason"
        ])
    );
    Ok(())
}

#[test]
fn catalog_admits_new_local_prose_rules_without_binding_allowlist() -> Result<(), String> {
    let result = lint_json(
        "A blacklist.",
        r#"{"rules":{"omnicaliber/preferred-terms":{"options": {"terms":{"blacklist":"denylist"}}}}}"#,
        &RunOptions::default(),
    )?;
    assert_eq!(
        result["findings"][0]["rule_id"],
        "omnicaliber/preferred-terms"
    );
    Ok(())
}

#[derive(Default)]
struct Decisions(std::sync::atomic::AtomicUsize);
impl omnicaliber_core::decisions::transport::DecisionTransport for Decisions {
    fn post(
        &self,
        body: serde_json::Value,
    ) -> omnicaliber_core::decisions::transport::TransportFuture<'_> {
        self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Box::pin(async move {
            let questions = body["questions"].as_object().ok_or("missing questions")?;
            let answers: serde_json::Map<String, serde_json::Value> = questions
                .keys()
                .map(|id| (id.clone(), json!({"type":"noul","noul":0.95})))
                .collect();
            let response = json!({"answers":answers}).to_string().into_bytes();
            Ok(omnicaliber_core::decisions::transport::DecisionResponse {
                status: 200,
                retry_after: None,
                body: Box::pin(async move { Some(response) }),
            })
        })
    }
}

#[tokio::test]
async fn remote_browser_and_native_share_low_confidence_error_gate() -> Result<(), String> {
    let source = "This sentence uses several clear words for the test.";
    let config = r#"{"rules":{"omnicaliber/ubiquitous-language-decision-model":{"severity":"error", "confidence_threshold":0.99, "options": {"language":{"glossary":"Use precise terms.","threshold":0.9}}}}}"#;
    let parsed: Config = serde_json::from_str(config).map_err(|error| error.to_string())?;
    let registry = omnicaliber_core::rule_definition::Registry::new(
        omnicaliber_core::rules::suite()
            .into_iter()
            .chain(rules_standard::suite())
            .chain(rules_engineering::suite())
            .chain(rules_contrib::suite())
            .chain(rules_unslop::suite()),
    )?;
    let rules = parsed.select(&registry, &[])?;
    let provider = omnicaliber_core::decisions::OpenRouter::with_transport(
        omnicaliber_core::decisions::OpenRouterConfig::default(),
        std::sync::Arc::new(Decisions::default()),
        "browser-parity",
    )?;
    let cancel = omnicaliber_core::cancellation::Cancellation::default();
    let browser = omnicaliber_browser::lint_remote_json(
        source,
        config,
        &provider,
        &cancel,
        &RunOptions::default(),
    )
    .await?;
    let mut native = omnicaliber_core::execution::lint_document(
        &Document::parse(source),
        &rules,
        Services::new(Some(&provider)),
        &cancel,
    )
    .await;
    native.apply_policy(&parsed.finding_policy(&registry));
    assert_eq!(browser["report"]["gate"], json!(native.gate()));
    assert_eq!(browser["report"]["gate"], "clean");
    let findings = browser["findings"].as_array().ok_or("missing findings")?;
    assert_ne!(findings.len(), 0);
    assert!(
        findings
            .iter()
            .all(|finding| finding["low_confidence"] == true && finding["severity"] == "error")
    );
    assert!(
        native
            .artifacts()
            .iter()
            .flat_map(omnicaliber_core::execution::run_results::ArtifactReport::findings)
            .all(omnicaliber_core::execution::run_results::Diagnostic::low_confidence)
    );
    Ok(())
}

#[tokio::test]
async fn records_apply_configured_severity_and_report_related_locations() -> Result<(), String> {
    let result = omnicaliber_browser::lint_records_json(
        r#"{"text":"A sentence—aside."}"#,
        "json",
        r#"{"rules":{"omnicaliber/no-em-dash":{"severity":"info"}},"structured":{"fields":["$.text"]}}"#,
        &RunOptions::default(),
    )
    .await?;
    assert_eq!(result["findings"][0]["severity"], "info");
    assert_eq!(result["report"]["gate"], "clean");
    Ok(())
}

#[test]
fn binding_availability_has_no_rule_id_allowlist() -> Result<(), String> {
    for source in [
        include_str!("../src/lib.rs"),
        include_str!("../src/content.rs"),
        include_str!("../src/output.rs"),
        include_str!("../src/wasm.rs"),
        include_str!("../src/inspection.rs"),
    ] {
        let registry = omnicaliber_core::rule_definition::Registry::new(
            omnicaliber_core::rules::suite()
                .into_iter()
                .chain(rules_standard::suite())
                .chain(rules_engineering::suite())
                .chain(rules_contrib::suite())
                .chain(rules_unslop::suite()),
        )?;
        for descriptor in registry.definitions() {
            let rule = descriptor.metadata();
            assert!(
                !source.contains(&format!("\"{}\"", rule.id())),
                "binding embeds {}",
                rule.id()
            );
        }
    }
    Ok(())
}

#[tokio::test]
async fn invalid_baseline_options_fail_before_remote_work() -> Result<(), String> {
    let transport = std::sync::Arc::new(Decisions::default());
    let provider = omnicaliber_core::decisions::OpenRouter::with_transport(
        omnicaliber_core::decisions::OpenRouterConfig::default(),
        transport.clone(),
        "invalid-options",
    )?;
    for options in [
        RunOptions {
            baseline: Some("invalid".into()),
            ..RunOptions::default()
        },
        RunOptions {
            baseline: Some("invalid".into()),
            generate_baseline: true,
            ..RunOptions::default()
        },
        RunOptions {
            path: Some(String::new()),
            ..RunOptions::default()
        },
    ] {
        assert!(
            omnicaliber_browser::lint_remote_json(
                "A sentence with words.",
                r#"{"rules":{"omnicaliber/unslop-decision-model":{}}}"#,
                &provider,
                &omnicaliber_core::cancellation::Cancellation::default(),
                &options,
            )
            .await
            .is_err()
        );
    }
    assert_eq!(transport.0.load(std::sync::atomic::Ordering::Relaxed), 0);
    Ok(())
}

#[test]
fn metadata_retains_known_unavailable_definitions() -> Result<(), String> {
    let catalog = omnicaliber_browser::rule_catalog_json()?;
    let entries = catalog.as_array().ok_or("catalog must be an array")?;
    let pdf = entries
        .iter()
        .find(|entry| entry["id"] == "omnicaliber/pdf-title-required")
        .ok_or("unavailable PDF rule must remain describable")?;
    assert_eq!(pdf["availability"]["available"], false);
    assert!(
        pdf["availability"]["reason"]
            .as_str()
            .is_some_and(|reason| !reason.is_empty())
    );
    assert!(pdf["options_schema"].is_object());
    Ok(())
}

#[tokio::test]
async fn remote_runs_on_source_code_check_only_comment_bodies() -> Result<(), String> {
    let source = "// A note—here.\nconst LABEL: &str = \"a—b\";\n";
    let provider = omnicaliber_core::decisions::OpenRouter::with_transport(
        omnicaliber_core::decisions::OpenRouterConfig::default(),
        std::sync::Arc::new(Decisions::default()),
        "browser-code",
    )?;
    let result = omnicaliber_browser::lint_remote_json(
        source,
        r#"{"rules":{"omnicaliber/no-em-dash":{}}}"#,
        &provider,
        &omnicaliber_core::cancellation::Cancellation::default(),
        &RunOptions {
            path: Some("lib.rs".into()),
            ..RunOptions::default()
        },
    )
    .await?;
    let findings = result["findings"].as_array().ok_or("missing findings")?;
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0]["line"], 1);
    Ok(())
}

#[tokio::test]
async fn a_record_check_names_the_service_it_does_not_offer() {
    let config = r#"{"rules":{"omnicaliber/unslop-decision-model":{}}}"#;
    let error = lint_records_json("{}", "json", config, &RunOptions::default())
        .await
        .err()
        .unwrap_or_default();
    assert!(error.contains("needs a decision model"), "{error}");
}

#[tokio::test]
async fn default_rules_that_cannot_check_the_input_are_skipped_in_the_report() -> Result<(), String>
{
    let skipped = |result: &serde_json::Value| -> Vec<String> {
        let skips = result["report"]["artifacts"][0]["skipped"].as_array();
        skips
            .into_iter()
            .flatten()
            .map(|skip| skip["rule"].as_str().unwrap_or_default().to_owned())
            .collect()
    };
    let options = RunOptions::default();
    let schema =
        r#"{"rules":{"omnicaliber/json-schema":{"options":{"schema":{"required":["name"]}}}}}"#;
    let records = lint_records_json("{}", "json", schema, &options).await?;
    assert_eq!(records["errors"], json!([]), "{records}");
    assert_eq!(records["findings"].as_array().map(Vec::len), Some(1));
    assert!(skipped(&records).contains(&"omnicaliber/front-matter-truncated-value".to_owned()));

    let defaults = r#"{"rules":{}}"#;
    let extracted =
        omnicaliber_browser::lint_extracted_json("One \u{2014} two.", defaults, &options)?;
    assert_eq!(extracted["errors"], json!([]), "{extracted}");
    assert_eq!(extracted["findings"].as_array().map(Vec::len), Some(0));
    assert_eq!(
        skipped(&extracted),
        [
            "omnicaliber/front-matter-truncated-value",
            "omnicaliber/suppression-reason"
        ]
    );

    // A rule that the configuration names fails instead.
    let named = r#"{"rules":{"omnicaliber/no-em-dash":{}}}"#;
    let failed = lint_records_json("{}", "json", named, &options).await?;
    assert_eq!(failed["report"]["gate"], "error", "{failed}");
    let failures = failed["report"]["artifacts"][0]["failures"].to_string();
    assert!(failures.contains("omnicaliber/no-em-dash"), "{failed}");
    assert!(!skipped(&failed).contains(&"omnicaliber/no-em-dash".to_owned()));
    Ok(())
}

#[tokio::test]
async fn browser_enforces_sentence_minimum_before_judgment() -> Result<(), String> {
    use omnicaliber_core::accounting::{Account, Assumptions};
    let transport = std::sync::Arc::new(Decisions::default());
    for planning in [false, true] {
        let account = Account::new(
            Assumptions::parse(include_str!("../../../examples/budget.json5"))?,
            planning,
        )?;
        let provider = omnicaliber_core::decisions::OpenRouter::with_transport(
            omnicaliber_core::decisions::OpenRouterConfig::default(),
            transport.clone(),
            "browser-selection",
        )?
        .with_account(account)?;
        let config = r#"{"rules":{"omnicaliber/ubiquitous-language-decision-model":{"options":{"language":{"glossary":"Use Orbit.","threshold":0.9,"require_match":true,"candidate_contains":["Orbit"]}}}}}"#;
        let result = omnicaliber_browser::lint_remote_json(
            "Unrelated.",
            config,
            &provider,
            &omnicaliber_core::cancellation::Cancellation::default(),
            &RunOptions::default(),
        )
        .await?;
        assert_eq!(result["report"]["gate"], "error", "{result}");
        assert_eq!(
            result["report"]["artifacts"][0]["target_selections"][0]["excluded"],
            1
        );
        assert!(result["errors"].to_string().contains("require_match"));
    }
    assert_eq!(transport.0.load(std::sync::atomic::Ordering::Relaxed), 0);
    Ok(())
}
