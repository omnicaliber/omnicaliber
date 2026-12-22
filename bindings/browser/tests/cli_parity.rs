//! The same file and rules give the same results in the browser engine and in
//! `lint_file`, which the CLI runs.
use std::collections::{BTreeMap, BTreeSet};

use omnicaliber_browser::{
    RunOptions, lint_json, lint_local_json, lint_records_json, lint_remote_json,
};
use omnicaliber_core::{
    accounting::{Account, Assumptions},
    cancellation::Cancellation,
    config::Config,
    decisions::{
        OpenRouter, OpenRouterConfig,
        transport::{DecisionTransport, TransportFuture},
    },
    execution::{
        linked_source::{Linked, LinkedFiles, LinkedInputs, linked_file},
        run_results::{ArtifactReport, RunReport},
        views::{FileInput, FileRequest, HostServices, lint_file},
    },
    formats::Format,
    rule_definition::Registry,
};
use serde_json::{Value, json};

/// Each finding's rule, span, and message, and each failure's subject and message.
type Results = (
    BTreeSet<(String, u64, u64, String)>,
    BTreeSet<(String, String)>,
);

/// These rules ask no model, so a request is a failure.
struct NoRequests;

impl DecisionTransport for NoRequests {
    fn post(&self, _body: Value) -> TransportFuture<'_> {
        Box::pin(async { Err("unexpected model request".into()) })
    }
}

fn provider() -> Result<OpenRouter, String> {
    OpenRouter::with_transport(
        OpenRouterConfig::default(),
        std::sync::Arc::new(NoRequests),
        "cli-parity",
    )
}

/// A configuration that runs only `rules`.
fn policy(rules: &Value) -> Value {
    let mut only = json!({
        "omnicaliber/front-matter-truncated-value": {"enabled": false},
        "omnicaliber/no-em-dash": {"enabled": false},
        "omnicaliber/suppression-reason": {"enabled": false},
        "omnicaliber/unused-suppression": {"enabled": false},
    });
    for (id, settings) in rules.as_object().into_iter().flatten() {
        only[id] = settings.clone();
    }
    json!({ "rules": only })
}

fn options(path: &str) -> RunOptions {
    RunOptions {
        path: Some(path.into()),
        ..RunOptions::default()
    }
}

/// The files beside the checked one, as a checkout holds them.
struct Beside<'a>(&'a BTreeMap<String, String>);

impl LinkedFiles for Beside<'_> {
    fn read(&self, path: &str) -> Linked {
        self.0
            .get(path)
            .map_or(Linked::Missing, |text| linked_file(path, text))
    }
}

async fn cli(
    path: &str,
    source: &str,
    config: &Value,
    files: &BTreeMap<String, String>,
) -> Result<RunReport, String> {
    let registry = Registry::new(
        omnicaliber_core::rules::suite()
            .into_iter()
            .chain(rules_standard::suite())
            .chain(rules_engineering::suite())
            .chain(rules_contrib::suite())
            .chain(rules_unslop::suite()),
    )?;
    let config: Config =
        serde_json::from_value(config.clone()).map_err(|error| error.to_string())?;
    let rules = config.select(&registry, &[])?;
    let selection = config.structured.compile()?;
    let files = Beside(files);
    lint_file(
        FileRequest {
            format: Format::from_path(path).ok_or("unknown format")?,
            input: FileInput::Bytes(source.as_bytes()),
            rules: &rules,
            selection: &selection,
            types: None,
            project: None,
            workers: None,
            file_sets: None,
            linked: Some(Ok(LinkedInputs {
                path,
                files: &files,
            })),
            left_out: &[],
            unread_is_reported: false,
        },
        HostServices::default(),
        &Cancellation::default(),
    )
    .await
}

fn results(report: &Value) -> Result<Results, String> {
    let mut found: Results = Default::default();
    for artifact in report["artifacts"].as_array().ok_or("no artifacts")? {
        for finding in artifact["findings"].as_array().into_iter().flatten() {
            let span = &finding["fragments"][0]["span"];
            found.0.insert((
                finding["rule_id"].to_string(),
                span["start"].as_u64().ok_or("no start")?,
                span["end"].as_u64().ok_or("no end")?,
                finding["message"].to_string(),
            ));
        }
        for failure in artifact["failures"].as_array().into_iter().flatten() {
            found.1.insert((
                failure["extension"].to_string(),
                failure["message"].to_string(),
            ));
        }
    }
    Ok(found)
}

