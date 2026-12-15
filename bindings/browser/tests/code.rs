//! Source-code paths check comment bodies with the engine's linked grammars.
use omnicaliber_browser::{RunOptions, lint_json};

fn options(path: &str) -> RunOptions {
    RunOptions {
        path: Some(path.into()),
        ..RunOptions::default()
    }
}

const NO_EM_DASH: &str = r#"{"rules":{"omnicaliber/no-em-dash":{}}}"#;

#[test]
fn default_metadata_checks_are_skipped_outside_markdown() -> Result<(), String> {
    for path in ["lib.rs", "readme.txt"] {
        let result = lint_json("// text", r#"{"rules":{}}"#, &options(path))?;
        assert_eq!(
            result["report"]["artifacts"][0]["skipped"][0]["rule"],
            "omnicaliber/front-matter-truncated-value",
            "{result}"
        );
    }
    Ok(())
}

#[test]
fn comments_are_checked_and_strings_are_not() -> Result<(), String> {
    for (path, source) in [
        (
            "limits.rs",
            "// Upload cap—shared with the web client.\nconst NOTE: &str = \"a—b\";\n",
        ),
        (
            "limits.ts",
            "// Upload cap—shared with the server.\nconst note = f<typeof import('x')>('a—b',);\n",
        ),
        ("limits.d.ts", "// Upload cap—shared.\nconst max: number;\n"),
        (
            "view.tsx",
            "const v = <div>{/* Upload cap—shared */}{\"a—b\"}</div>;\n",
        ),
        (
            "limits.mjs",
            "/** Upload cap—shared. */\nexport const note = 'a—b';\n",
        ),
        (
            "limits.py",
            "# Upload cap—shared with the server.\nNOTE = 'a—b'\n",
        ),
    ] {
        let result = lint_json(source, NO_EM_DASH, &options(path))?;
        let findings = result["findings"].as_array().ok_or("missing findings")?;
        assert_eq!(findings.len(), 1, "{path}: {result}");
        assert_eq!(findings[0]["line"], 1, "{path}");
        let start = usize::try_from(findings[0]["span"]["start"].as_u64().unwrap_or(0))
            .map_err(|error| error.to_string())?;
        assert_eq!(source.get(start..start + "—".len()), Some("—"), "{path}");
        assert_eq!(result["coverage"][0]["status"], "completed", "{path}");
    }
    Ok(())
}

#[test]
fn parse_errors_keep_valid_findings_and_leave_the_run_incomplete() -> Result<(), String> {
    let result = lint_json(
        "// A note—kept.\nfn broken( {",
        NO_EM_DASH,
        &options("broken.rs"),
    )?;
    assert_eq!(result["findings"].as_array().map(Vec::len), Some(1));
    assert_eq!(result["report"]["gate"], "error", "{result}");
    Ok(())
}

#[test]
fn rules_without_comment_support_are_rejected() {
    let error = lint_json(
        "// A note.\nfn f() {}",
        r#"{"rules":{"omnicaliber/fact-check":{}}}"#,
        &options("lib.rs"),
    );
    assert!(error.is_err(), "{error:?}");
}

#[test]
fn markdown_paths_keep_markdown_parsing() -> Result<(), String> {
    let result = lint_json("`a—b` and c—d.", NO_EM_DASH, &options("notes.md"))?;
    assert_eq!(result["findings"].as_array().map(Vec::len), Some(1));
    Ok(())
}

#[test]
fn local_code_rules_finish_without_services() -> Result<(), String> {
    let catalog = omnicaliber_browser::rule_catalog_json()?;
    let mut checked = 0;
    for entry in catalog.as_array().ok_or("catalog must be an array")? {
        if entry["supports_comment_bodies"] != true
            || entry["services"] != serde_json::json!([])
            || entry["availability"]["available"] != true
        {
            continue;
        }
        let id = entry["id"].as_str().ok_or("catalog identity missing")?;
        let config = serde_json::json!({"rules": {id: {}}}).to_string();
        match lint_json("// A note.\nfn f() {}\n", &config, &options("lib.rs")) {
            Ok(result) => {
                assert_eq!(
                    result["coverage"][0]["status"], "completed",
                    "{id}: {result}"
                );
                checked += 1;
            }
            // Rules with required options reject an empty configuration.
            Err(error) => assert!(!error.contains("did not complete"), "{id}: {error}"),
        }
    }
    assert!(checked > 0);
    Ok(())
}
