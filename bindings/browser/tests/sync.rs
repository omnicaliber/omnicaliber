//! `omnicaliber/sync` resolves targets among the other files the host loaded.
use omnicaliber_browser::{RunOptions, lint_json, lint_records_json};

const SYNC: &str = r#"{"rules":{"omnicaliber/front-matter-truncated-value":{"enabled":false},"omnicaliber/no-em-dash":{"enabled":false},"omnicaliber/suppression-reason":{"enabled":false},"omnicaliber/unused-suppression":{"enabled":false},"omnicaliber/sync":{}}}"#;

fn options(path: &str, files: &[(&str, &str)]) -> RunOptions {
    RunOptions {
        path: Some(path.into()),
        files: files
            .iter()
            .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
            .collect(),
        ..RunOptions::default()
    }
}

fn checks(result: &serde_json::Value) -> Vec<&str> {
    result["findings"]
        .as_array()
        .map_or_else(Vec::new, |findings| {
            findings
                .iter()
                .filter_map(|finding| finding["finding_code"].as_str())
                .collect()
        })
}

#[tokio::test]
async fn exact_inventory_has_no_markdown_view_or_directives() -> Result<(), String> {
    let config = r#"{"rules":{"omnicaliber/no-em-dash":{},"omnicaliber/name-sets":{"options":{"comparisons":[{
        "left":{"file":"INVENTORY","select":{"pattern":"(beta)"}},
        "relation":"equal",
        "right":{"file":"r.md","select":{"pattern":"(beta)"}}
    }]}}}}"#;
    let input = options("INVENTORY", &[("r.md", "")]);
    let text = "<!-- omnicaliber-disable-next-line omnicaliber/name-sets: example -->\nbeta \u{2014} first";
    let cancel = omnicaliber_core::cancellation::Cancellation::default();
    let asynchronous = omnicaliber_browser::lint_local_json(
        text,
        serde_json::from_str(config).map_err(|e| e.to_string())?,
        &input,
        None,
        &cancel,
    )
    .await?;
    for result in [lint_json(text, config, &input)?, asynchronous] {
        assert_eq!(checks(&result), ["missing-name"], "{result}");
        assert_eq!(
            result["findings"].as_array().map(Vec::len),
            Some(1),
            "{result}"
        );
    }
    Ok(())
}

#[test]
fn exact_text_input_works_as_a_loaded_peer_or_the_checked_file() -> Result<(), String> {
    let config = r#"{"rules":{"omnicaliber/name-sets":{"options":{"comparisons":[{
        "left":{"file":"INVENTORY","select":{"pattern":"(beta)"}},
        "relation":"equal",
        "right":{"file":"r.md","select":{"pattern":"(beta)"}}
    }]}}}}"#;
    for (checked, peer) in [("INVENTORY", "r.md"), ("r.md", "INVENTORY")] {
        let result = lint_json("", config, &options(checked, &[(peer, "beta")]))?;
        assert_eq!(checks(&result), ["missing-name"], "{result}");
    }
    Ok(())
}

#[test]
fn loaded_name_sets_only_defer_to_explicitly_checked_peers() -> Result<(), String> {
    let config = r#"{"rules":{"omnicaliber/name-sets":{"options":{"comparisons":[{
        "left":{"file":"r.md","select":{"pattern":"(beta)"}},
        "relation":"equal",
        "right":{"file":"r.py","select":{"pattern":"(beta)"}}
    }]}}}}"#;
    let mut input = options("r.md", &[("r.py", "# 😀\nbeta = 1")]);
    let single = lint_json("", config, &input)?;
    assert_eq!(checks(&single), ["missing-name"], "{single}");
    let finding = &single["findings"][0];
    assert_eq!(finding["path"], "r.py");
    assert_eq!(finding["line"], 2);
    assert_eq!(finding["utf16"], serde_json::json!({"start":5,"end":9}));
    input.checked_peers.insert("r.py".into());
    let paired = lint_json("", config, &input)?;
    assert!(checks(&paired).is_empty(), "{paired}");
    Ok(())
}