fn rules_found(results: &Results) -> Vec<&str> {
    results
        .0
        .iter()
        .map(|(rule, ..)| rule.trim_matches('"'))
        .collect()
}

/// Run every entry point that reads `path`, and compare each with the CLI.
async fn compare(path: &str, source: &str, rules: &Value) -> Result<Results, String> {
    compare_beside(path, source, rules, &BTreeMap::new()).await
}

/// [`compare`], with `files` for linked-source rules to read.
async fn compare_beside(
    path: &str,
    source: &str,
    rules: &Value,
    files: &BTreeMap<String, String>,
) -> Result<Results, String> {
    compare_config(path, source, policy(rules), files).await
}

async fn compare_config(
    path: &str,
    source: &str,
    config: Value,
    files: &BTreeMap<String, String>,
) -> Result<Results, String> {
    let native = cli(path, source, &config, files).await?;
    let expected = results(&serde_json::to_value(&native).map_err(|error| error.to_string())?)?;
    let text = config.to_string();
    let format = path.rsplit_once('.').map_or("", |(_, extension)| extension);
    let options = RunOptions {
        files: files.clone(),
        ..options(path)
    };
    let mut browser = if matches!(format, "json" | "jsonl" | "yaml" | "csv") {
        vec![lint_records_json(source, format, &text, &options).await?]
    } else {
        let parsed = serde_json::from_value(config).map_err(|error| error.to_string())?;
        vec![
            lint_json(source, &text, &options)?,
            lint_local_json(source, parsed, &options, None, &Cancellation::default()).await?,
        ]
    };
    browser.push(
        lint_remote_json(
            source,
            &text,
            &provider()?,
            &Cancellation::default(),
            &options,
        )
        .await?,
    );
    for result in browser {
        assert_eq!(results(&result["report"])?, expected, "{path}: {source:?}");
        for rule in result["coverage"].as_array().ok_or("no coverage")? {
            let completed = native
                .artifacts()
                .iter()
                .flat_map(ArtifactReport::completed)
                .any(|id| id.as_str() == rule["rule_id"]);
            assert_eq!(rule["status"] == "completed", completed, "{path}: {rule}");
        }
    }
    Ok(expected)
}

#[tokio::test]
async fn markdown_rules_match_the_cli() -> Result<(), String> {
    let rules = json!({
        "omnicaliber/heading-increment": {},
        "omnicaliber/email-address-policy": {"options": {"allowlist": ["example.com"]}},
        "omnicaliber/front-matter-truncated-value": {},
        "omnicaliber/front-matter-schema": {"options": {"schema": {
            "type": "object",
            "required": ["title"],
            "properties": {"status": {"enum": ["draft", "final"]}}
        }}},
        "omnicaliber/max-lines": {"options": {"max": 5}},
        "omnicaliber/unused-suppression": {}
    });
    let source = "---\nstatus: late #42\n---\n\n# Guide 🦀\n\n### Contact\n\nWrite to [us](mailto:a@example.org) or b@example.com.\n";
    for path in ["guide.md", "guide.markdown", "guide.mdx"] {
        let found = compare(path, source, &rules).await?;
        assert_eq!(
            rules_found(&found),
            [
                "omnicaliber/email-address-policy",
                "omnicaliber/front-matter-schema",
                "omnicaliber/front-matter-schema",
                "omnicaliber/front-matter-truncated-value",
                "omnicaliber/heading-increment",
                "omnicaliber/max-lines"
            ],
            "{path}"
        );
        assert!(found.1.is_empty(), "{path}: {found:?}");
    }
    // Without front matter, and with front matter that doesn't parse.
    compare("guide.md", "# Guide\n", &rules).await?;
    let found = compare("guide.md", "---\ntitle: [\n---\n\n1\n2\n3\n", &rules).await?;
    assert_eq!(rules_found(&found), ["omnicaliber/max-lines"]);
    assert!(!found.1.is_empty());
    Ok(())
}

