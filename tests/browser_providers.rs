//! Shared policy validation and routing for third-party browser scanners.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;
use serde_json::json;
use std::fs;

#[test]
fn website_skips_only_unrequested_markdown_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("policy.json");
    let target = dir.path().join("rendered.html");
    let id = "omnicaliber/front-matter-truncated-value";
    fs::write(&config, r#"{"rules":{}}"#).unwrap();
    let checker = common::Checker::load(common::registry(), &config).unwrap();
    let host = checker.host().unwrap();
    let plan = host.browser_plan(&target, &[]).unwrap();
    assert_eq!(plan["native"]["rules"][id]["enabled"], false);
    assert!(plan["analyses"].get(id).is_none());
    assert!(
        plan["skipped"]
            .as_array()
            .unwrap()
            .contains(&json!({"rule": id, "reason": "does not support HTML"}))
    );
    let expected = format!("{id} does not support HTML");
    assert_eq!(
        host.browser_plan(&target, &[id.into()]).unwrap_err(),
        expected
    );

    fs::write(&config, json!({"rules":{(id):{}}}).to_string()).unwrap();
    let configured = common::Checker::load(common::registry(), &config).unwrap();
    assert_eq!(
        configured
            .host()
            .unwrap()
            .browser_plan(&target, &[])
            .unwrap_err(),
        expected
    );
}

#[tokio::test]
async fn browser_policy_shares_options_overrides_and_selection_but_not_file_execution() {
    let dir = tempfile::tempdir().unwrap();
    let module = dir.path().join("scanner.mjs");
    fs::write(&module, "throw new Error('planning must not import me');").unwrap();
    let manifest = json!({"id":"scanner", "version":"1.0.0", "protocol":2,
        "browser_module":"scanner.mjs", "rules":{"check":{"requires":["omnicaliber/live-page@1"],
        "options_schema":{"type":"object","additionalProperties":false,"properties":{"exclude":{"type":"array","items":{"type":"string"}}}}}}});
    let manifest_path = dir.path().join("manifest.json");
    fs::write(&manifest_path, manifest.to_string()).unwrap();
    let policy_path = dir.path().join("policy.json");
    let mut policy = json!({"plugins":[{"manifest":"manifest.json","version":"1.0.0"}],
        "rules":{"scanner/check":{},"omnicaliber/no-em-dash":{"enabled":true,"severity":"error"},
            "omnicaliber/image-alt-decision-model":{"enabled":true}},
        "overrides":[{"files":["**/rendered.html"],"rules":{"scanner/check":{"severity":"warning","options":{"exclude":["#widget"]}}}}]});
    fs::write(&policy_path, policy.to_string()).unwrap();
    let host = common::Checker::load(common::registry(), &policy_path).unwrap();
    let target = dir.path().join("capture/rendered.html");
    let plan = host.host().unwrap().browser_plan(&target, &[]).unwrap();
    assert_eq!(
        plan["providers"][0]["rules"]["scanner/check"]["exclude"],
        json!(["#widget"])
    );
    assert_eq!(
        plan["providers"][0]["severities"],
        json!({"scanner/check": "warning"})
    );
    assert_eq!(
        plan["analyses"]["omnicaliber/image-alt-decision-model"],
        "image-alt"
    );
    assert_eq!(
        plan["native"]["rules"]["omnicaliber/no-em-dash"]["severity"],
        "error"
    );
    assert!(
        host.run(
            std::slice::from_ref(&target),
            &["scanner/check".into()],
            true,
            &omnicaliber_core::cancellation::Cancellation::default()
        )
        .await
        .unwrap_err()
        .contains("needs a live page")
    );
    assert!(
        host.host()
            .unwrap()
            .browser_plan(&target, &["scanner/unknown".into()])
            .is_err()
    );
    fs::remove_file(module).unwrap();
    assert!(host.host().unwrap().browser_plan(&target, &[]).is_err());
    assert!(
        host.host()
            .unwrap()
            .browser_plan(&target, &["omnicaliber/no-em-dash".into()])
            .is_ok()
    );
    policy["rules"]["scanner/check"] = json!({"options":{"unknown":true}});
    fs::write(&policy_path, policy.to_string()).unwrap();
    assert!(common::Checker::load(common::registry(), &policy_path).is_err());
    policy["rules"]["scanner/check"] = json!({});
    policy["plugins"][0]["version"] = json!("2.0.0");
    fs::write(&policy_path, policy.to_string()).unwrap();
    assert!(common::Checker::load(common::registry(), &policy_path).is_err());
}

#[test]
fn browser_manifest_requires_one_entry_and_a_live_page_contract() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("policy.json");
    fs::write(&path, json!({"plugins":[{"manifest":"manifest.json","version":"1.0.0"}],"rules":{"scanner/check":{}}}).to_string()).unwrap();
    for (command, capability) in [
        (json!(["node", "scanner.mjs"]), "omnicaliber/live-page@1"),
        (json!([]), "prose"),
    ] {
        fs::write(dir.path().join("manifest.json"), json!({"id":"scanner","version":"1.0.0","protocol":2,"command":command,
            "browser_module":"scanner.mjs","rules":{"check":{"requires":[capability],"options_schema":{"type":"object"}}}}).to_string()).unwrap();
        assert!(common::Checker::load(common::registry(), &path).is_err());
    }
}