#[test]
fn code_links_resolve_among_loaded_files() -> Result<(), String> {
    let result = lint_json(
        "// omnicaliber-sync: /web/src/limits.ts#MAX_UPLOAD_BYTES\npub const MAX_UPLOAD_BYTES: u64 = 10_000_000;\n",
        SYNC,
        &options(
            "server/src/limits.rs",
            &[(
                "web/src/limits.ts",
                "export const MAX_UPLOAD_BYTES = 20_000_000;\n",
            )],
        ),
    )?;
    assert_eq!(checks(&result), ["value-mismatch"], "{result}");
    assert_eq!(result["coverage"][0]["status"], "completed", "{result}");
    let target = &result["findings"][0]["related_locations"][1]["CrossArtifact"]["artifact"];
    assert_eq!(target["path"], "web/src/limits.ts", "{result}");
    let result = lint_json(
        "// omnicaliber-sync: /web/src/limits.ts\npub const MAX_UPLOAD_BYTES: u64 = 20000000;\n",
        SYNC,
        &options(
            "server/src/limits.rs",
            &[(
                "web/src/limits.ts",
                "export const MAX_UPLOAD_BYTES = 20_000_000;\n",
            )],
        ),
    )?;
    assert!(checks(&result).is_empty(), "{result}");
    let result = lint_json(
        "// omnicaliber-sync: /web/src/limits.ts\npub const MAX_UPLOAD_BYTES: u64 = 1;\n",
        SYNC,
        &options("server/src/limits.rs", &[]),
    )?;
    // An unloaded target isn't evidence that the file is missing.
    assert!(checks(&result).is_empty(), "{result}");
    assert_ne!(result["coverage"][0]["status"], "completed", "{result}");
    assert!(
        result.to_string().contains("not loaded in the playground"),
        "{result}"
    );
    let large = format!(
        "export const MAX_UPLOAD_BYTES = 1;\n{}",
        "// x\n".repeat(70_000)
    );
    let result = lint_json(
        "// omnicaliber-sync: /web/src/limits.ts\npub const MAX_UPLOAD_BYTES: u64 = 1;\n",
        SYNC,
        &options("server/src/limits.rs", &[("web/src/limits.ts", &large)]),
    )?;
    assert!(checks(&result).is_empty(), "{result}");
    assert!(result.to_string().contains("256 KiB"), "{result}");
    Ok(())
}

#[test]
fn toml_files_run_the_source_stage() -> Result<(), String> {
    let result = lint_json(
        "# omnicaliber-sync: /limits.json#max\nmax = 10\n",
        SYNC,
        &options("limits.toml", &[("limits.json", r#"{"max": 20}"#)]),
    )?;
    assert_eq!(checks(&result), ["value-mismatch"], "{result}");
    Ok(())
}

#[test]
fn other_rules_share_the_artifact() -> Result<(), String> {
    let result = lint_json(
        "# Upload cap—shared.\n# omnicaliber-sync: b.py\nA = 1\n",
        r#"{"rules":{"omnicaliber/suppression-reason":{"enabled":false},"omnicaliber/unused-suppression":{"enabled":false},"omnicaliber/sync":{},"omnicaliber/no-em-dash":{}}}"#,
        &options("a.py", &[("b.py", "A = 2\n")]),
    )?;
    assert_eq!(checks(&result), ["value-mismatch"], "{result}");
    assert_eq!(result["findings"][0]["rule_id"], "omnicaliber/no-em-dash");
    let statuses: Vec<_> = result["coverage"]
        .as_array()
        .ok_or("missing coverage")?
        .iter()
        .map(|entry| entry["status"].as_str())
        .collect();
    assert_eq!(statuses, [Some("completed"), Some("completed")], "{result}");
    Ok(())
}

#[test]
fn markdown_blocks_check_their_targets() -> Result<(), String> {
    let source = "<!-- omnicaliber-sync-begin: events.md#events -->\n- created\n<!-- omnicaliber-sync-end -->\n";
    let result = lint_json(
        source,
        SYNC,
        &options("notes.md", &[("events.md", "- created\n")]),
    )?;
    assert_eq!(checks(&result), ["missing-name"], "{result}");
    let labeled = "<!-- omnicaliber-label: events -->\n- created\n<!-- omnicaliber-label-end -->\n";
    let result = lint_json(
        source,
        SYNC,
        &options("notes.md", &[("events.md", labeled)]),
    )?;
    assert!(checks(&result).is_empty(), "{result}");
    assert_eq!(result["coverage"][0]["status"], "completed", "{result}");
    let result = lint_json("Text.\n", SYNC, &options("notes.txt", &[]))?;
    assert_eq!(result["coverage"], serde_json::json!([]), "{result}");
    Ok(())
}

#[tokio::test]
async fn record_files_run_the_source_stage() -> Result<(), String> {
    let result = lint_records_json(
        "upload:\n  # omnicaliber-sync: /limits.json#upload.max_bytes\n  max_bytes: 10000000\n  # omnicaliber-sync: /limits.json#upload.max_files\n  max_files: 10\n",
        "yaml",
        SYNC,
        &options(
            "limits.yaml",
            &[("limits.json", r#"{"upload": {"max_bytes": 20000000}}"#)],
        ),
    )
    .await?;
    assert_eq!(
        checks(&result),
        ["value-mismatch", "missing-name"],
        "{result}"
    );
    Ok(())
}

#[test]
fn mdx_files_are_read_as_mdx() -> Result<(), String> {
    let end = "{/* omnicaliber-sync-end */}\n";
    let result = lint_json(end, SYNC, &options("page.mdx", &[]))?;
    assert_eq!(checks(&result), ["malformed"], "{result}");
    let unclosed = lint_json(&format!("{end}\n<Tab>\n"), SYNC, &options("page.mdx", &[]))?;
    assert_eq!(
        unclosed["coverage"],
        serde_json::json!([{"rule_id": "omnicaliber/sync", "status": "incomplete"}]),
        "{unclosed}"
    );
    assert!(
        unclosed["errors"].to_string().contains("invalid MDX"),
        "{unclosed}"
    );

    // Markdown would read the indented dash as code.
    let nested = "<Tabs>\n  <Tab>\n\n    One \u{2014} two.\n\n  </Tab>\n</Tabs>\n";
    let config = r#"{"rules":{"omnicaliber/no-em-dash":{}}}"#;
    let result = lint_json(nested, config, &options("page.mdx", &[]))?;
    assert_eq!(
        result["findings"].as_array().map(Vec::len),
        Some(1),
        "{result}"
    );
    Ok(())
}

#[test]
fn loaded_group_includes_the_checked_member() -> Result<(), String> {
    let config = r#"{"rules":{"omnicaliber/name-sets":{"options":{"comparisons":[{
        "left":{"file":"server.md","select":{"pattern":"(GET|PUT) (/users)"}},
        "relation":"equal",
        "right":{"file":"docs/*.md","select":{"pattern":"(GET|PUT) (/users)"}}
    }]}}}}"#;
    let input = options(
        "docs/a.md",
        &[
            ("server.md", "GET /users PUT /users"),
            ("docs/b.md", "PUT /users"),
        ],
    );
    let result = lint_json("GET /users", config, &input)?;
    assert!(checks(&result).is_empty(), "{result}");
    let result = lint_json("", config, &input)?;
    assert_eq!(checks(&result), ["missing-name"], "{result}");
    Ok(())
}