#[tokio::test]
async fn line_limits_match_the_cli_in_every_text_format() -> Result<(), String> {
    let rules = json!({"omnicaliber/max-lines": {"options": {"max": 2}}});
    for (path, source) in [
        ("a.md", "One.\n\nThree.\n"),
        ("a.mdx", "One.\n\n<B>Three.</B>\n"),
        ("a.txt", "One.\r\nTwo.\r\nThree.\r\n"),
        ("a.rs", "fn a() {}\n\nfn b() {}\n"),
        ("a.ts", "const a = 1;\n\nconst b = 2;\n"),
        ("a.py", "a = 1\n\nb = 2\n"),
        ("a.toml", "a = 1\n\nb = 2\n"),
        ("a.json", "{\n\"a\": 1\n}\n"),
        ("a.yaml", "a: 1\n\nb: 2\n"),
        ("a.csv", "a,b\n1,2\n3,4\n"),
        ("a.jsonl", "{}\n{}\n{}\n"),
    ] {
        let found = compare(path, source, &rules).await?;
        assert_eq!(rules_found(&found), ["omnicaliber/max-lines"], "{path}");
        assert!(found.1.is_empty(), "{path}: {found:?}");
        let short = source.split_inclusive('\n').next().unwrap_or_default();
        if path != "a.json" {
            assert!(compare(path, short, &rules).await?.0.is_empty(), "{path}");
        }
    }
    Ok(())
}

#[tokio::test]
async fn a_file_that_does_not_parse_keeps_its_line_count() -> Result<(), String> {
    let rules = json!({"omnicaliber/max-lines": {"options": {"max": 1}}});
    for (path, source, fails) in [
        ("a.mdx", "One.\n\n<Tab>\n", true),
        ("a.json", "{\n  \"a\":\n", true),
        ("a.yaml", "a: [\nb: 2\n", true),
        // No rule reads the comments, so the syntax error doesn't matter.
        ("a.rs", "fn broken( {\n// Two.\n", false),
    ] {
        let found = compare(path, source, &rules).await?;
        assert_eq!(rules_found(&found), ["omnicaliber/max-lines"], "{path}");
        assert_eq!(!found.1.is_empty(), fails, "{path}: {found:?}");
    }
    // Without a source-text rule, there are no results to keep.
    let prose = policy(&json!({"omnicaliber/no-em-dash": {}})).to_string();
    assert!(lint_json("<Tab>\n", &prose, &options("a.mdx")).is_err());
    Ok(())
}

#[tokio::test]
async fn records_that_do_not_parse_keep_findings_from_comments() -> Result<(), String> {
    let config = policy(&json!({
        "omnicaliber/max-lines": {"options": {"max": 1}},
        "omnicaliber/todo-date": {"options": {"today": "2026-12-14"}},
        "omnicaliber/unique-values": {"options": {"unique": {"key": "$.id"}}}
    }))
    .to_string();
    let source = "# TODO(2020-01-01): remove this.\na: [\nb: 2\n";
    let cancel = Cancellation::default();
    for result in [
        lint_records_json(source, "yaml", &config, &options("a.yaml")).await?,
        lint_remote_json(source, &config, &provider()?, &cancel, &options("a.yaml")).await?,
    ] {
        let found = results(&result["report"])?;
        assert_eq!(
            rules_found(&found),
            ["omnicaliber/max-lines", "omnicaliber/todo-date"]
        );
        assert_eq!(found.1.len(), 1, "{found:?}");
    }
    Ok(())
}

#[tokio::test]
async fn a_planned_run_stays_planned() -> Result<(), String> {
    let assumptions = Assumptions::parse(
        r#"{"source":"test","budget_usd":1,"models":{"typesafe/jev-1.14":{"per_request":0,"input_per_million":0,"output_per_million":0,"bytes_per_token":4,"output_tokens":0}}}"#,
    )?;
    let provider = provider()?.with_account(Account::new(assumptions, true)?)?;
    let config = policy(&json!({"omnicaliber/max-lines": {"options": {"max": 1}}})).to_string();
    for path in ["a.md", "a.rs", "a.txt", "a.yaml"] {
        let result = lint_remote_json(
            "# 1\n# 2\n",
            &config,
            &provider,
            &Cancellation::default(),
            &options(path),
        )
        .await?;
        assert_eq!(result["report"]["planned"], true, "{path}");
    }
    Ok(())
}