#[test]
fn loaded_groups_count_the_checked_member_once_and_bound_peer_reads() -> Result<(), String> {
    let config = r#"{"rules":{"omnicaliber/name-sets":{"options":{"max_files":64,"comparisons":[{
        "left":{"file":"index.md","select":{"pattern":"(beta)"}},
        "relation":"equal",
        "right":{"file":"docs/*.md","select":{"pattern":"(beta)"}}
    }]}}}}"#;
    let mut input = options("docs/00.md", &[("index.md", "beta")]);
    for i in 0..64 {
        input.files.insert(format!("docs/{i:02}.md"), String::new());
    }
    input.files.insert("docs/63.md".into(), "beta".into());
    let result = lint_json("", config, &input)?;
    assert_eq!(result["coverage"][0]["status"], "completed", "{result}");
    assert!(checks(&result).is_empty(), "{result}");
    input.files.remove("docs/00.md");
    input.files.insert("docs/64.md".into(), String::new());
    let result = lint_json("", config, &input)?;
    assert!(
        result["errors"].to_string().contains("limit 64"),
        "{result}"
    );
    assert!(checks(&result).is_empty(), "{result}");
    Ok(())
}

#[test]
fn numbered_inventory_keeps_path_case() -> Result<(), String> {
    let config = r#"{"rules":{"omnicaliber/name-sets":{"options":{"comparisons":[{
        "left":{"file":"index.md","select":{"pattern":"(GET) (/Users)"}},
        "relation":"equal","case_sensitive":[false,true],
        "right":{"file":"[0-9]*.md","select":{"pattern":"(get) (/users)"}}
    }]}}}}"#;
    let result = lint_json(
        "GET /Users",
        config,
        &options(
            "index.md",
            &[("1.md", "get /users"), ("other.md", "get /users")],
        ),
    )?;
    assert_eq!(
        checks(&result),
        ["missing-name", "missing-name"],
        "{result}"
    );
    Ok(())
}