#[tokio::test]
async fn directives_for_line_limits_match_the_cli() -> Result<(), String> {
    let both = json!({
        "omnicaliber/max-lines": {"options": {"max": 1}},
        "omnicaliber/no-em-dash": {},
        "omnicaliber/unused-suppression": {}
    });
    let alone = json!({"omnicaliber/max-lines": {"options": {"max": 1}}});
    let disable = "omnicaliber-disable omnicaliber/max-lines";
    for (path, first) in [
        ("a.md", format!("<!-- {disable} -->")),
        ("a.mdx", format!("{{/* {disable} */}}")),
        ("a.rs", format!("// {disable}")),
        ("a.py", format!("# <!-- {disable} -->")),
        // A bare directive that hides only the line count is still in use.
        ("b.md", "<!-- omnicaliber-disable -->".into()),
        ("b.rs", "// <!-- omnicaliber-disable -->".into()),
    ] {
        let source = format!("{first}\n\n");
        for rules in [&both, &alone] {
            let found = compare(path, &source, rules).await?;
            assert!(
                found.0.is_empty() && found.1.is_empty(),
                "{path}: {found:?}"
            );
        }
    }
    for (path, first) in [
        ("a.yaml", format!("# {disable}\na: 1\n")),
        ("a.toml", format!("# {disable}\na = 1\n")),
    ] {
        let found = compare(path, &first, &alone).await?;
        assert!(
            found.0.is_empty() && found.1.is_empty(),
            "{path}: {found:?}"
        );
    }

    // An unused directive, and one that names no known rule.
    let unused = format!("<!-- {disable} -->");
    let found = compare("a.md", &unused, &both).await?;
    assert_eq!(rules_found(&found), ["omnicaliber/unused-suppression"]);
    let unknown = "<!-- omnicaliber-disable omnicaliber/max-line -->\n\nText.\n";
    for rules in [&both, &alone] {
        let found = compare("a.md", unknown, rules).await?;
        assert_eq!(
            found.1.len(),
            if rules == &both { 2 } else { 1 },
            "{found:?}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn missing_reasons_match_the_cli() -> Result<(), String> {
    let rules = json!({"omnicaliber/suppression-reason": {}});
    for (path, comment) in [
        ("a.md", "<!-- omnicaliber-disable@ -->\n"),
        ("a.mdx", "{/* omnicaliber-disable@ */}\n"),
        ("a.mdx", "export const a = 1;\n// omnicaliber-disable@\n"),
        ("a.rs", "// omnicaliber-disable@\n"),
        ("a.py", "# <!-- omnicaliber-disable@ -->\n"),
        ("a.yaml", "# omnicaliber-disable@\na: 1\n"),
        ("a.toml", "# omnicaliber-disable@\na = 1\n"),
    ] {
        let found = compare(path, &comment.replace('@', ""), &rules).await?;
        assert_eq!(
            rules_found(&found),
            ["omnicaliber/suppression-reason"],
            "{path}"
        );
        let found = compare(path, &comment.replace('@', ": agreed"), &rules).await?;
        assert!(
            found.0.is_empty() && found.1.is_empty(),
            "{path}: {found:?}"
        );
    }
    Ok(())
}

#[test]
fn rules_that_need_a_document_fail_on_other_text() -> Result<(), String> {
    let config = policy(&json!({"omnicaliber/heading-increment": {}})).to_string();
    let result = lint_json("# One\n\n### Two\n", &config, &options("a.txt"))?;
    assert_eq!(result["findings"], json!([]));
    assert_eq!(result["coverage"][0]["status"], "incomplete", "{result}");
    assert!(lint_json("// One\n", &config, &options("a.rs")).is_err());
    let limit = policy(&json!({"omnicaliber/max-lines": {"options": {"max": 1}}})).to_string();
    let result =
        omnicaliber_browser::lint_extracted_json("1\n2\n", &limit, &RunOptions::default())?;
    assert_eq!(result["coverage"][0]["status"], "incomplete", "{result}");
    Ok(())
}

#[tokio::test]
async fn linked_source_rules_match_the_cli() -> Result<(), String> {
    let rules = json!({
        "omnicaliber/sync": {},
        "omnicaliber/todo-date": {"options": {"today": "2026-12-14"}},
        "omnicaliber/no-em-dash": {},
        "omnicaliber/unused-suppression": {}
    });
    let files = BTreeMap::from([("limits.json".to_owned(), r#"{"max": 20}"#.to_owned())]);
    let todo = "TODO(2020-01-01): remove this";
    let hidden = |form: &dyn Fn(&str) -> String, directive: &str| {
        format!("{}\n{}\n", form(directive), form(todo))
    };
    let html = |text: &str| format!("<!-- {text} -->");
    let mdx = |text: &str| format!("{{/* {text} */}}");
    let bare = "omnicaliber-disable-next-line";
    let named = "omnicaliber-disable-next-line omnicaliber/todo-date";
    let unused = "omnicaliber/unused-suppression";
    let date = "omnicaliber/todo-date";
    for (path, source, expected) in [
        ("a.md", format!("{}\n", html(todo)), vec![date]),
        ("a.mdx", format!("{}\n", mdx(todo)), vec![date]),
        // A directive that hid only a linked-source finding is in use.
        ("a.md", hidden(&html, bare), vec![]),
        ("a.mdx", hidden(&mdx, bare), vec![]),
        ("a.md", hidden(&html, named), vec![]),
        // Nothing to hide.
        ("a.md", format!("{}\nText.\n", html(bare)), vec![unused]),
        ("a.mdx", format!("{}\n\nText.\n", mdx(bare)), vec![unused]),
        ("a.md", format!("{}\nText.\n", html(named)), vec![unused]),
        // Only the first directive hides a TODO.
        (
            "a.ts",
            format!("// {named}\n// {todo}\n// {named}\nconst a = 1;\n"),
            vec![unused],
        ),
        (
            "a.ts",
            "// omnicaliber-sync: /limits.json#max\nconst max = 10;\n".to_owned(),
            vec!["omnicaliber/sync"],
        ),
    ] {
        let found = compare_beside(path, &source, &rules, &files).await?;
        assert_eq!(rules_found(&found), expected, "{path}: {source:?}");
        assert!(found.1.is_empty(), "{path}: {found:?}");
    }

    let sync = json!({"omnicaliber/sync": {}});
    for (directive, expected) in [
        ("# omnicaliber-disable-next-line omnicaliber/sync\n", vec![]),
        (
            "# <!-- omnicaliber-disable-next-line omnicaliber/sync -->\n",
            vec![],
        ),
        ("", vec!["omnicaliber/sync"]),
    ] {
        for (path, value) in [("a.toml", "max = 10"), ("a.yaml", "max: 10")] {
            let source = format!("{directive}# omnicaliber-sync: /limits.json#max\n{value}\n");
            let found = compare_beside(path, &source, &sync, &files).await?;
            assert_eq!(rules_found(&found), expected, "{path}: {source:?}");
            assert!(found.1.is_empty(), "{path}: {found:?}");
        }
    }

    // No rule can read the malformed file, so the file fails once.
    let found = compare_beside("a.mdx", "<Tab>\n", &rules, &files).await?;
    assert!(found.0.is_empty(), "{found:?}");
    assert_eq!(found.1.len(), 1, "{found:?}");
    Ok(())
}

#[tokio::test]
async fn front_matter_fields_are_explicit() -> Result<(), String> {
    let mut config = policy(&json!({"omnicaliber/no-em-dash":{}}));
    config["structured"] = json!({"front_matter_fields":["description"]});
    let source = "---\ntitle: a — b\ndescription: c — d\n---\nbody — text";
    for path in ["post.md", "post.mdx"] {
        let found = compare_config(path, source, config.clone(), &BTreeMap::new()).await?;
        assert_eq!(found.0.len(), 2, "{found:?}");
    }
    Ok(())
}
