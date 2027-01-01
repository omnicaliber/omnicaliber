//! Exercise the compiled CLI, including stdin and exit status.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
#[path = "../../tests/common/mod.rs"]
mod common;

use std::{
    io::{ErrorKind, Write},
    process::{Command, Output, Stdio},
};

/// The repository root. The binary now lives in the `omnicaliber-cli` crate,
/// so a test's working directory is that crate, not the repo. Running the CLI
/// from the repo root keeps config discovery (and relative fixture paths like
/// `examples/...`) resolving as they did before the crate split.
fn workspace_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn enable_dash_rule(root: &std::path::Path) {
    std::fs::write(
        root.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/no-em-dash":{}}}"#,
    )
    .unwrap();
}

fn run_with_input(command: &mut tokio::process::Command, input: &[u8]) -> Output {
    use tokio::io::AsyncWriteExt;

    let mut execute = || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let mut child = command
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .kill_on_drop(true)
                    .spawn()
                    .unwrap();
                let mut stdin = child.stdin.take().unwrap();
                tokio::time::timeout(std::time::Duration::from_secs(30), async move {
                    let write = async move {
                        if let Err(error) = stdin.write_all(input).await {
                            // Argument and configuration errors can exit before reading stdin.
                            assert_eq!(error.kind(), ErrorKind::BrokenPipe, "{error}");
                        }
                    };
                    let ((), output) = tokio::join!(write, child.wait_with_output());
                    output.unwrap()
                })
                .await
                .unwrap_or_else(|_| panic!("CLI timed out during piped input or output"))
            })
    };
    if tokio::runtime::Handle::try_current().is_ok() {
        std::thread::scope(|scope| scope.spawn(execute).join().unwrap())
    } else {
        execute()
    }
}

fn run(args: &[&str], input: &[u8]) -> Output {
    invoke_cli(&[&["check"][..], args].concat(), input)
}

fn invoke_cli(args: &[&str], input: &[u8]) -> Output {
    run_with_input(
        tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(workspace_root())
            .args(args),
        input,
    )
}

#[test]
fn remote_cache_requires_host_permission_unless_bypassed() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("omnicaliber.json5"),
        r#"{cache:{remote:"docs-1"},rules:{}}"#,
    )
    .unwrap();
    std::fs::write(dir.path().join("note.md"), "Plain text.").unwrap();
    let check = |options: &[&str]| {
        run_with_input(
            tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
                .current_dir(dir.path())
                .env_remove("OMNICALIBER_CACHE_DIR")
                .env_remove("OMNICALIBER_CACHE_NAMESPACE")
                .env_remove("OMNICALIBER_CACHE_ADAPTER")
                .arg("check")
                .args(options)
                .arg("note.md"),
            b"",
        )
    };
    let failed = check(&[]);
    assert_eq!(failed.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&failed.stderr).contains("OMNICALIBER_CACHE_ADAPTER"));
    assert!(check(&["--no-cache"]).status.success());
    let budget = workspace_root().join("examples/budget.json5");
    let plan = check(&["--plan", "--budget", budget.to_str().unwrap()]);
    assert!(
        plan.status.success(),
        "{}",
        String::from_utf8_lossy(&plan.stderr)
    );
    assert!(check(&["--cache-dir", "local"]).status.success());
    assert!(!dir.path().join(".omnicaliber-cache").exists());
}

#[cfg(unix)]
#[test]
fn remote_cache_publishes_only_with_permission_and_preserves_findings_on_failure() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("omnicaliber.json"),
        r#"{"cache":{"remote":"docs-1"},"rules":{"omnicaliber/no-em-dash":{}}}"#,
    )
    .unwrap();
    std::fs::write(root.join("note.md"), "One\u{2014}two.").unwrap();
    let adapter = root.join("adapter");
    std::fs::write(
        &adapter,
        r#"#!/bin/sh
set -eu
echo "$1 $2" >> calls
if [ "$1" = pull ]; then
  mkdir "$3/cache"
  echo ready
  cat >/dev/null
else
  exit 1
fi
"#,
    )
    .unwrap();
    std::fs::set_permissions(&adapter, std::fs::Permissions::from_mode(0o700)).unwrap();
    let check = |publish: bool| {
        let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        command
            .current_dir(root)
            .env_remove("OMNICALIBER_CACHE_DIR")
            .env_remove("OMNICALIBER_CACHE_NAMESPACE")
            .env_remove("OMNICALIBER_CACHE_PUBLISH")
            .env("OMNICALIBER_CACHE_ADAPTER", &adapter)
            .args(["check", "--output-format", "json", "note.md"]);
        if publish {
            command.env("OMNICALIBER_CACHE_PUBLISH", "1");
        }
        run_with_input(&mut command, b"")
    };
    let reader = check(false);
    assert!(
        reader.status.success(),
        "{}",
        String::from_utf8_lossy(&reader.stderr)
    );
    let writer = check(true);
    assert_eq!(writer.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&writer.stdout).contains("omnicaliber/no-em-dash"));
    assert!(String::from_utf8_lossy(&writer.stderr).contains("remote cache publish failed"));
    assert_eq!(
        std::fs::read_to_string(root.join("calls")).unwrap(),
        "pull docs-1\npull docs-1\npublish docs-1\n"
    );
    assert!(!root.join(".omnicaliber-cache").exists());
}

#[cfg(unix)]
fn install_cache_adapter(root: &std::path::Path) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = root.join("adapter");
    std::fs::write(
        &path,
        r#"#!/usr/bin/env python3
import json, shutil, sqlite3, sys
from pathlib import Path

operation, name, directory = sys.argv[1:]
cache = Path(directory) / "cache"
remote = Path("remote.json")
rows = json.loads(remote.read_text()) if remote.exists() else {}
views = Path("remote-views")
if operation == "pull":
    cache.mkdir()
    if Path("invalid").exists():
        rows = {k: v for k, v in rows.items() if v["answers"]["field-name"] == 0.49}
        for row in rows.values():
            row["answers"]["field-name"] = 1.5
    if views.exists():
        shutil.copytree(views, cache / "views")
    print("ready", flush=True)
    for line in sys.stdin:
        print(json.dumps([[k, rows.get(k)] for k in json.loads(line)]), flush=True)
    sys.exit(int(Path("fail-shutdown").exists()))
elif operation == "publish":
    with sqlite3.connect(cache / "decisions.sqlite3") as db:
        staged = dict(db.execute("SELECT key,value FROM decisions_v1"))
    inserted = len(staged.keys() - rows.keys())
    rows.update({key: json.loads(value) for key, value in staged.items()})
    remote.write_text(json.dumps(rows))
    shutil.copytree(cache / "views", views, dirs_exist_ok=True)
    print(json.dumps(dict(inserted=inserted, existing=len(staged)-inserted)))
else:
    sys.exit(1)
"#,
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    path
}

#[cfg(unix)]
async fn check_member_names(
    mut command: tokio::process::Command,
    listener: &tokio::net::TcpListener,
    expected: &[&str],
) -> Output {
    use serde_json::json;
    use tokio::{
        io::AsyncWriteExt,
        time::{Duration, timeout},
    };

    let mut calls = Vec::new();
    let serve = async {
        loop {
            let (mut stream, request) = read_decision_request(listener).await;
            let field = request["state"]["name"].as_str().unwrap();
            calls.push(field.to_owned());
            let (status, score) = match field {
                "first" => ("200 OK", 0.95),
                "second" => ("200 OK", 0.49),
                "third" => ("400 Bad Request", 0.0),
                _ => panic!("unexpected field {field}"),
            };
            let body = json!({"answers":{"field-name":{"type":"noul","noul":score}}}).to_string();
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(response.as_bytes()).await.unwrap();
        }
    };
    let output = timeout(Duration::from_secs(20), async {
        tokio::select! { result = command.output() => result, () = serve => unreachable!() }
    })
    .await
    .unwrap();
    let output = output.unwrap();
    calls.sort();
    assert_eq!(calls, expected);
    output
}

#[cfg(unix)]
fn assert_partial_members(output: &Output, invalid: bool) {
    use serde_json::Value;
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let run: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(run["completion"], "partial", "{run}");
    let item = &run["artifacts"][0];
    assert_eq!(item["findings"][0]["confidence"], 0.95, "{item}");
    let failures = item["failures"].as_array().unwrap();
    if invalid {
        assert!(
            item["failures"]
                .to_string()
                .contains("invalid decision cache entry"),
            "{item}"
        );
    } else {
        assert!(
            failures
                .iter()
                .any(|f| f["status"] == "inconclusive" && f["detail"] == "score 0.490"),
            "{item}"
        );
    }
    assert!(
        failures
            .iter()
            .any(|f| f["status"] == "failed" && f["message"].as_str().unwrap().contains("400")),
        "{item}"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn partial_checks_reuse_decisions_and_views() {
    use serde_json::{Value, json};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let adapter = install_cache_adapter(root);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/decisions", listener.local_addr().unwrap());
    let policy = json!({"cache":{"remote":"ci"},
        "decisions":{"endpoint":endpoint,"model":"typesafe/jev-latest","max_retries":0},
        "rules":{"omnicaliber/member-names":{}, "omnicaliber/no-em-dash":{}}});
    let budget = json!({"source":"mock","budget_usd":5,"models":{"typesafe/jev-latest":{
        "per_request":1,"input_per_million":0,"output_per_million":0,"bytes_per_token":4,"output_tokens":0}}});
    std::fs::write(root.join("omnicaliber.json"), policy.to_string()).unwrap();
    std::fs::write(root.join("budget.json"), budget.to_string()).unwrap();
    std::fs::write(root.join("note.md"), "Some text.").unwrap();
    std::fs::write(
        root.join("item.rs"),
        "pub struct Item { pub first: u8, pub second: u8, pub third: u8 }",
    )
    .unwrap();

    for (mode, hits) in [
        ("local", 0),
        ("local", 2),
        ("shutdown", 0),
        ("remote", 0),
        ("remote", 2),
        ("invalid", 0),
    ] {
        let local = mode == "local";
        if mode == "shutdown" {
            std::fs::write(root.join("fail-shutdown"), "").unwrap();
        }
        let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        command
            .current_dir(root)
            .env_remove("OMNICALIBER_CACHE_DIR")
            .env_remove("OMNICALIBER_CACHE_NAMESPACE")
            .env("OMNICALIBER_CACHE_ADAPTER", &adapter)
            .env("OMNICALIBER_CACHE_PUBLISH", "1")
            .env("OPENROUTER_API_KEY", "mock")
            .args([
                "check",
                "--no-env-file",
                "--budget",
                "budget.json",
                "--accounting-report",
                "report.json",
                "--output-format",
                "json",
                "item.rs",
                "note.md",
            ])
            .kill_on_drop(true);
        if local {
            command.args(["--cache-dir", "local"]);
        } else {
            command.arg("--require-remote");
        }
        let expected: &[&str] = if mode == "invalid" {
            std::fs::write(root.join("invalid"), "").unwrap();
            &["first", "third"]
        } else {
            &["first", "second", "third"][hits..]
        };
        let output = check_member_names(command, &listener, expected).await;
        let report: Value =
            serde_json::from_slice(&std::fs::read(root.join("report.json")).unwrap()).unwrap();
        assert_partial_members(&output, mode == "invalid");
        if mode == "invalid" {
            assert_eq!(report["publication"]["status"], "skipped");
            assert!(String::from_utf8_lossy(&output.stderr).contains("remote cache lookup failed"));
            continue;
        }
        assert_eq!(report["entries"].as_array().unwrap().len(), 3 - hits);
        assert_eq!(report["cache_savings"]["hits"], hits);
        assert_eq!(report["cache_savings"]["misses"], 3 - hits);
        assert_eq!(report["view_cache"]["hits"].as_u64().unwrap() > 0, hits > 0);
        if mode == "shutdown" {
            assert_eq!(report["publication"]["status"], "skipped");
            assert!(!root.join("remote.json").exists());
            assert!(String::from_utf8_lossy(&output.stderr).contains("remote cache lookup failed"));
            std::fs::remove_file(root.join("fail-shutdown")).unwrap();
        } else if !local {
            assert_eq!(
                report["publication"],
                json!({"status":"published","inserted":2-hits,"existing":0})
            );
        }
    }
}

#[cfg(unix)]
fn check_access_and_lookup(root: &std::path::Path, run: impl Fn(&[&str], &str, &str) -> Output) {
    for flag in [
        "--require-complete=team/check",
        "--min-worker-targets=team/check=1",
        "--error-on=ineligible-rule",
    ] {
        let rejected = run(&["--cache-access", "reader", flag], "0", "");
        assert_eq!(rejected.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&rejected.stderr).contains("cannot enforce rule coverage"));
        assert!(!root.join("probed").exists());
    }
    let reader = run(&["--cache-access", "reader"], "0", "");
    assert!(root.join("probed").exists());
    assert!(reader.status.success(), "{:?}", reader.stderr);
    for (code, reason) in [("10", "denied"), ("11", "connectivity"), ("0", "unknown")] {
        let failed = run(&["--cache-access", "publisher"], code, "");
        assert_eq!(failed.status.code(), Some(2));
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&failed.stdout).unwrap()["reason"],
            reason
        );
    }
    let budget = workspace_root().join("examples/budget.json5");
    let lookup = [
        "--cache-only",
        "--budget",
        budget.to_str().unwrap(),
        "--accounting-report",
        "lookup.json",
        "note.md",
    ];
    let failed = run(&lookup, "pull", "");
    assert_eq!(failed.status.code(), Some(2));
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&failed.stdout).unwrap(),
        serde_json::json!({"cache_only":"failed","reason":"pull_failed"})
    );
    assert!(!root.join("lookup.json").exists());
    let mut bypass = lookup.to_vec();
    bypass.push("--no-cache");
    let mut bad_report = lookup;
    bad_report[4] = ".";
    let mut collision = lookup;
    collision[4] = "note.md";
    for (options, code, reason) in [
        (bypass.as_slice(), "0", "remote_bypassed"),
        (&bad_report, "0", "report_failed"),
        (&collision, "0", "report_failed"),
        (&lookup, "policy", "check_failed"),
        (&lookup, "shutdown", "lookup_failed"),
    ] {
        let rejected = run(options, code, "");
        assert_eq!(rejected.status.code(), Some(2), "{reason}");
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&rejected.stdout).unwrap(),
            serde_json::json!({"cache_only":"failed","reason":reason})
        );
    }
    assert_eq!(
        std::fs::read_to_string(root.join("note.md")).unwrap(),
        "private text"
    );
    let complete = run(&lookup, "0", "");
    assert!(complete.status.success(), "{:?}", complete.stderr);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&complete.stdout).unwrap(),
        serde_json::json!({"cache_only":"complete","reason":null})
    );
}

#[cfg(unix)]
#[test]
fn remote_cache_automation_uses_only_protocol_data() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("omnicaliber.json"),
        r#"{"cache":{"remote":"ci"},"rules":{}}"#,
    )
    .unwrap();
    std::fs::write(root.join("note.md"), "private text").unwrap();
    let adapter = root.join("adapter");
    std::fs::write(
        &adapter,
        r#"#!/bin/sh
echo 'secret, error!' >&2
case "$1" in
probe-reader) touch probed; echo allowed ;;
probe-publisher) exit "$CODE" ;;
pull)
    [ "$CODE" != pull ] || exit 1
    mkdir "$3/cache"; echo ready; cat >/dev/null
    [ "$CODE" != shutdown ] || exit 1 ;;
publish) printf '%s' "$REPLY"; exit "$CODE" ;;
esac
"#,
    )
    .unwrap();
    std::fs::set_permissions(&adapter, std::fs::Permissions::from_mode(0o700)).unwrap();
    let run = |args: &[&str], code: &str, reply: &str| {
        let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        if code == "policy" {
            command.env(
                "OMNICALIBER_PLUGIN_POLICY",
                root.join("secret-missing.json"),
            );
        }
        let output = run_with_input(
            command
                .current_dir(root)
                .env_remove("OMNICALIBER_CACHE_DIR")
                .env_remove("OMNICALIBER_CACHE_NAMESPACE")
                .env("OMNICALIBER_CACHE_ADAPTER", &adapter)
                .env("OMNICALIBER_CACHE_PUBLISH", "1")
                .env("CODE", code)
                .env("REPLY", reply)
                .arg("check")
                .args(args),
            b"",
        );
        assert!(!String::from_utf8_lossy(&output.stderr).contains("secret"));
        output
    };
    check_access_and_lookup(root, run);
    let budget = workspace_root().join("examples/budget.json5");
    for (code, reply, status) in [
        ("0", r#"{"inserted":0,"existing":0}"#, "published"),
        ("0", r#"{"inserted":1,"existing":2}"#, "published"),
        ("0", "", "missing_receipt"),
        ("0", "[0,0]", "invalid_receipt"),
        ("0", r#"{"inserted":-1,"existing":0}"#, "invalid_receipt"),
        ("1", "secret", "failed"),
    ] {
        let output = run(
            &[
                "--budget",
                budget.to_str().unwrap(),
                "--accounting-report",
                "report.json",
                "note.md",
            ],
            code,
            reply,
        );
        assert_eq!(
            output.status.success(),
            status == "published",
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(root.join("report.json")).unwrap()).unwrap();
        assert_eq!(json["reader"]["status"], "complete");
        assert_eq!(json["publication"]["status"], status);
        assert_eq!(json["entries"], serde_json::json!([]));
        if status == "published" {
            let receipt: serde_json::Value = serde_json::from_str(reply).unwrap();
            assert_eq!(json["publication"]["existing"], receipt["existing"]);
        }
    }
    for bypass in ["--cache-dir=local", "--no-cache", "--worktree-cache=local"] {
        let rejected = run(&["--require-remote", bypass, "note.md"], "0", "");
        assert_eq!(rejected.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&rejected.stderr).contains("remote_bypassed"));
    }
    std::fs::remove_file(&adapter).unwrap();
    let missing = run(&["--cache-access", "reader"], "0", "");
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&missing.stdout).unwrap()["reason"],
        "startup"
    );
}

#[test]
fn piped_input_drains_output_while_writing() {
    let input = vec![b'x'; 1024 * 1024];
    let output = run_with_input(
        tokio::process::Command::new("python3").args([
            "-c",
            "import sys
sys.stdout.buffer.write(b'x' * 1048576)
sys.stdout.flush()
sys.exit(len(sys.stdin.buffer.read()) != 1048576)",
        ]),
        &input,
    );
    assert!(output.status.success(), "{:?}", output.stderr);
    assert_eq!(output.stdout.len(), input.len());
}

#[test]
fn argument_errors_preserve_diagnostics_when_stdin_is_closed_early() {
    // Exceed pipe capacity so the write cannot finish before the CLI exits.
    let result = run(&["--bogus", "-"], &vec![b'x'; 1024 * 1024]);
    assert_eq!(result.status.code(), Some(2));
    assert!(
        String::from_utf8(result.stderr)
            .unwrap()
            .contains("--bogus")
    );
}

#[test]
fn stdin_and_exit_codes() {
    assert_eq!(run(&["-"], b"clean prose").status.code(), Some(0));
    // Run from the crate root, so the CLI discovers this repo's own
    // omnicaliber.json, which overrides omnicaliber/no-em-dash to `error`; the catalog
    // default (`warning`) would instead report the finding and exit 0.
    let result = run(&["-"], "café&mdash;tea".as_bytes());
    assert_eq!(result.status.code(), Some(1));
    let output = String::from_utf8(result.stdout).unwrap();
    assert!(output.contains("-:1:6: error: omnicaliber/no-em-dash:"));
    assert!(output.contains("  \"&mdash;\"\n"));
    for args in [
        vec!["--rule", "typo", "-"],
        vec!["--config", "missing.json", "-"],
        vec!["--rule"],
        vec!["--bogus"],
        vec!["-", "-"],
        vec![],
    ] {
        assert_eq!(run(&args, b"").status.code(), Some(2), "{args:?}");
    }
    assert_eq!(run(&["-"], &[0xff]).status.code(), Some(2));
}

#[test]
fn collection_uniqueness_exit_codes_and_related_records() {
    let args = [
        "--config",
        "examples/structured-unique.json",
        "--format",
        "jsonl",
        "-",
    ];
    for (source, status) in [
        ("", 0),
        ("{\"sku\":\"a\"}\n{\"sku\":\"b\"}", 0),
        ("{\"sku\":\"a\"}\n{\"sku\":\"a\"}", 1),
        ("{\"sku\":\"a\"}\nbroken\n{\"sku\":\"a\"}", 2),
        ("{}", 2),
    ] {
        let output = run(&args, source.as_bytes());
        assert_eq!(
            output.status.code(),
            Some(status),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        if source.contains("broken") || status == 1 {
            let stdout = String::from_utf8(output.stdout).unwrap();
            assert!(stdout.contains("omnicaliber/unique-values:"));
            // The finding and its related record each name their field.
            assert_eq!(stdout.matches("field \"/sku\"").count(), 2, "{stdout}");
        }
    }
    let output = run(
        &[
            "--config",
            "examples/structured-unique.json",
            "examples/structured/products.jsonl",
        ],
        b"",
    );
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn structured_rules_suggest_selecting_the_items_of_a_root_list() {
    let directory = tempfile::tempdir().unwrap();
    let list = directory.path().join("l.yaml");
    std::fs::write(&list, "- id: 1\n- id: 2\n").unwrap();
    let config = directory.path().join("omnicaliber.json");
    let bounds = serde_json::json!({"bounds": {"lower": "$.id", "upper": "$.id"}});
    for (rule, options) in [
        (
            "omnicaliber/unique-values",
            serde_json::json!({"unique": {"key": "$.id"}}),
        ),
        ("omnicaliber/numeric-bound", bounds.clone()),
        ("omnicaliber/date-interval", bounds),
    ] {
        let mut settings = serde_json::json!({"rules": {rule: {"options": options}}});
        std::fs::write(&config, settings.to_string()).unwrap();
        let args = ["--config", config.to_str().unwrap(), list.to_str().unwrap()];
        let output = run(&args, b"");
        assert_eq!(output.status.code(), Some(2));
        let stderr = String::from_utf8(output.stderr).unwrap();
        let expected = format!(
            "l.yaml: {rule}: the document: $.id is missing. Its root is a list, \
             so set structured.records to \"$[*]\" to check each item.\n"
        );
        assert!(stderr.contains(&expected), "{stderr}");
        assert_eq!(stderr.matches(rule).count(), 1, "{stderr}");

        settings["structured"] = serde_json::json!({"records": "$[*]"});
        std::fs::write(&config, settings.to_string()).unwrap();
        let output = run(&args, b"");
        let stderr = String::from_utf8(output.stderr).unwrap();
        // The items hold numbers, so only the date rule still can't check them.
        if rule == "omnicaliber/date-interval" {
            assert_eq!(output.status.code(), Some(2));
            let expected = format!("{rule}: record \"/1\": $.id: expected a date string\n");
            assert!(stderr.contains(&expected), "{stderr}");
        } else {
            assert_eq!(output.status.code(), Some(0), "{stderr}");
        }
    }
}

#[test]
fn rule_coverage_distinguishes_empty_skipped_checked_and_incomplete() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let config = root.join("rules.json");
    let id = "omnicaliber/no-em-dash";
    let scan = |paths: &[&str], code| {
        let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        command.arg("check");
        command
            .current_dir(root)
            .args([
                "--no-env-file",
                "--config",
                "rules.json",
                "--rule-coverage",
                "--output-format",
                "json",
            ])
            .args(paths);
        let output = run_with_input(&mut command, b"");
        assert_eq!(output.status.code(), Some(code), "{output:?}");
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    let mut settings = common::only(serde_json::json!({"rules": {id: {"severity": "error"}}}));
    std::fs::write(&config, settings.to_string()).unwrap();
    std::fs::write(root.join("a.json"), "[]").unwrap();
    std::fs::write(root.join("b.json"), "[]").unwrap();
    std::fs::write(root.join("clean.md"), "Text.").unwrap();
    std::fs::write(root.join("code.rs"), "fn main() {}").unwrap();
    assert_eq!(
        scan(&["code.rs"], 0)["rule_coverage"][id]["status"],
        "empty"
    );
    std::fs::write(root.join("code.rs"), "// Clean text.").unwrap();
    assert_eq!(
        scan(&["code.rs"], 0)["rule_coverage"][id]["status"],
        "checked"
    );
    std::fs::write(root.join("unknown.xyzzy"), "Text").unwrap();
    let failed = scan(&["a.json", "unknown.xyzzy"], 2);
    assert_eq!(failed["rule_coverage"][id]["status"], "incomplete");
    assert_eq!(failed["rule_coverage"][id]["skipped"], 1);
    let skipped = scan(&["a.json", "b.json"], 0);
    let rows = &skipped["rule_coverage"];
    assert_eq!(rows.as_object().unwrap().len(), 1);
    assert_eq!(rows[id]["status"], "skipped");
    assert_eq!(rows[id]["skipped"], 2);
    let mixed = scan(&["a.json", "b.json", "clean.md"], 0);
    assert_eq!(mixed["rule_coverage"][id]["status"], "checked");
    assert_eq!(mixed["rule_coverage"][id]["completed"], 1);
    assert_eq!(mixed["rule_coverage"][id]["skipped"], 2);

    settings["structured"] = serde_json::json!({"records": "$[*]", "fields": ["$.title"]});
    std::fs::write(&config, settings.to_string()).unwrap();
    assert_eq!(scan(&["a.json"], 0)["rule_coverage"][id]["status"], "empty");
    scan(&["--error-on", "ineligible-rule", "a.json"], 0);
    scan(&["--require-complete", id, "a.json"], 2);
    std::fs::write(root.join("a.json"), r#"[{"title":"Clean"}]"#).unwrap();
    assert_eq!(
        scan(&["a.json"], 0)["rule_coverage"][id]["status"],
        "checked"
    );
    std::fs::write(root.join("b.json"), r#"[{"other":"Text"}]"#).unwrap();
    let partial = scan(&["a.json", "b.json"], 2);
    assert_eq!(partial["rule_coverage"][id]["status"], "incomplete");
    assert_eq!(partial["rule_coverage"][id]["completed"], 1);
    assert_eq!(partial["rule_coverage"][id]["incomplete"], 1);
    std::fs::write(
        root.join("a.md"),
        "<!-- omnicaliber-disable-next-line omnicaliber/no-em-dash -->\nA \u{2014} B.",
    )
    .unwrap();
    let hidden = scan(&["a.md"], 0);
    assert_eq!(hidden["artifacts"][0]["findings"], serde_json::json!([]));
    assert_eq!(hidden["rule_coverage"][id]["status"], "checked");
    std::fs::write(root.join("a.md"), "A \u{2014} B.").unwrap();
    scan(&["--write-baseline", "baseline.json", "a.md"], 0);
    let accepted = scan(&["--baseline", "baseline.json", "a.md"], 0);
    assert_eq!(accepted["rule_coverage"][id]["status"], "checked");
    let quiet = scan(&["--quiet", "--baseline", "baseline.json", "a.md"], 0);
    assert_eq!(
        quiet["artifacts"][0]["comparison"]["matches"][0]["accepted"],
        true
    );
    assert_eq!(quiet["rule_coverage"], accepted["rule_coverage"]);
    settings["overrides"] = serde_json::json!([
        {"files": ["a.md"], "rules": {id: {"enabled": false}}},
        {"files": ["other.md"], "rules": {"omnicaliber/heading-increment": {"enabled": true}}}
    ]);
    std::fs::write(&config, settings.to_string()).unwrap();
    assert_eq!(scan(&["a.md"], 0)["rule_coverage"], serde_json::json!({}));
}

#[test]
fn a_structured_field_that_matches_nothing_exits_2() {
    let directory = tempfile::tempdir().unwrap();
    let config = directory.path().join("omnicaliber.json");
    let titled = directory.path().join("titled.json");
    let untitled = directory.path().join("untitled.json");
    std::fs::write(&titled, r#"[{"title":"one — two"}]"#).unwrap();
    std::fs::write(&untitled, r#"[{"name":"b"}]"#).unwrap();
    let mut settings = serde_json::json!({
        "structured": {"fields": ["$.title"]},
        "rules": {"omnicaliber/no-em-dash": {"severity": "error"}},
    });
    std::fs::write(&config, settings.to_string()).unwrap();
    let config = config.to_str().unwrap();
    let output = run(&["--config", config, titled.to_str().unwrap()], b"");
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains(
            "titled.json: omnicaliber/no-em-dash: the document: field selector $.title matched \
             no values. Its root is a list, so set structured.records to \"$[*]\" to check each \
             item.\n"
        ),
        "{stderr}"
    );

    settings["structured"]["records"] = "$[*]".into();
    std::fs::write(config, settings.to_string()).unwrap();
    let output = run(&["--config", config, titled.to_str().unwrap()], b"");
    assert_eq!(output.status.code(), Some(1));
    // Each file is checked on its own, and the other file's finding is kept.
    let output = run(
        &[
            "--config",
            config,
            titled.to_str().unwrap(),
            untitled.to_str().unwrap(),
        ],
        b"",
    );
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .contains("omnicaliber/no-em-dash")
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("untitled.json: omnicaliber/no-em-dash: record \"/0\": field selector"),
        "{stderr}"
    );
}

#[test]
fn a_structured_records_path_that_does_not_exist_exits_2() {
    let directory = tempfile::tempdir().unwrap();
    let config = directory.path().join("omnicaliber.json");
    let file = directory.path().join("t.json");
    std::fs::write(&file, r#"{"items":[{"title":"one — two"}]}"#).unwrap();
    for (records, status) in [("$.items[*]", 1), ("$.entries[*]", 2)] {
        let settings = serde_json::json!({
            "structured": {"records": records, "fields": ["$.title"]},
            "rules": {"omnicaliber/no-em-dash": {"severity": "error"}},
        });
        std::fs::write(&config, settings.to_string()).unwrap();
        let args = ["--config", config.to_str().unwrap(), file.to_str().unwrap()];
        let output = run(&args, b"");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert_eq!(output.status.code(), Some(status), "{stderr}");
        let expected = "t.json: omnicaliber/no-em-dash: record selector $.entries[*] matched no \
                        records, because $.entries does not exist\n";
        assert_eq!(stderr.contains(expected), status == 2, "{stderr}");
    }
}

#[test]
fn structured_bounds_distinguish_clean_violations_and_incomplete_evaluation() {
    let args = [
        "--config",
        "examples/structured-bounds.json",
        "--rule",
        "omnicaliber/numeric-bound",
        "--format",
        "jsonl",
        "-",
    ];
    for (source, status) in [
        (r#"{"lower":0,"upper":1}"#, 0),
        (r#"{"lower":2,"upper":1}"#, 1),
        (r#"{"lower":"bad","upper":1}"#, 2),
        (r#"{"upper":1}"#, 2),
    ] {
        let output = run(&args, source.as_bytes());
        assert_eq!(
            output.status.code(),
            Some(status),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        if status == 1 {
            let stdout = String::from_utf8(output.stdout).unwrap();
            assert!(stdout.contains("field \"/lower\""), "{stdout}");
            assert!(stdout.contains("field \"/upper\""), "{stdout}");
        }
    }
    let mixed = run(
        &args,
        b"{\"lower\":2,\"upper\":1}\n{\"lower\":\"bad\",\"upper\":1}\n{\"lower\":3,\"upper\":1}\n",
    );
    assert_eq!(mixed.status.code(), Some(2));
    let stdout = String::from_utf8(mixed.stdout).unwrap();
    assert_eq!(stdout.matches("omnicaliber/numeric-bound:").count(), 2);
    let stderr = String::from_utf8(mixed.stderr).unwrap();
    assert!(
        stderr.contains(": omnicaliber/numeric-bound: record at JSONL line 2: $.lower: expected"),
        "{stderr}"
    );
    assert_eq!(stderr.matches("omnicaliber/numeric-bound").count(), 1);
    let output = run(
        &[
            "--config",
            "examples/structured-bounds.json",
            "examples/structured/bounds.jsonl",
        ],
        b"",
    );
    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("omnicaliber/numeric-bound:"));
    assert!(stdout.contains("omnicaliber/date-interval:"));
}

#[test]
fn selection_and_multiple_files() {
    let result = run(
        &[
            "--config",
            "examples/omnicaliber.json",
            "--rule",
            "omnicaliber/em-dash-frequency",
            "--rule",
            "omnicaliber/em-dash-frequency",
            "-",
        ],
        "one—two".as_bytes(),
    );
    assert_eq!(result.status.code(), Some(0));
    let output = String::from_utf8(result.stdout).unwrap();
    assert!(!output.contains("omnicaliber/no-em-dash"));
    assert_eq!(output.matches("omnicaliber/em-dash-frequency:").count(), 1);
    let result = run(
        &[
            "--config",
            "examples/omnicaliber.json",
            "--rule",
            "omnicaliber/no-em-dash,omnicaliber/em-dash-frequency",
            "-",
            "examples/em-dashes.md",
        ],
        "one—two".as_bytes(),
    );
    assert_eq!(result.status.code(), Some(0));
    assert!(
        String::from_utf8(result.stdout)
            .unwrap()
            .contains("examples/em-dashes.md:")
    );
    assert_eq!(
        run(&["missing.md", "examples/em-dashes.md"], b"")
            .status
            .code(),
        Some(2)
    );
    assert_eq!(run(&["--help"], b"").status.code(), Some(0));
    assert!(
        String::from_utf8(invoke_cli(&["rule", "list"], b"").stdout)
            .unwrap()
            .contains("omnicaliber/em-dash-frequency")
    );
}

#[test]
fn discovers_configuration_in_working_directory() {
    let directory = std::env::temp_dir().join(format!("omnicaliber-config-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("omnicaliber.json"), r#"{"rules":{}}"#).unwrap();
    std::fs::write(directory.join("input.md"), "one—two").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(&directory)
        .arg("input.md")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    std::fs::write(directory.join("omnicaliber.json"), "invalid json").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(&directory)
        .arg("input.md")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn clap_help_version_and_option_validation() {
    let root = String::from_utf8(invoke_cli(&["--help"], b"").stdout).unwrap();
    assert!(root.contains("check FILE") && root.contains("rule explain"));
    assert!(!root.contains("--fix"));
    let help = run(&["--help"], b"");
    assert_eq!(help.status.code(), Some(0));
    let help = String::from_utf8(help.stdout).unwrap();
    for option in ["--config", "--rule", "--fix"] {
        assert!(help.contains(option));
    }
    let (_, strict) = help.split_once("--error-on <WARNING>").unwrap();
    let strict = strict.split("--").next().unwrap();
    assert!(strict.contains("command.outcome"));
    assert!(strict.contains("#read-a-json-report-in-ci"));
    let version = invoke_cli(&["--version"], b"");
    assert_eq!(version.status.code(), Some(0));
    assert!(
        String::from_utf8(version.stdout)
            .unwrap()
            .contains(env!("CARGO_PKG_VERSION"))
    );
    for args in [
        vec!["--error-on", "all", "."],
        vec!["--error-on-skipped-symlinks", "."],
        vec!["--error-on-unmatched-overrides", "."],
        vec!["--git-baseline", "HEAD", "."],
        vec!["--estimate-reuse-from", "HEAD", "."],
        vec!["--selection", "configured", "-"],
        vec!["--selection", "strict", "-"],
        vec![
            "--selection",
            "unknown",
            "--rule",
            "omnicaliber/no-em-dash",
            "-",
        ],
        vec!["--only-enabled", "--rule", "omnicaliber/no-em-dash", "-"],
        vec!["--rule=", "-"],
        vec!["--rule=omnicaliber/no-em-dash,", "-"],
        vec!["--config", "--rule", "omnicaliber/no-em-dash", "-"],
        vec!["--config=a.json", "--config=b.json", "-"],
    ] {
        let result = run(&args, b"");
        assert_eq!(result.status.code(), Some(2), "{args:?}");
        assert!(String::from_utf8(result.stderr).unwrap().contains("error:"));
    }
    let result = run(
        &[
            "--config=examples/omnicaliber.json",
            "--rule=omnicaliber/em-dash-frequency",
            "--",
            "-",
        ],
        "one—two".as_bytes(),
    );
    assert_eq!(result.status.code(), Some(0));
    assert!(
        !String::from_utf8(result.stdout)
            .unwrap()
            .contains("omnicaliber/no-em-dash:")
    );
}

#[test]
fn dotenv_is_local_explicit_and_overridden_by_shell() {
    let directory = std::env::temp_dir().join(format!("omnicaliber-env-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/unslop-decision-model":{}}}"#,
    )
    .unwrap();
    std::fs::write(directory.join("input.md"), "A sentence.").unwrap();
    std::fs::write(directory.join(".env"), "OPENROUTER_API_KEY=\n").unwrap();
    std::fs::write(
        directory.join("custom.env"),
        "OPENROUTER_API_KEY=\"bad\\nkey\"\n",
    )
    .unwrap();
    let invoke = |args: &[&str], shell_key: Option<&str>| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        cmd.arg("check");
        cmd.current_dir(&directory)
            .env_remove("OPENROUTER_API_KEY")
            .args(args)
            .arg("input.md");
        if let Some(key) = shell_key {
            cmd.env("OPENROUTER_API_KEY", key);
        }
        let output = cmd.output().unwrap();
        assert_eq!(output.status.code(), Some(2));
        String::from_utf8(output.stderr).unwrap()
    };
    assert!(invoke(&[], None).contains("OPENROUTER_API_KEY is required"));
    assert!(invoke(&["--env-file", "custom.env"], None).contains("invalid OPENROUTER_API_KEY"));
    assert!(
        invoke(&["--env-file", "custom.env"], Some("")).contains("OPENROUTER_API_KEY is required")
    );
    assert!(invoke(&["--env-file", "missing.env"], None).contains("cannot read dotenv file"));
    std::fs::write(directory.join(".env"), "invalid dotenv syntax!").unwrap();
    assert!(invoke(&[], None).contains("invalid dotenv syntax"));
    assert!(invoke(&["--no-env-file"], None).contains("OPENROUTER_API_KEY is required"));
    std::fs::write(
        directory.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/no-em-dash":{}}}"#,
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(&directory)
        .arg("input.md")
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(0),
        "local rules do not load credentials"
    );
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn media_finalization_preserves_coverage_and_text_baselines() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let config = root.join("omnicaliber.json5");
    let baseline = root.join("base.json");
    std::fs::write(root.join("note.md"), "# Title\n\n### Details\n").unwrap();
    resvg::tiny_skia::Pixmap::new(8, 4)
        .unwrap()
        .save_png(root.join("image.png"))
        .unwrap();
    let media = [
        "image.png",
        "photo.jpg",
        "guide.pdf",
        "note.docx",
        "speech.wav",
    ];
    for path in &media[1..] {
        std::fs::write(root.join(path), b"no extractor should read this").unwrap();
    }
    std::fs::write(&config, "{rules: {'omnicaliber/no-em-dash': {enabled: false}, 'omnicaliber/heading-increment': {severity: 'error'}}}").unwrap();
    let invoke = |args: &[&str], code| {
        let result = run_with_input(
            tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
                .current_dir(root)
                .args(["check", "--no-env-file"])
                .args(args),
            &[],
        );
        assert_eq!(result.status.code(), Some(code), "{result:?}");
        result
    };
    invoke(&["--write-baseline", "base.json", "."], 0);
    let original = std::fs::read(&baseline).unwrap();
    let recorded: serde_json::Value = serde_json::from_slice(&original).unwrap();
    let entries = recorded["entries"].as_object().unwrap();
    assert_eq!(entries.len(), 1);
    assert!(entries.contains_key("note.md"));
    let matched = invoke(&["--baseline", "base.json", "."], 0);
    assert_eq!(matched.stdout, b"");
    let mut args = vec![
        "--baseline",
        "base.json",
        "--rule-coverage",
        "--output-format",
        "json",
    ];
    args.extend(media);
    let coverage: serde_json::Value = serde_json::from_slice(&invoke(&args, 0).stdout).unwrap();
    assert_eq!(
        coverage["rule_coverage"]["omnicaliber/unused-suppression"]["completed"],
        media.len()
    );

    for (rules, path) in [
        ("{'omnicaliber/no-em-dash': {}}", "image.png"),
        (
            "{'omnicaliber/no-em-dash': {enabled: false}, 'omnicaliber/image-visual-decision-model': {}}",
            "image.png",
        ),
        (
            "{'omnicaliber/no-em-dash': {enabled: false}, 'omnicaliber/unused-suppression': {derivations: ['pdf-rendered-pages', 'image-ocr']}}",
            "guide.pdf",
        ),
    ] {
        std::fs::write(&config, format!("{{rules: {rules}}}")).unwrap();
        for flag in ["--baseline", "--write-baseline"] {
            let failure = invoke(&[flag, "base.json", path], 2);
            let error = String::from_utf8_lossy(&failure.stderr);
            assert!(
                error.contains(&format!("{path}: baselines are not supported")),
                "{error}"
            );
            assert_eq!(std::fs::read(&baseline).unwrap(), original);
        }
    }
}

#[test]
fn baselines_allow_media_only_when_selection_skips_it() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::write(root.join("note.md"), "# Title\n\n### Details\n").unwrap();
    std::fs::write(root.join("guide.pdf"), b"%PDF-").unwrap();
    std::fs::write(
        root.join("omnicaliber.json5"),
        "{rules: {'omnicaliber/heading-increment': {severity: 'error'}, 'omnicaliber/pdf-title-required': {}}}",
    )
    .unwrap();
    let invoke = |rule: &str, flags: &[&str], code| {
        let result = run_with_input(
            tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
                .current_dir(root)
                .args(["check", "--rule", rule])
                .args(flags)
                .arg("."),
            &[],
        );
        assert_eq!(result.status.code(), Some(code), "{result:?}");
        result
    };
    let headings = "omnicaliber/heading-increment";
    let finding = invoke(headings, &[], 1);
    assert!(String::from_utf8_lossy(&finding.stdout).contains(headings));
    invoke(headings, &["--write-baseline", "base.json"], 0);
    let baseline = root.join("base.json");
    let original = std::fs::read(&baseline).unwrap();
    let recorded: serde_json::Value = serde_json::from_slice(&original).unwrap();
    let entries = recorded["entries"].as_object().unwrap();
    assert_eq!(entries.len(), 1);
    assert!(entries.contains_key("note.md"));
    let matched = invoke(headings, &["--baseline", "base.json"], 0);
    assert_eq!(matched.stdout, b"");

    for flag in ["--baseline", "--write-baseline"] {
        for (selection, reason) in [
            (
                "omnicaliber/heading-increment,omnicaliber/pdf-title-required",
                "guide.pdf: baselines are not supported",
            ),
            ("omnicaliber/unknown-rule", "omnicaliber/unknown-rule"),
        ] {
            let failure = invoke(selection, &[flag, "base.json"], 2);
            let error = String::from_utf8_lossy(&failure.stderr);
            assert!(error.contains(reason), "{error}");
            assert_eq!(std::fs::read(&baseline).unwrap(), original);
        }
    }
}

#[test]
fn baseline_matches_evidence_and_preserves_previous_file_on_errors() {
    let directory =
        std::env::temp_dir().join(format!("omnicaliber-baseline-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    enable_dash_rule(&directory);
    let invoke = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg("check")
            .current_dir(&directory)
            .args(args)
            .output()
            .unwrap()
    };
    let write = |text: &str| std::fs::write(directory.join("input.md"), text).unwrap();
    write("café&mdash;tea\nold—prose\n");
    assert_eq!(
        invoke(&["--write-baseline", "baseline.json", "input.md"])
            .status
            .code(),
        Some(0)
    );
    let original = std::fs::read(directory.join("baseline.json")).unwrap();
    let check = || invoke(&["--baseline", "baseline.json", "./input.md"]);
    assert_eq!(check().status.code(), Some(0));
    write("# Added heading\r\n\r\ncafé&mdash;tea\r\nold—prose\r\n");
    assert_eq!(check().status.code(), Some(0));
    write("café&mdash;tea\nnew—prose\n");
    let result = check();
    assert_eq!(result.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(result.stdout)
            .unwrap()
            .matches("omnicaliber/no-em-dash:")
            .count(),
        1
    );
    write("old—prose\nold—prose\n");
    assert_eq!(
        check().status.code(),
        Some(0),
        "warning findings report without failing the run"
    );
    write("old—prose\n");
    assert_eq!(
        check().status.code(),
        Some(0),
        "fixed findings need not remain"
    );
    assert_eq!(
        invoke(&[
            "--write-baseline",
            "baseline.json",
            "input.md",
            "missing.md"
        ])
        .status
        .code(),
        Some(2)
    );
    assert_eq!(
        std::fs::read(directory.join("baseline.json")).unwrap(),
        original
    );
    assert_eq!(
        invoke(&["--write-baseline", "input.md", "input.md"])
            .status
            .code(),
        Some(2)
    );
    assert_eq!(
        invoke(&["--baseline", "baseline.json", "-"]).status.code(),
        Some(2)
    );
    std::fs::write(
        directory.join("baseline.json"),
        r#"{"version":99,"entries":{}}"#,
    )
    .unwrap();
    assert_eq!(check().status.code(), Some(2));
    std::fs::write(
        directory.join("baseline.json"),
        r#"{"version":1,"entries":{}}"#,
    )
    .unwrap();
    assert_eq!(check().status.code(), Some(2));
    std::fs::write(directory.join("baseline.json"), "garbage").unwrap();
    assert_eq!(check().status.code(), Some(2));
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn baselines_leave_out_files_without_findings() {
    let directory = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| {
        std::fs::write(directory.path().join(name), text).unwrap();
    };
    let invoke = |option: &str| {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg("check")
            .current_dir(directory.path())
            .args([option, "baseline.json", "."])
            .output()
            .unwrap()
    };
    write(
        "omnicaliber.json",
        r#"{"rules":{"omnicaliber/no-em-dash":{"severity":"error"}}}"#,
    );
    write("clean.md", "Clean prose.\n");
    write("debt.md", "old—prose\n");
    assert_eq!(invoke("--write-baseline").status.code(), Some(0));
    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(directory.path().join("baseline.json")).unwrap())
            .unwrap();
    let paths: Vec<_> = saved["entries"].as_object().unwrap().keys().collect();
    assert_eq!(paths, ["debt.md"]);

    assert_eq!(invoke("--baseline").status.code(), Some(0));
    write("clean.md", "Other clean prose.\n");
    write("added.md", "Clean prose.\n");
    assert_eq!(invoke("--baseline").status.code(), Some(0));
    write("clean.md", "new—prose\n");
    let result = invoke("--baseline");
    assert_eq!(result.status.code(), Some(1));
    let output = String::from_utf8(result.stdout).unwrap();
    assert_eq!(output.matches("omnicaliber/no-em-dash:").count(), 1);
    assert!(output.contains("clean.md:1:"), "{output}");
}

#[test]
fn baseline_generation_respects_suppressions_and_aggregate_evidence() {
    let directory =
        std::env::temp_dir().join(format!("omnicaliber-aggregate-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/em-dash-frequency":{"options": {"max_per_1000_words":0}}}}"#,
    )
    .unwrap();
    let invoke = |option: &str| {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg("check")
            .current_dir(&directory)
            .args([option, "baseline.json", "input.md"])
            .output()
            .unwrap()
    };
    std::fs::write(directory.join("input.md"), "old—prose\nmore—prose").unwrap();
    assert_eq!(invoke("--write-baseline").status.code(), Some(0));
    assert_eq!(invoke("--baseline").status.code(), Some(0));
    let baseline_path = directory.join("baseline.json");
    let mut saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&baseline_path).unwrap()).unwrap();
    assert_eq!(saved["version"], 4);
    saved["entries"]["input.md"]["revision"]["occurrences"][0]["message"] =
        "A different explanation".into();
    std::fs::write(&baseline_path, serde_json::to_vec(&saved).unwrap()).unwrap();
    assert_eq!(invoke("--baseline").status.code(), Some(0));
    std::fs::write(
        directory.join("input.md"),
        "More clean words.\n\nold—prose\nmore—prose",
    )
    .unwrap();
    assert_eq!(
        invoke("--baseline").status.code(),
        Some(0),
        "rate changes preserve identity when evidence is unchanged"
    );
    std::fs::write(directory.join("input.md"), "old—prose\nnew—prose").unwrap();
    assert_eq!(invoke("--baseline").status.code(), Some(0));
    std::fs::write(
        directory.join("input.md"),
        "<!-- omnicaliber-disable -->\nold—prose",
    )
    .unwrap();
    assert_eq!(invoke("--write-baseline").status.code(), Some(0));
    std::fs::write(directory.join("input.md"), "old—prose").unwrap();
    assert_eq!(invoke("--baseline").status.code(), Some(0));
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn plugin_suite_rejects_stop_arrays_at_the_field() {
    use serde_json::json;

    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let rule = "team/check";
    let stop = |reason| json!({"rule": rule, "status": "failed", "reason_contains": reason});
    for stops in [json!([stop("left")]), json!([stop("left"), stop("right")])] {
        let suite = json!({"config": "policy.json", "cases": [{
            "rule": rule, "name": "bad headers", "format": "json", "text": "{}", "stop": stops
        }]});
        std::fs::write(root.join("cases.json"), suite.to_string()).unwrap();
        let output = command_output(root, &["plugin", "test-suite", "cases.json"], 2);
        let error = String::from_utf8(output.stderr).unwrap();
        for detail in [
            "cases.json",
            "bad headers",
            rule,
            "cases[0].stop:",
            "one stop object for a plugin case",
            "project tests accept a stop array",
            "line 1 column",
        ] {
            assert!(error.contains(detail), "{error}");
        }
        assert!(!error.contains("expected a string"), "{error}");
    }
}

#[test]
fn plugins_test_distinguishes_invalid_expectations_from_mismatches() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let rule = "omnicaliber/no-em-dash";
    std::fs::write(
        root.join("policy.json"),
        serde_json::json!({
            "rules": {(rule): {"severity": "error"}}
        })
        .to_string(),
    )
    .unwrap();
    let mut suite = serde_json::json!({"config": "policy.json", "cases": [
        {"rule": rule, "name": "clean", "format": "md", "text": "ok"},
        {"rule": rule, "name": "two dashes", "format": "md", "text": "a—b—c",
         "expect": [{"finding": rule, "substring": "—"}, {"finding": rule, "whole_file": false}]}
    ]});
    let run = |suite: &serde_json::Value, status| {
        std::fs::write(root.join("cases.json"), suite.to_string()).unwrap();
        command_output(
            root,
            &["plugin", "test-suite", "--no-cache", "cases.json"],
            status,
        )
    };
    let error = String::from_utf8(run(&suite, 2).stderr).unwrap();
    for detail in [
        "cases.json",
        rule,
        "two dashes",
        "cases[1].expect[1]",
        "whole_file: true",
        "line 1 column",
    ] {
        assert!(error.contains(detail), "{error}");
    }

    suite["cases"][1]["expect"][1] =
        serde_json::json!({"finding": rule, "substring": "missing text"});
    let output = String::from_utf8(run(&suite, 1).stdout).unwrap();
    assert!(
        output.contains("missing text") && output.contains("unexpected") && output.contains('—'),
        "{output}"
    );
}

#[test]
fn both_suites_locate_invalid_reuse_workers_once() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    for (value, column) in [("true", 23), ("[false]", 25)] {
        let suite = format!(
            r#"{{
  "config": "omnicaliber.json",
  "reuse_workers": {value},
  "cases": [{{"name": "unrelated", "rule": "team/check"}}]
}}"#
        );
        std::fs::write(root.join("cases.json"), suite).unwrap();
        for args in [
            &["test", "cases.json"][..],
            &["plugin", "test-suite", "cases.json"],
        ] {
            let error = String::from_utf8(command_output(root, args, 2).stderr).unwrap();
            assert!(error.contains(r#""reuse_workers": ["phrases"]"#), "{error}");
            assert!(!error.contains("unrelated"), "{error}");
            assert_eq!(error.matches("at line ").count(), 1, "{error}");
            assert!(
                error.contains(&format!("at line 3 column {column}")),
                "{error}"
            );
        }
    }
}

#[test]
fn suite_preserves_word_boundaries_and_check_quotes_each_source_span() {
    use serde_json::json;
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let rule = "phrases/avoid";
    let phrase = "a later phase";
    let policy = json!({
        "plugins": [{"manifest": workspace_root().join("examples/plugins/phrases.json"), "version": "1.0.0"}],
        "rules": {(rule): {"severity": "error", "options": {"phrase": phrase}}}
    });
    std::fs::write(root.join("omnicaliber.json"), policy.to_string()).unwrap();
    let source = "  // a later\r\n    // phase\r\n";
    std::fs::write(root.join("a.ts"), source).unwrap();
    let expected = json!([{"finding": rule, "substring": phrase}]);
    let mut suite = json!({"config": "omnicaliber.json", "cases": [
        {"name": "clean", "rule": rule, "path": "clean.ts", "text": "// later"},
        {"name": "wrapped", "rule": rule, "fixture": "a.ts", "expect": expected},
        {"name": "block", "rule": rule, "path": "block.ts", "text": "/** a later\n * phase */", "expect": expected},
        {"name": "one line", "rule": rule, "path": "one.ts", "text": "// a later phase", "expect": expected},
        {"name": "inline", "rule": rule, "format": "md", "text": "a lat**er** phase", "expect": expected},
        {"name": "wrapped tag", "rule": rule, "format": "html",
         "text": "<p>a lat<strong\n class='x'>er</strong> phase</p>", "expect": expected}
    ]});
    let run_suite = |cases: &serde_json::Value, status| {
        std::fs::write(root.join("cases.json"), cases.to_string()).unwrap();
        command_output(root, &["plugin", "test-suite", "cases.json"], status)
    };
    suite["reuse_workers"] = json!(["unknown"]);
    run_suite(&suite, 2);
    suite["reuse_workers"] = json!(["phrases"]);
    run_suite(&suite, 0);
    suite["cases"].as_array_mut().unwrap().reverse();
    run_suite(&suite, 0);
    suite["cases"].as_array_mut().unwrap().reverse();
    suite["cases"][1]["expect"][0]["substring"] = json!("a laterphase");
    let failure = String::from_utf8(run_suite(&suite, 1).stdout).unwrap();
    assert!(
        failure.contains(r#"phrases/avoid ~ "a later phase""#),
        "{failure}"
    );

    let text = String::from_utf8(command_output(root, &["check", "a.ts"], 1).stdout).unwrap();
    assert!(
        text.contains("a.ts:1:6:") && text.contains("\"a later\"\n  a.ts:2:8: \"phase\""),
        "{text}"
    );
    let output = command_output(root, &["check", "--output-format", "json", "a.ts"], 1);
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let fragments = report["artifacts"][0]["findings"][0]["fragments"]
        .as_array()
        .unwrap();
    assert_eq!(fragments.len(), 2);
    for (fragment, span) in fragments.iter().zip([5..12, 21..26]) {
        assert_eq!(fragment["span"], json!(span));
        assert_eq!(fragment["excerpt"], source[span]);
    }
}

#[test]
fn suite_command_takes_precedence_over_matching_paths() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::write(root.join("invalid.json"), "{}").unwrap();
    std::fs::write(
        root.join("policy.json"),
        r#"{"rules":{"omnicaliber/no-em-dash":{"severity":"error"}}}"#,
    )
    .unwrap();
    std::fs::write(
        root.join("valid.json"),
        r#"{"config":"policy.json","cases":[
            {"rule":"omnicaliber/no-em-dash","name":"clean","format":"md","text":"ok","expect":[]}
        ]}"#,
    )
    .unwrap();

    for with_paths in [false, true] {
        if with_paths {
            for name in ["plugin", "test-suite"] {
                std::fs::create_dir(root.join(name)).unwrap();
                std::fs::write(root.join(name).join("input.md"), "ok").unwrap();
            }
        }
        let invoke = |suite, status| command_output(root, &["plugin", "test-suite", suite], status);
        let invalid = invoke("invalid.json", 2);
        let error = String::from_utf8(invalid.stderr).unwrap();
        assert!(error.contains("missing field `config`"), "{error}");

        let valid = invoke("valid.json", 0);
        let output = String::from_utf8(valid.stdout).unwrap();
        assert!(
            output.contains("ok omnicaliber/no-em-dash :: clean"),
            "{output}"
        );
    }
}

#[test]
fn only_check_treats_command_names_as_lint_paths() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    enable_dash_rule(root);
    for name in ["plugin", "test-suite"] {
        std::fs::create_dir(root.join(name)).unwrap();
        std::fs::write(root.join(name).join("input.md"), "a—b").unwrap();
    }
    let unknown = command_output(root, &["test-suite"], 2);
    assert!(String::from_utf8_lossy(&unknown.stderr).contains("unrecognized subcommand"));
    assert_eq!(unknown.stdout, b"");
    let result = discovery_output(root, &["plugin", "test-suite"], 0);
    let output = String::from_utf8(result.stdout).unwrap();
    for name in ["plugin", "test-suite"] {
        assert!(output.contains(&format!("{name}/input.md")), "{output}");
    }
}

#[test]
fn configured_selection_checks_articles_across_mixed_paths() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let rule = "omnicaliber/front-matter-schema";
    let config = root.join("omnicaliber.json5");
    std::fs::write(
        &config,
        r"{rules: {'omnicaliber/no-em-dash': {}}, overrides: [{files: ['*.md'], rules: {
        'omnicaliber/front-matter-schema': {options: {schema: {required: ['title']}}}
    }}]}",
    )
    .unwrap();
    std::fs::create_dir(root.join(".claude")).unwrap();
    let settings = ".claude/settings.json";
    std::fs::write(root.join(settings), "{}").unwrap();
    std::fs::write(root.join("post.md"), "---\nauthor: Ada\n---\n").unwrap();
    let check = |paths: &[&str], code| {
        discovery_output(
            root,
            &[
                &[
                    "--selection",
                    "configured",
                    "--rule",
                    rule,
                    "--output-format",
                    "json",
                ][..],
                paths,
            ]
            .concat(),
            code,
        )
    };
    for paths in [
        &["."][..],
        &["post.md", settings],
        &["--pre-commit", "--force-exclude", "--", "post.md", settings],
    ] {
        let output = check(paths, 1);
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let files = report["artifacts"].as_array().unwrap();
        let file = |name| files.iter().find(|f| f["path"] == name).unwrap();
        assert_eq!(file("post.md")["findings"][0]["rule_id"], rule);
        assert_eq!(file(settings)["skipped"][0]["rule"], rule);
    }
    discovery_output(root, &["--rule", rule, "."], 2);
    discovery_output(root, &["--selection", "strict", "--rule", rule, "."], 2);
    discovery_output(
        root,
        &[
            "--selection",
            "configured",
            "--rule",
            "omnicaliber/missing",
            ".",
        ],
        2,
    );
    let second = "omnicaliber/no-em-dash";
    check(&["--rule", second, "post.md", settings], 1);
    let empty = check(&["--rule", second, settings], 2);
    assert!(String::from_utf8_lossy(&empty.stderr).contains("can't check any input"));
    let missing = check(&["post.md", "missing.json"], 2);
    let report: serde_json::Value = serde_json::from_slice(&missing.stdout).unwrap();
    let files = report["artifacts"].as_array().unwrap();
    let file = |name| files.iter().find(|f| f["path"] == name).unwrap();
    assert_eq!(file("post.md")["findings"][0]["rule_id"], rule);
    assert_ne!(
        file("missing.json")["failures"].as_array().unwrap().len(),
        0
    );
    std::fs::write(&config, "{rules: {}, overrides: [{files: ['*.md'], rules: {'omnicaliber/front-matter-schema': {options: {schema: 42}}}}]}").unwrap();
    check(&["post.md"], 2);
}

#[test]
fn schema_rule_highlights_the_unexpected_key_in_cli_and_rule_tests() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let rule = "omnicaliber/front-matter-schema";
    let config = serde_json::json!({"rules": { (rule): {"options": {"schema": {
        "type": "object", "properties": {"name": {}, "description": {}},
        "additionalProperties": false
    }}}}});
    std::fs::write(root.join("omnicaliber.json"), config.to_string()).unwrap();
    let text = "---\nname: example\ndescription: ok\nInstall: local\n---\n";
    std::fs::write(root.join("skill.md"), text).unwrap();
    let output = discovery_output(root, &["skill.md"], 1);
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.contains(&format!("skill.md:4:1: error: {rule}:")),
        "{stdout}"
    );
    assert!(stdout.contains("  \"Install\"\n"), "{stdout}");

    let suite = serde_json::json!({"config": "omnicaliber.json", "cases": [
        {"rule": rule, "name": "unexpected", "format": "md", "text": text,
         "expect": [{"finding": rule, "substring": "Install"}]},
        {"rule": rule, "name": "allowed", "format": "md",
         "text": "---\nname: example\ndescription: ok\n---\n", "expect": []}
    ]});
    std::fs::write(root.join("cases.json"), suite.to_string()).unwrap();
    command_output(root, &["plugin", "test-suite", "cases.json"], 0);
}

#[test]
fn schema_rule_reports_yaml_locations_and_input_failures() {
    let args = ["--config", "examples/front-matter-schema.json", "-"];
    assert_eq!(
        run(&args, b"---\nTitle: Short\nSummary: Fine\n---\nBody\n")
            .status
            .code(),
        Some(0)
    );
    let result = run(&args, b"---\nTitle: 42\nSummary: Fine\n---\n");
    assert_eq!(result.status.code(), Some(1));
    let output = String::from_utf8(result.stdout).unwrap();
    assert!(output.contains("-:2:8: error: omnicaliber/front-matter-schema: /Title:"));
    assert!(output.contains("  \"42\"\n"));
    assert_eq!(run(&args, b"No metadata").status.code(), Some(1));
    assert_eq!(
        run(&args, b"---\nTitle: [broken\n---\n").status.code(),
        Some(2)
    );
    assert_eq!(
        run(&args, b"---\nTitle: .inf\n---\n").status.code(),
        Some(2)
    );
    assert!(
        String::from_utf8(invoke_cli(&["rule", "list"], b"").stdout)
            .unwrap()
            .contains("omnicaliber/front-matter-schema")
    );
}

#[test]
fn body_only_prose_with_or_without_schema_and_continues_after_parse_errors() {
    let directory = std::env::temp_dir().join(format!("omnicaliber-schema-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/front-matter-schema":{"options": {"schema":{}}},"omnicaliber/no-em-dash":{}}}"#,
    )
    .unwrap();
    std::fs::write(directory.join("broken.md"), "---\nTitle: [broken\n---\n").unwrap();
    std::fs::write(
        directory.join("valid.md"),
        "---\nTitle: Hidden—dash\n---\nBody—dash\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(&directory)
        .args(["broken.md", "valid.md"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(stdout.matches("omnicaliber/no-em-dash:").count(), 1);
    assert!(stdout.contains("valid.md:4:"));
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("broken.md:")
    );
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(&directory)
        .args(["--rule", "omnicaliber/no-em-dash", "valid.md"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(stdout.matches("omnicaliber/no-em-dash:").count(), 1);
    assert!(stdout.contains("valid.md:4:"));
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn json5_discovery_and_scoped_rules_from_another_working_directory() {
    let directory = std::env::temp_dir().join(format!("omnicaliber-scoped-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let directory = directory.canonicalize().unwrap();
    let project = directory.join("project");
    std::fs::create_dir_all(project.join("docs")).unwrap();
    let config = project.join("omnicaliber.json5");
    std::fs::write(
        &config,
        r"{
        // Defaults remain active outside docs.
        rules: {'omnicaliber/no-em-dash': {}},
        overrides: [{files: ['docs/**/*.md'], rules: {
            'omnicaliber/no-em-dash': {enabled: false},
            'omnicaliber/front-matter-schema': {options: {schema: {required: ['Title']}}},
        }}],
    }",
    )
    .unwrap();
    std::fs::write(
        project.join("docs/post.md"),
        "---\nTitle: example\n---\none—two",
    )
    .unwrap();
    std::fs::write(project.join("other.md"), "one—two").unwrap();
    let execute = |cwd: &std::path::Path, args: &[&std::path::Path]| {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg("check")
            .current_dir(cwd)
            .args(args)
            .output()
            .unwrap()
    };
    let output = execute(&project, &[std::path::Path::new("docs/post.md")]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let output = execute(
        &directory,
        &[
            std::path::Path::new("--config"),
            &config,
            std::path::Path::new("project/docs/post.md"),
            std::path::Path::new("project/other.md"),
        ],
    );
    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(!stdout.contains("post.md"));
    assert!(stdout.contains("other.md:1:4: warning: omnicaliber/no-em-dash"));
    std::fs::write(project.join("docs/post.md"), "one—two").unwrap();
    let output = execute(&project, &[std::path::Path::new("docs/post.md")]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .contains("omnicaliber/front-matter-schema")
    );

    // Ambiguous discovery fails, but an explicit config still works.
    let strict = project.join("omnicaliber.json");
    std::fs::write(&strict, "{\"rules\":{}}").unwrap();
    assert_eq!(
        execute(&project, &[std::path::Path::new("other.md")])
            .status
            .code(),
        Some(2)
    );
    assert_eq!(
        execute(
            &project,
            &[
                std::path::Path::new("--config"),
                &strict,
                std::path::Path::new("other.md")
            ]
        )
        .status
        .code(),
        Some(0)
    );
    std::fs::write(&strict, "{rules: {}, /* JSON5 only */}").unwrap();
    assert_eq!(
        execute(
            &project,
            &[
                std::path::Path::new("--config"),
                &strict,
                std::path::Path::new("other.md")
            ]
        )
        .status
        .code(),
        Some(2)
    );
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn unmatched_remote_override_does_not_load_credentials() {
    let directory = std::env::temp_dir().join(format!(
        "omnicaliber-scoped-provider-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("omnicaliber.json5"),
        r"{
        rules: {},
        overrides: [{files: ['remote/**/*.md'], rules: {'omnicaliber/unslop-decision-model': {}}}],
    }",
    )
    .unwrap();
    std::fs::write(directory.join("local.md"), "clean").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(&directory)
        .args(["--env-file", "missing.env", "local.md"])
        .env_remove("OPENROUTER_API_KEY")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn html_table_conditionals_keep_original_suppression_locations() {
    let directive = "<!-- omnicaliber-disable-next-line omnicaliber/no-em-dash: quoted text -->";
    let check = |comment: &str, cell: &str| {
        let source = format!(
            "<table>\r\n{{% if show %}}\r\n{comment}\r\n<tr><td>é{cell}</td></tr>\r\n{{% endif %}}\r\n</table>"
        );
        let result = run(&["--format", "html", "-"], source.as_bytes());
        assert!(result.stderr.is_empty(), "{result:?}");
        (
            result.status.code(),
            String::from_utf8(result.stdout).unwrap(),
        )
    };
    let (status, output) = check("", "&mdash;");
    assert_eq!(status, Some(1));
    assert!(
        output.contains("-:4:11: error: omnicaliber/no-em-dash:"),
        "{output}"
    );
    assert!(output.contains("\"&mdash;\""));
    assert_eq!(check(directive, "&mdash;"), (Some(0), String::new()));
    let (status, output) = check(directive, "plain");
    assert_eq!(status, Some(1));
    assert!(
        output.contains("-:3:1: error: omnicaliber/unused-suppression:"),
        "{output}"
    );
    assert!(output.contains(directive));
}

#[test]
fn html_mapping_failure_keeps_other_files_findings() {
    let directory = tempfile::tempdir().unwrap();
    let bad = directory.path().join("broken.html");
    let good = directory.path().join("ordinary.html");
    std::fs::write(&bad, "<!-- omnicaliber-disable: quotation -->\n<p>a\0b</p>").unwrap();
    std::fs::write(&good, "<p>café&mdash;aside</p>").unwrap();
    let result = run(&[bad.to_str().unwrap(), good.to_str().unwrap()], b"");
    assert_eq!(result.status.code(), Some(2), "{result:?}");
    let output = String::from_utf8(result.stdout).unwrap();
    assert!(
        String::from_utf8(result.stderr)
            .unwrap()
            .contains("cannot map recovered HTML text")
    );
    assert!(output.contains("ordinary.html:1:9:"), "{output}");
    assert!(!output.contains("unused-suppression"));
}

#[test]
fn html_stdin_and_explicit_format() {
    let result = run(
        &["--format", "html", "-"],
        "<p>café&mdash;aside</p>".as_bytes(),
    );
    assert_eq!(result.status.code(), Some(1));
    let output = String::from_utf8(result.stdout).unwrap();
    assert!(
        output.contains("-:1:9: error: omnicaliber/no-em-dash:"),
        "{output}"
    );
    assert!(output.contains("  \"&mdash;\"\n"), "{output}");
    assert_eq!(
        run(&["--format", "html", "-"], b"<script>\"&mdash;\"</script>")
            .status
            .code(),
        Some(0)
    );
    assert_eq!(run(&["--format", "bogus", "-"], b"").status.code(), Some(2));
    let plan = run(
        &["--format","html","--config","examples/unslop-jev.json","--budget","examples/budget.json5","--plan","--env-file","missing.env","-"],
        b"<p>The instructions explain how to open the document and edit the first paragraph.</p><script>Hidden words.</script>",
    );
    assert!(plan.status.success(), "{plan:?}");
    let report: serde_json::Value = serde_json::from_slice(&plan.stdout).unwrap();
    assert_eq!(report["entries"].as_array().unwrap().len(), 1, "{report}");
}

#[test]
fn html_extension_mixed_inputs_and_baselines() {
    let directory = std::env::temp_dir().join(format!("omnicaliber-html-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    enable_dash_rule(&directory);
    std::fs::write(directory.join("page.HTML"), "<p>html&mdash;aside</p>").unwrap();
    std::fs::write(directory.join("note.md"), "markdown—aside").unwrap();
    let invoke = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg("check")
            .current_dir(&directory)
            .args(args)
            .output()
            .unwrap()
    };
    let output = invoke(&["page.HTML", "note.md"]);
    assert_eq!(output.status.code(), Some(0));
    let diagnostics = String::from_utf8(output.stdout).unwrap();
    assert!(diagnostics.contains("page.HTML:1:8: warning: omnicaliber/no-em-dash:"));
    assert!(diagnostics.contains("note.md:1:9: warning: omnicaliber/no-em-dash:"));
    assert_eq!(
        invoke(&["--write-baseline", "accepted.json", "page.HTML", "note.md"])
            .status
            .code(),
        Some(0)
    );
    assert_eq!(
        invoke(&["--baseline", "accepted.json", "page.HTML", "note.md"])
            .status
            .code(),
        Some(0)
    );
    std::fs::write(
        directory.join("page.HTML"),
        "<p>html&mdash;aside</p><p>new—aside</p>",
    )
    .unwrap();
    assert_eq!(
        invoke(&["--baseline", "accepted.json", "page.HTML"])
            .status
            .code(),
        Some(0)
    );
    assert_eq!(
        invoke(&["--format", "markdown", "page.HTML"]).status.code(),
        Some(0)
    );
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn svg_doctype_preserves_default_findings() {
    let source = r#"<?xml version="1.0"?>
<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd">
<svg xmlns="http://www.w3.org/2000/svg">
<text>hello</text></svg>"#;
    let args = ["--format", "svg", "-"];
    assert!(run(&args, source.as_bytes()).status.success());
    let result = run(&args, source.replace("hello", "a—b").as_bytes());
    assert_eq!(result.status.code(), Some(1));
    let output = String::from_utf8(result.stdout).unwrap();
    assert!(
        output.contains("-:4:8: error: omnicaliber/no-em-dash:"),
        "{output}"
    );
}

#[test]
fn svg_stdin_markup_and_invalid_format_combinations() {
    let source = b"<svg xmlns='http://www.w3.org/2000/svg'><text>a&#8212;b</text></svg>";
    let result = run(&["--format", "svg", "-"], source);
    assert_eq!(result.status.code(), Some(1));
    assert!(
        String::from_utf8(result.stdout)
            .unwrap()
            .contains("&#8212;")
    );
    let result = run(
        &["--format", "svg", "--config", "examples/svg.json", "-"],
        source,
    );
    // Only omnicaliber/svg-viewbox (warning) and omnicaliber/no-em-dash (warning) fire on this markup;
    // the error-severity svg rules do not, so the run does not gate.
    assert_eq!(result.status.code(), Some(0));
    assert!(
        String::from_utf8(result.stdout)
            .unwrap()
            .contains("omnicaliber/svg-viewbox")
    );
    assert_eq!(
        run(&["--format", "svg", "-"], b"<svg/>").status.code(),
        Some(2)
    );
    assert_eq!(
        run(
            &["--config", "examples/svg.json", "--format", "markdown", "-"],
            source
        )
        .status
        .code(),
        Some(0)
    );
}

#[test]
fn svg_extension_and_baseline() {
    let directory = std::env::temp_dir().join(format!("omnicaliber-svg-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("image.SVG"),
        "<svg xmlns='http://www.w3.org/2000/svg'><text>a—b</text></svg>",
    )
    .unwrap();
    let invoke = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg("check")
            .current_dir(&directory)
            .args(args)
            .output()
            .unwrap()
    };
    assert_eq!(invoke(&["image.SVG"]).status.code(), Some(0));
    assert_eq!(
        invoke(&["--write-baseline", "accepted.json", "image.SVG"])
            .status
            .code(),
        Some(0)
    );
    assert_eq!(
        invoke(&["--baseline", "accepted.json", "image.SVG"])
            .status
            .code(),
        Some(0)
    );
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn image_format_rejects_invalid_bytes_and_unsupported_rules() {
    let output = run(&["--format", "image", "-"], b"not an image");
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("PNG or JPEG")
    );
    let output = run(
        &[
            "--verbose",
            "--format",
            "image",
            "--config",
            "examples/svg.json",
            "-",
        ],
        b"",
    );
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("does not support images")
    );
}

#[cfg(unix)]
#[test]
fn image_cli_runs_ocr_and_reports_pixels() {
    let root = std::env::temp_dir().join(format!("lint-image-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    // This fixture deliberately excludes Git from PATH. Override repository sharing.
    let cache = root.join("cache");
    let engine = root.join("tesseract");
    common::write_executable(
        &engine,
        "#!/bin/sh\n/bin/cat >/dev/null\n[ \"$1 $2 $3 $4 $5\" = 'stdin stdout -l eng tsv' ] || exit 7\n/bin/cat <<'TSV'\nlevel\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n1\t1\t0\t0\t0\t0\t0\t0\t200\t100\t-1\t\n5\t1\t1\t1\t1\t1\t10\t20\t80\t15\t91\tHello—world\nTSV\n",
    );
    for (extension, signature) in [
        ("PNG", b"\x89PNG\r\n\x1a\n".as_slice()),
        ("jpg", &[0xff, 0xd8, 0xff]),
        ("jpeg", &[0xff, 0xd8, 0xff]),
    ] {
        let path = root.join(format!("sample.{extension}"));
        std::fs::write(&path, signature).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .args(["check", "--cache-dir"])
            .arg(&cache)
            .current_dir(workspace_root())
            .arg(&path)
            .env("PATH", &root)
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(1), "{result:?}");
        let output = String::from_utf8(result.stdout).unwrap();
        assert!(output.contains("omnicaliber/no-em-dash"));
        assert!(output.contains("pixels x=10 y=20 width=80 height=15"));
        assert!(output.contains("OCR confidence=91.00"));
        let result = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .args(["check", "--cache-dir"])
            .arg(&cache)
            .arg(&path)
            .env("PATH", root.join("missing"))
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(2));
        assert!(
            String::from_utf8(result.stderr)
                .unwrap()
                .contains("cannot start Tesseract")
        );
    }
    common::write_executable(
        &engine,
        "#!/bin/sh\n/bin/cat >/dev/null\necho 'bad image' >&2\nexit 1\n",
    );
    let result = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .args(["check", "--cache-dir"])
        .arg(&cache)
        .arg(root.join("sample.PNG"))
        .env("PATH", &root)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2));
    let stderr = String::from_utf8(result.stderr).unwrap();
    assert!(stderr.contains("Tesseract failed"), "{stderr}");
    assert!(stderr.contains("bad image"), "{stderr}");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn html_seo_configuration_findings_and_unsupported_formats() {
    let directory = std::env::temp_dir().join(format!("omnicaliber-seo-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let config = directory.join("seo.json");
    std::fs::write(&config, r#"{"rules":{"omnicaliber/html-title-required":{},"omnicaliber/html-title-length":{"options": {"max_chars":5}},"omnicaliber/html-description-required":{},"omnicaliber/html-img-alt":{}}}"#).unwrap();
    let args = [
        "--config",
        config.to_str().unwrap(),
        "--format",
        "html",
        "-",
    ];
    assert_eq!(
        run(
            &args,
            b"<title>Short</title><meta name=description content=Summary><img alt=''>"
        )
        .status
        .code(),
        Some(0)
    );
    let output = run(&args, b"<title>Too long</title><img>");
    assert_eq!(output.status.code(), Some(0));
    let output = String::from_utf8(output.stdout).unwrap();
    assert!(output.contains("omnicaliber/html-title-length"));
    assert!(output.contains("omnicaliber/html-description-required"));
    assert!(output.contains("omnicaliber/html-img-alt"));
    for format in ["markdown", "svg"] {
        let output = run(
            &[
                "--verbose",
                "--config",
                config.to_str().unwrap(),
                "--format",
                format,
                "-",
            ],
            b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
        );
        assert_eq!(output.status.code(), Some(0));
        assert!(
            String::from_utf8(output.stderr)
                .unwrap()
                .contains("HTML rules require HTML input")
        );
    }
    assert!(
        String::from_utf8(invoke_cli(&["rule", "list"], b"").stdout)
            .unwrap()
            .contains("omnicaliber/html-title-length")
    );
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn parallel_files_preserve_serial_output_and_errors() {
    let files = [
        "examples/em-dashes.md",
        "missing-concurrency.md",
        "examples/em-dashes.md",
        "-",
    ];
    let serial = run(
        &[&["--jobs", "1"][..], &files].concat(),
        "one—two".as_bytes(),
    );
    let parallel = run(
        &[&["--jobs", "4"][..], &files].concat(),
        "one—two".as_bytes(),
    );
    assert_eq!(serial.status.code(), Some(2));
    assert_eq!(parallel.status.code(), serial.status.code());
    assert_eq!(parallel.stdout, serial.stdout);
    assert_eq!(parallel.stderr, serial.stderr);
    for jobs in ["0", "257", "invalid"] {
        assert_eq!(run(&["--jobs", jobs, "-"], b"").status.code(), Some(2));
    }
}

#[cfg(unix)]
#[test]
fn file_workers_overlap_ocr_and_preserve_argument_order() {
    let root = std::env::temp_dir().join(format!("lint-parallel-ocr-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/no-em-dash":{}}}"#,
    )
    .unwrap();
    for id in ["first", "second", "third"] {
        std::fs::write(
            root.join(format!("{id}.png")),
            [b"\x89PNG\r\n\x1a\n".as_slice(), id.as_bytes()].concat(),
        )
        .unwrap();
    }
    let engine = root.join("ocr");
    // The first worker cannot finish until the second starts. The third must
    // stay queued while these two occupy the bounded window.
    common::write_executable(
        &engine,
        r#"#!/bin/sh
input=$(/bin/cat)
case "$input" in
  *first) id=first; peer=second ;;
  *second) id=second; peer=first ;;
  *third) id=third ;;
esac
: > "$id.started"
if [ "$id" != third ]; then
  count=0
  while [ ! -f "$peer.started" ]; do
    count=$((count + 1))
    [ "$count" -lt 600 ] || { echo "peer OCR worker did not start" >&2; exit 8; }
    /bin/sleep 0.05
  done
  [ ! -f third.started ] || { echo "third OCR worker started too soon" >&2; exit 9; }
fi
if [ "$id" = first ]; then
  count=0
  while [ ! -f second.finished ]; do
    count=$((count + 1))
    [ "$count" -lt 600 ] || { echo "second OCR worker did not finish" >&2; exit 10; }
    /bin/sleep 0.05
  done
fi
: > "$id.finished"
echo '{"width":100,"height":100,"words":[{"text":"one—two","bounds":{"x":0,"y":0,"width":50,"height":10},"line":0}]}'
"#,
    );
    let config = common::config_file(
        &root,
        None,
        &serde_json::json!({"extractors": {"image-ocr": {"backend": "command", "command": "./ocr"}}}),
    );
    let result = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(&root)
        .arg("--config")
        .arg(config)
        .args(["--jobs", "2", "first.png", "second.png", "third.png"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    let output = String::from_utf8(result.stdout).unwrap();
    assert!(output.find("first.png:").unwrap() < output.find("second.png:").unwrap());
    assert!(output.find("second.png:").unwrap() < output.find("third.png:").unwrap());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn parallel_baselines_match_serial_and_fail_atomically() {
    let root = std::env::temp_dir().join(format!("lint-parallel-baseline-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/no-em-dash":{}}}"#,
    )
    .unwrap();
    for path in ["one.md", "two.html"] {
        std::fs::write(root.join(path), "one—two\r\nthree—four").unwrap();
    }
    for jobs in ["1", "4"] {
        let result = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg("check")
            .current_dir(&root)
            .args([
                "--jobs",
                jobs,
                "--write-baseline",
                &format!("{jobs}.json"),
                "one.md",
                "two.html",
                "./one.md",
            ])
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(0), "{result:?}");
    }
    let serial = std::fs::read(root.join("1.json")).unwrap();
    assert_eq!(serial, std::fs::read(root.join("4.json")).unwrap());
    let matched = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(&root)
        .args(["--jobs", "4", "--baseline", "1.json", "one.md", "two.html"])
        .output()
        .unwrap();
    assert_eq!(matched.status.code(), Some(0), "{matched:?}");
    assert_eq!(matched.stdout, b"");
    let failed = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(&root)
        .args([
            "--jobs",
            "4",
            "--write-baseline",
            "4.json",
            "one.md",
            "missing.md",
            "two.html",
        ])
        .output()
        .unwrap();
    assert_eq!(failed.status.code(), Some(2));
    assert_eq!(serial, std::fs::read(root.join("4.json")).unwrap());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn broken_stdout_exits_while_another_worker_waits_for_stdin() {
    use std::time::{Duration, Instant};
    let root = std::env::temp_dir().join(format!("lint-broken-output-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    // More output than a pipe can buffer guarantees a write after the reader closes.
    std::fs::write(root.join("input.md"), "one—two\n".repeat(2000)).unwrap();
    std::fs::write(
        root.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/no-em-dash":{}}}"#,
    )
    .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(&root)
        .args(["--jobs", "2", "input.md", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let stdin = child.stdin.take().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let exited = loop {
        if child.try_wait().unwrap().is_some() {
            break true;
        }
        if Instant::now() >= deadline {
            child.kill().unwrap();
            break false;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let output = child.wait_with_output().unwrap();
    drop(stdin);
    std::fs::remove_dir_all(root).unwrap();
    assert!(
        exited,
        "CLI waited for stdin after stdout failed: {output:?}"
    );
    assert_eq!(output.status.code(), Some(2));
    assert_ne!(output.stderr.len(), 0);
}

#[test]
fn standalone_schema_formats_locations_and_failures() {
    for (format, input, expected) in [
        (
            "json",
            "{\r\n  \"title\": 42\r\n}",
            "-:2:12: error: omnicaliber/json-schema:",
        ),
        (
            "yaml",
            "title: 42\n",
            "-:1:8: error: omnicaliber/json-schema:",
        ),
    ] {
        let args = [
            "--config",
            "examples/json-schema.json",
            "--format",
            format,
            "-",
        ];
        let result = run(&args, input.as_bytes());
        assert_eq!(result.status.code(), Some(1));
        assert!(String::from_utf8(result.stdout).unwrap().contains(expected));
        assert_eq!(run(&args, b"{").status.code(), Some(2));
    }
    assert_eq!(
        run(
            &[
                "--config",
                "examples/json-schema.json",
                "--format",
                "json",
                "-"
            ],
            br#"{"title": "valid"}"#
        )
        .status
        .code(),
        Some(0)
    );
    assert_eq!(
        run(
            &[
                "--config",
                "examples/json-schema.json",
                "--format",
                "markdown",
                "-"
            ],
            b"text"
        )
        .status
        .code(),
        Some(0)
    );
    assert_eq!(
        run(&["--format", "json", "-"], b"{}").status.code(),
        Some(0)
    );
    let directory = std::env::temp_dir().join(format!("omnicaliber-schema-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    for (name, content) in [
        ("input.JSON", "{\"title\": 42}"),
        ("input.yml", "title: 42"),
        ("input.yaml", "title: 42"),
    ] {
        let path = directory.join(name);
        std::fs::write(&path, content).unwrap();
        assert_eq!(
            run(
                &[
                    "--config",
                    "examples/json-schema.json",
                    path.to_str().unwrap()
                ],
                b""
            )
            .status
            .code(),
            Some(1)
        );
    }
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn ubiquitous_language_is_listed_and_empty_input_needs_no_remote_request() {
    let listed = invoke_cli(&["rule", "list"], b"");
    assert!(
        String::from_utf8(listed.stdout)
            .unwrap()
            .contains("omnicaliber/ubiquitous-language-decision-model")
    );
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(workspace_root())
        .args(["--config", "examples/ubiquitous-language.json", "-"])
        .env("OPENROUTER_API_KEY", "unused-test-key")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let plan = run(
        &["--format","html","--config","examples/ubiquitous-language.json","--budget","examples/budget.json5","--plan","--env-file","missing.env","-"],
        b"<p>The instructions explain how to open the document and edit the first paragraph.</p><script>Hidden words.</script>",
    );
    assert!(plan.status.success(), "{plan:?}");
    let report: serde_json::Value = serde_json::from_slice(&plan.stdout).unwrap();
    assert_eq!(report["entries"].as_array().unwrap().len(), 1, "{report}");
}

#[test]
fn accounting_report_protects_inputs_and_other_outputs() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("readme.md"), "# Clean").unwrap();
    std::fs::write(
        root.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/heading-increment":{}}}"#,
    )
    .unwrap();
    std::fs::copy(
        workspace_root().join("examples/budget.json5"),
        root.join("budget.json5"),
    )
    .unwrap();
    std::fs::create_dir(root.join("reports")).unwrap();
    let check = |path: &str| {
        run_with_input(
            tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
                .current_dir(root)
                .args([
                    "check",
                    "--budget",
                    "budget.json5",
                    "--accounting-report",
                    path,
                    "--save-run",
                    "run.json",
                    "readme.md",
                ]),
            b"",
        )
    };
    std::fs::hard_link(root.join("readme.md"), root.join("alias.md")).unwrap();
    for path in [
        "readme.md",
        "alias.md",
        "budget.json5",
        "omnicaliber.json",
        "reports/../run.json",
    ] {
        let before = std::fs::read(root.join(path)).ok();
        let out = check(path);
        assert_eq!(out.status.code(), Some(2), "{out:?}");
        let error = String::from_utf8(out.stderr).unwrap();
        assert!(
            error.contains("accounting report") && error.contains(path),
            "{error}"
        );
        assert_eq!(std::fs::read(root.join(path)).ok(), before);
        assert!(!root.join("run.json").exists());
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("cost.json", root.join("run.json")).unwrap();
        let out = check("cost.json");
        assert_eq!(out.status.code(), Some(2), "{out:?}");
        assert!(!root.join("cost.json").exists());
        std::fs::remove_file(root.join("run.json")).unwrap();
    }
    if root.join("README.MD").exists() {
        let out = check("RUN.JSON");
        assert_eq!(out.status.code(), Some(2), "{out:?}");
        assert!(!root.join("run.json").exists());
    }
    std::fs::write(root.join("cost.json"), "previous ledger").unwrap();
    let out = check("cost.json");
    assert!(out.status.success(), "{out:?}");
    assert!(
        std::fs::read_to_string(root.join("cost.json"))
            .unwrap()
            .contains("accounted_usd")
    );
}

#[test]
fn accounting_report_protects_other_members_of_a_selected_set() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let examples = workspace_root().join("examples");
    std::fs::create_dir(root.join("workflows")).unwrap();
    for file in [
        "project.json",
        "omnicaliber.json",
        "workflows/build.yml",
        "workflows/release.yml",
    ] {
        std::fs::copy(examples.join("file-sets").join(file), root.join(file)).unwrap();
    }
    let peer = "workflows/release.yml";
    let before = std::fs::read(root.join(peer)).unwrap();
    let out = run_with_input(
        tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(root)
            .args(["check", "--budget"])
            .arg(examples.join("budget.json5"))
            .args(["--accounting-report", peer, "workflows/build.yml"]),
        b"",
    );
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("accounting report must be separate"),
        "{out:?}"
    );
    assert_eq!(std::fs::read(root.join(peer)).unwrap(), before);
}

#[cfg(unix)]
#[test]
fn accounting_report_does_not_open_a_fifo_to_compare_paths() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let made = run_with_input(
        tokio::process::Command::new("mkfifo")
            .current_dir(root)
            .arg("pipe"),
        b"",
    );
    assert!(made.status.success());
    std::fs::write(root.join("cost.json"), "previous ledger").unwrap();
    enable_dash_rule(root);
    let out = run_with_input(
        tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(root)
            .args(["check", "--budget"])
            .arg(workspace_root().join("examples/budget.json5"))
            .args([
                "--accounting-report",
                "cost.json",
                "--env-file",
                "pipe",
                "--format",
                "markdown",
                "-",
            ]),
        b"Clean",
    );
    assert!(out.status.success(), "{out:?}");
}

#[test]
fn accounting_report_precedes_dispatch_and_preserves_spend_on_write_failure() {
    use std::{fs, net::TcpListener, thread, time::Duration};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let provider = TcpListener::bind("127.0.0.1:0").unwrap();
    provider.set_nonblocking(true).unwrap();
    let policy = serde_json::json!({
        "rules": {"omnicaliber/unslop-decision-model": {}},
        "decisions": {
            "provider": "system-one", "model": "typesafe/jev-1.14",
            "endpoint": format!("http://{}/v1/systemone", provider.local_addr().unwrap()),
            "max_retries": 0, "timeout_seconds": 5
        }
    });
    fs::write(root.join("omnicaliber.json"), policy.to_string()).unwrap();
    let budget = serde_json::json!({
        "source": "test", "budget_usd": 1,
        "models": {"typesafe/jev-1.14": {
            "per_request": 0.03, "input_per_million": 0, "output_per_million": 0,
            "bytes_per_token": 4, "output_tokens": 0
        }}
    });
    fs::write(root.join("budget.json"), budget.to_string()).unwrap();
    let check = |path: &str, budget: &str| {
        let output = run_with_input(
            tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
                .current_dir(root)
                .args([
                    "check",
                    "--no-cache",
                    "--no-env-file",
                    "--budget",
                    budget,
                    "--accounting-report",
                    path,
                    "--format",
                    "markdown",
                    "-",
                ]),
            b"Private request text.",
        );
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        String::from_utf8(output.stderr).unwrap()
    };

    fs::create_dir(root.join("directory")).unwrap();
    for path in [".omnicaliber-cache/cost.json", "directory", "absent/"] {
        let error = check(path, "budget.json");
        assert!(
            error.contains("accounting report") && error.contains(path),
            "{error}"
        );
    }
    let report = root.join("cost.json");
    fs::write(&report, "previous ledger").unwrap();
    #[cfg(unix)]
    {
        let link = root.join("link.json");
        std::os::unix::fs::symlink(&report, &link).unwrap();
        assert!(check("link.json", "budget.json").contains("link.json"));
        assert_eq!(fs::read_link(link).unwrap(), report);
        assert_eq!(fs::read_to_string(&report).unwrap(), "previous ledger");
    }
    assert!(check("cost.json", "missing.json").contains("missing.json"));
    assert_eq!(fs::read_to_string(&report).unwrap(), "previous ledger");
    assert_eq!(provider.accept().unwrap_err().kind(), ErrorKind::WouldBlock);

    for late_failure in [false, true] {
        let error = thread::scope(|scope| {
            let run = scope.spawn(|| check("cost.json", "budget.json"));
            loop {
                match provider.accept() {
                    Ok((socket, _)) => {
                        if late_failure {
                            fs::remove_file(&report).unwrap();
                            fs::create_dir(&report).unwrap();
                        }
                        // Closing without a response leaves the attempt priced at its estimate.
                        drop(socket);
                        break;
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock && !run.is_finished() => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(e) => panic!("expected a provider call: {e}, CLI: {:?}", run.join()),
                }
            }
            run.join().unwrap()
        });
        if late_failure {
            assert!(error.contains("cost.json"), "{error}");
            assert!(error.contains("accounted_usd=0.03"), "{error}");
            assert!(error.contains("reported_usd=null"), "{error}");
            assert!(!error.contains("Private request text"), "{error}");
        } else {
            let ledger: serde_json::Value =
                serde_json::from_slice(&fs::read(&report).unwrap()).unwrap();
            assert_eq!(ledger["accounted_usd"], 0.03);
            assert_eq!(ledger["entries"].as_array().unwrap().len(), 1);
        }
    }
}

#[test]
fn budget_planning_counts_selected_candidates_without_credentials() {
    let output = run(
        &[
            "--config",
            "examples/ubiquitous-language.json",
            "--budget",
            "examples/budget.json5",
            "--plan",
            "--env-file",
            "does-not-exist.env",
            "-",
        ],
        b"First sentence. Second sentence.",
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["planning"], true);
    assert_eq!(report["entries"].as_array().unwrap().len(), 2);
    for entry in report["entries"].as_array().unwrap() {
        assert_eq!(entry["context"]["artifact"], "-");
        assert_eq!(
            entry["context"]["rule_id"],
            "omnicaliber/ubiquitous-language-decision-model"
        );
        assert!(entry["context"]["request_id"].as_u64().is_some());
    }
    assert_ne!(
        report["entries"][0]["context"]["request_id"],
        report["entries"][1]["context"]["request_id"]
    );

    assert!(report["estimated_usd"].as_f64().unwrap() > 0.0);
    assert!(report["reported_usd"].is_null());
    assert!(report["budget_skipped"].is_null());
    let compact = run(
        &[
            "--config",
            "examples/ubiquitous-language.json",
            "--budget",
            "examples/budget.json5",
            "--plan",
            "--summary",
            "-",
        ],
        b"First sentence. Second sentence.",
    );
    assert_eq!(compact.status.code(), Some(0));
    let summary: serde_json::Value = serde_json::from_slice(&compact.stdout).unwrap();
    assert_eq!(summary["summary"], report["summary"]);
    assert!(summary.get("entries").is_none());
    assert_eq!(report["summary"]["estimated_requests"], 2);
    assert_eq!(report["summary"]["over_budget"], false);
    assert!(report["summary"]["headroom_usd"].as_f64().unwrap() > 0.0);
    let output = run(
        &["--budget", "examples/budget.json5", "--plan", "-"],
        "local—finding".as_bytes(),
    );
    assert_eq!(output.status.code(), Some(0));
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["entries"], serde_json::json!([]));
    assert_eq!(report["optimization"]["savings_percent"], 0.0);
    assert_eq!(report["optimization"]["avoided_requests"], 0);
}

#[test]
fn git_plan_reports_hypothetical_savings_for_unchanged_files() {
    let root = std::env::temp_dir().join(format!("lint-git-plan-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .current_dir(&root)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    git(&["init"]);
    git(&["config", "user.name", "Test"]);
    git(&["config", "user.email", "test@example.com"]);
    git(&["config", "commit.gpgsign", "false"]);
    for name in ["same file.md", "changed.md"] {
        std::fs::write(root.join(name), "One sentence.").unwrap();
    }
    git(&["add", "."]);
    git(&["commit", "-m", "baseline"]);
    std::fs::write(
        root.join("changed.md"),
        "Changed sentence. Another sentence.",
    )
    .unwrap();
    git(&["add", "changed.md"]);
    std::fs::write(
        root.join("changed.md"),
        "Working sentence. Another sentence. Third sentence.",
    )
    .unwrap();
    std::fs::write(root.join("new.md"), "New sentence.").unwrap();
    let project = workspace_root();
    let plan = |reference: &str, jobs: &str| {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg("check")
            .args((jobs == "3").then_some("--summary"))
            .current_dir(&root)
            .args([
                "--plan",
                "--estimate-reuse-from",
                reference,
                "--jobs",
                jobs,
                "--config",
            ])
            .arg(project.join("examples/unslop-jev.json"))
            .arg("--budget")
            .arg(project.join("examples/budget.json5"))
            .args(["same file.md", "changed.md", "new.md", "same file.md"])
            .env_remove("OPENROUTER_API_KEY")
            .arg("--no-env-file")
            .output()
            .unwrap()
    };
    for jobs in ["1", "3"] {
        let result = plan("HEAD", jobs);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        let optimization = &report["optimization"];
        assert_eq!(optimization["full_requests"], 5);
        assert_eq!(optimization["optimized_requests"], 4);
        assert_eq!(optimization["avoided_requests"], 1);
        let full = optimization["full_estimated_usd"].as_f64().unwrap();
        let optimized = optimization["optimized_estimated_usd"].as_f64().unwrap();
        let savings = optimization["estimated_savings_usd"].as_f64().unwrap();
        assert!(savings > 0.0 && optimized < full);
        assert!((full - optimized - savings).abs() < 1e-12);
        assert!(
            report["git_baseline"]["assumption"]
                .as_str()
                .unwrap()
                .contains("hypothetical")
        );
        assert_eq!(report["git_baseline"]["commit"].as_str().unwrap().len(), 40);
    }
    assert_eq!(plan("nonexistent-ref", "1").status.code(), Some(2));
    git(&["add", "."]);
    git(&["commit", "-m", "all checked"]);
    let report: serde_json::Value = serde_json::from_slice(&plan("HEAD", "3").stdout).unwrap();
    assert_eq!(report["optimization"]["optimized_requests"], 0);
    assert_eq!(report["optimization"]["optimized_estimated_usd"], 0.0);
    assert_eq!(report["optimization"]["savings_percent"], 100.0);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn local_checks_cache_views_without_decisions_and_plans_write_neither() {
    let root = std::env::temp_dir().join(format!("lint-cache-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let cache = root.join("cache");
    let cache_arg = cache.to_str().unwrap();
    assert_eq!(
        run(&["--cache-dir", cache_arg, "-"], b"Clean.")
            .status
            .code(),
        Some(0)
    );
    assert!(cache.join("views").is_dir());
    assert!(!cache.join(".gitignore").exists());
    assert!(!cache.join("decisions.sqlite3").exists());
    std::fs::remove_dir_all(&cache).unwrap();
    let plan = run(
        &[
            "--config",
            "examples/unslop-jev.json",
            "--budget",
            "examples/budget.json5",
            "--plan",
            "--cache-dir",
            cache_arg,
            "-",
        ],
        b"Clean.",
    );
    assert_eq!(
        plan.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&plan.stderr)
    );
    assert!(!cache.exists());
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&plan.stdout).unwrap()["cached_decisions"],
        0
    );
    for value in ["0", "31536001"] {
        assert_eq!(
            run(&["--cache-ttl-seconds", value, "-"], b"").status.code(),
            Some(2)
        );
    }
}

#[test]
fn decision_cache_bypass_avoids_storage_even_for_remote_rules() {
    let root = std::env::temp_dir().join(format!("lint-cache-bypass-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let budget = root.join("budget.json");
    std::fs::write(
        &budget,
        r#"{
        "source":"test", "budget_usd":0,
        "models":{"typesafe/jev-1.14":{"per_request":1,"input_per_million":0,
        "output_per_million":0,"bytes_per_token":4,"output_tokens":0}}
    }"#,
    )
    .unwrap();
    let document = root.join("input.md");
    std::fs::write(&document, "Clean.").unwrap();
    let cache = root.join("cache");
    let command = |bypass: bool, explicit: bool| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        cmd.arg("check");
        cmd.current_dir(workspace_root());
        cmd.args([
            "--config",
            "examples/unslop-jev.json",
            "--no-env-file",
            "--budget",
        ])
        .arg(&budget)
        .arg(&document)
        .env("OMNICALIBER_CACHE_DIR", &cache)
        .env("OMNICALIBER_CACHE_NAMESPACE", "ci")
        .env("OPENROUTER_API_KEY", "test-key");
        if explicit {
            cmd.env("OMNICALIBER_CACHE_NAMESPACE", "")
                .args(["--cache-namespace", "override", "--cache-dir"])
                .arg(root.join("explicit"));
        }
        if bypass {
            cmd.arg("--no-cache");
        }
        cmd.output().unwrap()
    };
    let bypass = command(true, false);
    assert_eq!(bypass.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&bypass.stderr).contains("budget exhausted"));
    assert!(!cache.exists());
    let overridden = command(false, true);
    assert_eq!(overridden.status.code(), Some(2));
    assert!(root.join("explicit/decisions.sqlite3").exists());
    assert!(!cache.exists());
    let cached = command(false, false);
    assert_eq!(cached.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&cached.stderr).contains("budget exhausted"));
    assert!(cache.join("decisions.sqlite3").exists());
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn slop_prose_and_html_are_local_and_keep_evidence() {
    let args = [
        "--config",
        "examples/slop-quality.json5",
        "--rule",
        "omnicaliber/repeated-sentence",
        "-",
    ];
    let sentence = "These eight ordinary words make this sentence long enough.";
    let result = run(&args, format!("{sentence}\n\n{sentence}").as_bytes());
    assert_eq!(result.status.code(), Some(0));
    let output = String::from_utf8(result.stdout).unwrap();
    assert!(output.contains("omnicaliber/repeated-sentence"));
    assert!(output.contains(&format!("-:1:1: {sentence:?}")));
    assert!(output.contains("-:3:1: "));
    let root = std::env::temp_dir().join(format!("lint-slop-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let config = root.join("config.json");
    std::fs::write(
        &config,
        r#"{"rules":{"omnicaliber/html-placeholder-link":{}}}"#,
    )
    .unwrap();
    let args = [
        "--config",
        config.to_str().unwrap(),
        "--format",
        "html",
        "-",
    ];
    assert_eq!(run(&args, b"<a href='#'>Buy</a>").status.code(), Some(0));
    assert_eq!(run(&args, b"<a href='/buy'>Buy</a>").status.code(), Some(0));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn visual_png_planning_skips_ocr_and_unsupported_formats() {
    let root = std::env::temp_dir().join(format!("lint-visual-plan-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let config = root.join("config.json");
    let image = root.join("image.png");
    std::fs::write(
        &config,
        common::only_text(
            r#"{"rules":{"omnicaliber/image-visual-decision-model":{}},"extractors":{"image-ocr":{"backend":"command","command":"/nonexistent-ocr"}}}"#,
        ),
    )
    .unwrap();
    std::fs::write(
        &image,
        resvg::tiny_skia::Pixmap::new(8, 4)
            .unwrap()
            .encode_png()
            .unwrap(),
    )
    .unwrap();
    let invoke = |format: &str| {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg("check")
            .current_dir(workspace_root())
            .args([
                "--config",
                config.to_str().unwrap(),
                "--format",
                format,
                "--budget",
                "examples/budget.json5",
                "--plan",
                "--no-env-file",
                image.to_str().unwrap(),
            ])
            .env_remove("OPENROUTER_API_KEY")
            .output()
            .unwrap()
    };
    let output = invoke("image");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["entries"].as_array().unwrap().len(), 1);
    let output = invoke("html");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("skipped omnicaliber/image-visual-decision-model")
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["entries"], serde_json::json!([]));
    std::fs::write(&image, b"not a PNG").unwrap();
    let output = invoke("image");
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("decodable PNG")
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn structured_examples_report_source_and_record_identity() {
    // omnicaliber/json-schema is error-severity and gates the run; omnicaliber/no-em-dash and
    // omnicaliber/em-dash-frequency are advisory, so a record with only those exits 0.
    for (config, path, count, exit) in [
        (
            "examples/structured-api.json",
            "examples/structured/api.yaml",
            3,
            1,
        ),
        (
            "examples/structured-dataset.json",
            "examples/structured/conversations.jsonl",
            2,
            0,
        ),
    ] {
        let output = run(&["--config", config, path], b"");
        assert_eq!(output.status.code(), Some(exit), "{output:?}");
        let text = String::from_utf8(output.stdout).unwrap();
        assert_eq!(text.matches("\n  record ").count(), count, "{text}");
    }
    let result = run(&["--config", "examples/structured-dataset.json", "--format", "jsonl", "-"], b"bad\n{\"id\":\"a\",\"messages\":[{\"role\":\"assistant\",\"content\":\"one\\u2014two\"}]}\n");
    assert_eq!(result.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&result.stderr).contains("JSONL line 1"));
    let text = String::from_utf8(result.stdout).unwrap();
    assert!(text.contains("-:2:"));
    assert!(text.contains("  record \"a\", field \"/messages/0/content\"\n"));
}

#[test]
fn ndjson_detection_and_failed_jsonl_do_not_overwrite_baselines() {
    let root = std::env::temp_dir().join(format!("structured-cli-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let config = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/json-schema.json");
    std::fs::write(root.join("input.NDJSON"), "{\"title\":3}\nbroken\n").unwrap();
    std::fs::write(root.join("baseline.json"), "keep this file").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(&root)
        .args([
            "--config",
            config.to_str().unwrap(),
            "--write-baseline",
            "baseline.json",
            "input.NDJSON",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert_eq!(
        std::fs::read_to_string(root.join("baseline.json")).unwrap(),
        "keep this file"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn email_stdin_selection_and_unsupported_formats() {
    let args = [
        "--config",
        "examples/email.json",
        "--format",
        "email",
        "--rule",
        "omnicaliber/email-unresolved-template",
        "-",
    ];
    let result = run(&args, b"Subject: Hi {{name}}\n\nHello");
    assert_eq!(result.status.code(), Some(1));
    let output = String::from_utf8(result.stdout).unwrap();
    assert!(
        output.contains("-:1:13: error: omnicaliber/email-unresolved-template:"),
        "{output}"
    );
    assert!(output.contains("{{name}}"));
    assert_eq!(
        run(&args, b"Subject: Hi Ada\n\nHello").status.code(),
        Some(0)
    );
    assert_eq!(
        run(&args, b"Content-Transfer-Encoding: base64\n\n%%%")
            .status
            .code(),
        Some(2)
    );
    let wrong = run(
        &[
            "--verbose",
            "--config",
            "examples/email.json",
            "--format",
            "markdown",
            "-",
        ],
        b"text",
    );
    assert_eq!(wrong.status.code(), Some(0));
    assert!(
        String::from_utf8(wrong.stderr)
            .unwrap()
            .contains("email rules require email input")
    );
    let wrong = run(
        &[
            "--verbose",
            "--config",
            "examples/html-seo.json",
            "--format",
            "email",
            "-",
        ],
        b"Subject: hello\n\nbody",
    );
    assert_eq!(wrong.status.code(), Some(0));
    assert!(
        String::from_utf8(wrong.stderr)
            .unwrap()
            .contains("does not support email")
    );
}

#[test]
fn email_extensions_overrides_mixed_inputs_and_baselines() {
    let directory = std::env::temp_dir().join(format!("omnicaliber-email-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("mail.EML"), "Subject: Hi {{name}}\n\nHello").unwrap();
    std::fs::write(directory.join("note.md"), "clean prose").unwrap();
    std::fs::write(
        directory.join("omnicaliber.json"),
        r#"{
        "rules": {},
        "overrides": [{"files": ["*.EML"], "rules": {"omnicaliber/email-unresolved-template": {}}}]
    }"#,
    )
    .unwrap();
    let invoke = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg("check")
            .current_dir(&directory)
            .args(args)
            .output()
            .unwrap()
    };
    let result = invoke(&["mail.EML", "note.md"]);
    assert_eq!(
        result.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(
        String::from_utf8(result.stdout)
            .unwrap()
            .contains("mail.EML:1:13: error: omnicaliber/email-unresolved-template:")
    );
    assert_eq!(
        invoke(&["--write-baseline", "accepted.json", "mail.EML", "note.md"])
            .status
            .code(),
        Some(0)
    );
    assert_eq!(
        invoke(&["--baseline", "accepted.json", "mail.EML", "note.md"])
            .status
            .code(),
        Some(0)
    );
    std::fs::write(
        directory.join("mail.EML"),
        "Subject: Hi {{name}}\n\nHello {{company}}",
    )
    .unwrap();
    assert_eq!(
        invoke(&["--baseline", "accepted.json", "mail.EML"])
            .status
            .code(),
        Some(1)
    );
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn csv_detection_stdin_and_incomplete_runs() {
    let result = run(
        &[
            "--config",
            "examples/csv.json",
            "examples/structured/catalog.csv",
        ],
        b"",
    );
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    let text = String::from_utf8_lossy(&result.stdout);
    assert!(text.contains("  record \"002\", field \"/description\"\n"));
    for (source, code) in [
        ("id,description\n001,clean\n", 0),
        ("id,description\n001,bad—text\n", 0),
        ("id,description\nbroken\n002,bad—text\n", 2),
        ("id,id\n001,002", 2),
    ] {
        let result = run(
            &["--config", "examples/csv.json", "--format", "csv", "-"],
            source.as_bytes(),
        );
        assert_eq!(result.status.code(), Some(code), "{result:?}");
    }
    let result = run(
        &["--config", "examples/csv.json", "--format", "csv", "-"],
        &[0xff],
    );
    assert_eq!(result.status.code(), Some(2));
}

#[tokio::test]
async fn structured_cli_agrees_with_library_for_partial_input_and_empty_plan() {
    use omnicaliber_core::{
        artifacts::structured::Input, config::Config, execution::lint_structured,
    };
    // The in-process comparison evaluates omnicaliber/no-em-dash, which lives in the
    // rules-unslop crate (ADR 0025); install its providers. The spawned CLI
    // installs them itself. Fixtures resolve from the repo root.

    let root = workspace_root();
    let config = serde_json::from_str::<Config>(
        &std::fs::read_to_string(root.join("examples/structured-dataset.json")).unwrap(),
    )
    .unwrap()
    .compile(common::registry(), &root)
    .unwrap();
    let source = b"bad\n{\"id\":\"a\",\"messages\":[{\"role\":\"assistant\",\"content\":\"one\\u2014two\"}]}\n";
    let input = Input::parse_jsonl(std::str::from_utf8(source).unwrap());
    let rules = [common::rule(
        "omnicaliber/no-em-dash",
        serde_json::json!({}),
    )];
    let report = lint_structured(&input, &config.structured(None).unwrap(), &rules, None).await;
    assert!(!report.planned());
    let report = report.into_artifacts().remove(0);
    let output = run(
        &[
            "--config",
            "examples/structured-dataset.json",
            "--rule",
            "omnicaliber/no-em-dash",
            "--format",
            "jsonl",
            "-",
        ],
        source,
    );
    assert_eq!(output.status.code(), Some(2));
    let text = String::from_utf8(output.stdout).unwrap();
    assert_eq!(text.matches("\n  record ").count(), report.findings().len());
    let address = report.findings()[0].primary().structured.as_ref().unwrap();
    assert!(
        text.contains(&format!(
            "  record {:?}, field {:?}\n",
            address.record_id.as_ref().unwrap(),
            address.field_pointer
        )),
        "{text}"
    );
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains(&report.execution_errors()[0].message)
    );
    let output = run(
        &[
            "--config",
            "examples/json-schema.json",
            "--format",
            "jsonl",
            "--budget",
            "examples/budget.json5",
            "--plan",
            "-",
        ],
        b"",
    );
    assert_eq!(output.status.code(), Some(0));
    let plan: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(plan["planning"], true);
    assert_eq!(plan["entries"], serde_json::json!([]));
}

#[test]
fn planning_names_the_service_that_a_dropped_rule_needs() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("omnicaliber.json");
    let rules = r#"{"rules":{"omnicaliber/unslop-decision-model":{},"omnicaliber/url-reachability":{},"omnicaliber/references-exist":{}}}"#;
    std::fs::write(&config, rules).unwrap();
    let output = run(
        &[
            "--config",
            config.to_str().unwrap(),
            "--budget",
            "examples/budget.json5",
            "--plan",
            "-",
        ],
        b"A [link](http://127.0.0.1:1/never-requested) in one sentence.",
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let plan: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let entries = plan["entries"].to_string();
    assert!(
        entries.contains("omnicaliber/unslop-decision-model"),
        "{entries}"
    );
    let notes = String::from_utf8(output.stderr).unwrap();
    for note in [
        "skipped omnicaliber/url-reachability: this run offers no URL retrieval",
        "skipped omnicaliber/references-exist: this run offers no project files",
    ] {
        assert!(notes.contains(note), "{notes}");
    }
    assert!(!notes.contains("unslop-decision-model"), "{notes}");
}

#[test]
fn watch_rejects_stdin_and_requires_the_flag() {
    // stdin has no inode to watch.
    assert_eq!(run(&["--watch", "-"], b"").status.code(), Some(2));
    // Watch re-runs continuously; a one-shot cost estimate is incompatible.
    assert_eq!(
        run(&["--watch", "--plan", "doc.md"], b"").status.code(),
        Some(2)
    );
    // The tuning options only make sense alongside --watch.
    assert_eq!(
        run(&["--watch-debounce-ms", "100", "doc.md"], b"")
            .status
            .code(),
        Some(2)
    );
    assert_eq!(run(&["--watch-poll", "doc.md"], b"").status.code(), Some(2));
}

#[test]
fn watch_reruns_the_pipeline_on_edits() {
    use std::io::Read;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    let dir = std::env::temp_dir().join(format!("lint-watch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    enable_dash_rule(&dir);
    let doc = dir.join("doc.md");
    std::fs::write(&doc, "clean prose here\n").unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(&dir)
        .args(["--watch", "--watch-debounce-ms", "50", "doc.md"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let collected = Arc::new(Mutex::new(Vec::new()));
    let reader = {
        let collected = Arc::clone(&collected);
        std::thread::spawn(move || {
            let mut buffer = [0u8; 4096];
            while let Ok(read) = stdout.read(&mut buffer) {
                if read == 0 {
                    break;
                }
                collected.lock().unwrap().extend_from_slice(&buffer[..read]);
            }
        })
    };

    // Let the initial clean run settle, then introduce a finding with an atomic
    // save: write a temp file and rename it over the original, replacing the
    // inode the way editors do. The directory watch must still see the change.
    std::thread::sleep(Duration::from_millis(500));
    let temp = dir.join(".doc.md.swap");
    std::fs::write(&temp, "bad\u{2014}prose here\n").unwrap();
    std::fs::rename(&temp, &doc).unwrap();

    // Native file events are not instantaneous; poll generously before giving up.
    let found = (0..100).any(|_| {
        std::thread::sleep(Duration::from_millis(100));
        String::from_utf8_lossy(&collected.lock().unwrap()).contains("omnicaliber/no-em-dash")
    });

    child.kill().unwrap();
    child.wait().unwrap();
    reader.join().unwrap();
    std::fs::remove_dir_all(&dir).ok();
    assert!(found, "watch did not re-run and report the edit's finding");
}

#[test]
#[cfg(unix)]
fn watch_kills_in_flight_ocr_on_a_superseding_edit() {
    use std::io::Read;
    use std::time::{Duration, Instant};

    let dir = std::env::temp_dir().join(format!("lint-watch-cancel-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let image = dir.join("img.png");
    // Eight PNG magic bytes suffice; the stub OCR command never inspects them.
    std::fs::write(&image, b"\x89PNG\r\n\x1a\n").unwrap();

    // A stub OCR command that records its PID and then blocks. If the watcher
    // cancels the superseded cycle, this is killed here, before it reads its input,
    // sleeps out the block, or writes its completion marker.
    let started = dir.join("started.pid");
    let completed = dir.join("completed");
    let ocr = dir.join("slow-ocr");
    common::write_executable(
        &ocr,
        &format!(
            "#!/bin/sh\necho $$ > {started}\n/bin/cat >/dev/null\nsleep 10\ntouch {completed}\n\
             echo '{{\"width\":1,\"height\":1,\"words\":[]}}'\n",
            started = started.display(),
            completed = completed.display(),
        ),
    );

    // Native backends can omit events for identical-byte atomic replacements.
    // Polling isolates the cancellation contract from that event-delivery behavior.
    let mut child = Command::new(env!("CARGO_BIN_EXE_omnicaliber")).arg("check")
        .current_dir(&dir)
        .args([
            "--watch",
            "--watch-poll",
            "--watch-debounce-ms",
            "50",
            "--format",
            "image",
            "--config",
        ])
        .arg(common::config_file(
            &dir,
            None,
            &serde_json::json!({"extractors": {"image-ocr": {"backend": "command", "command": &ocr}}}),
        ))
        .arg("img.png")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();

    // The first cycle starts on launch; wait for its extraction to be mid-flight.
    let deadline = Instant::now() + Duration::from_secs(10);
    while !started.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(started.exists(), "OCR extraction never started");
    let mut pid = String::new();
    std::fs::File::open(&started)
        .unwrap()
        .read_to_string(&mut pid)
        .unwrap();
    let pid = pid.trim().to_owned();

    // Supersede the in-flight extraction with an atomic rename, as an editor saves.
    let temp = dir.join(".img.png.swap");
    std::fs::write(&temp, b"\x89PNG\r\n\x1a\n").unwrap();
    std::fs::rename(&temp, &image).unwrap();

    // The superseded extraction must die well before its 10s block would elapse;
    // were it not cancelled, this PID would stay alive until then.
    let alive = |pid: &str| {
        std::process::Command::new("/bin/kill")
            .args(["-0", pid])
            .output()
            .unwrap()
            .status
            .success()
    };
    let killed = (0..80).any(|_| {
        std::thread::sleep(Duration::from_millis(100));
        !alive(&pid)
    });

    child.kill().unwrap();
    child.wait().unwrap();
    let saw_completion = completed.exists();
    std::fs::remove_dir_all(&dir).ok();
    assert!(killed, "superseded OCR extraction was not killed");
    assert!(
        !saw_completion,
        "superseded OCR extraction ran to completion"
    );
}

#[test]
fn min_severity_and_quiet_filter_display_without_changing_the_gate() {
    let directory =
        std::env::temp_dir().join(format!("omnicaliber-min-severity-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let invoke = |config: &str, args: &[&str]| {
        std::fs::write(directory.join("omnicaliber.json"), config).unwrap();
        std::fs::write(directory.join("input.md"), "one—two—three\n").unwrap();
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg("check")
            .current_dir(&directory)
            .args(args)
            .arg("input.md")
            .output()
            .unwrap()
    };

    // omnicaliber/no-em-dash defaults to `warning`; omnicaliber/em-dash-frequency to `info`.
    let advisory = r#"{"rules":{"omnicaliber/no-em-dash":{},"omnicaliber/em-dash-frequency":{"options": {"max_per_1000_words":0}}}}"#;

    // Unfiltered: both severities print, and advisory findings do not fail the run.
    let shown = invoke(advisory, &[]);
    let out = String::from_utf8(shown.stdout).unwrap();
    assert_eq!(shown.status.code(), Some(0));
    assert!(out.contains("warning: omnicaliber/no-em-dash:"), "{out}");
    assert!(
        out.contains("info: omnicaliber/em-dash-frequency:"),
        "{out}"
    );

    // Floor at `warning` hides the `info` finding but keeps the `warning` one;
    // the exit code is unchanged.
    let warned = invoke(advisory, &["--min-severity", "warning"]);
    let out = String::from_utf8(warned.stdout).unwrap();
    assert_eq!(warned.status.code(), Some(0));
    assert!(out.contains("warning: omnicaliber/no-em-dash:"), "{out}");
    assert!(!out.contains("omnicaliber/em-dash-frequency:"), "{out}");

    // Both flags hide every advisory finding,
    // and the run still exits 0 because nothing gated.
    for quiet in [vec!["--quiet"], vec!["--min-severity", "error"]] {
        let hushed = invoke(advisory, &quiet);
        let out = String::from_utf8(hushed.stdout).unwrap();
        assert_eq!(hushed.status.code(), Some(0), "{quiet:?}");
        assert!(out.is_empty(), "{out}");
    }

    // An `error`-severity finding is never hidden by a display filter, and the
    // gate still fails: filtering is a view, gating is policy.
    let blocking = r#"{"rules":{"omnicaliber/no-em-dash":{"severity":"error"}}}"#;
    let gated = invoke(blocking, &["--quiet"]);
    let out = String::from_utf8(gated.stdout).unwrap();
    assert_eq!(gated.status.code(), Some(1));
    assert!(out.contains("error: omnicaliber/no-em-dash:"), "{out}");

    // Only one flag can set the severity threshold.
    assert_eq!(
        invoke(advisory, &["--quiet", "--min-severity", "warning"])
            .status
            .code(),
        Some(2)
    );

    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn output_format_json_is_a_versioned_document() {
    // Run from the crate root so the repo config overrides omnicaliber/no-em-dash to `error`.
    let result = run(&["--output-format", "json", "-"], "a — b".as_bytes());
    assert_eq!(result.status.code(), Some(1));
    let document: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(document["version"], 4);
    assert_eq!(document["completion"], "complete");
    assert_eq!(document["gate"], "findings");
    let artifact = &document["artifacts"][0];
    assert_eq!(artifact["path"], "-");
    let finding = &artifact["findings"][0];
    assert_eq!(finding["rule_id"], "omnicaliber/no-em-dash");
    assert_eq!(finding["producer"]["runner"], "builtin");
    assert_eq!(finding["severity"], "error");
    let fragment = &finding["fragments"][0];
    assert_eq!(fragment["line"], 1);
    assert!(fragment["column"].is_number());
    assert!(fragment["span"]["start"].is_number());
    assert!(fragment["span"]["end"].is_number());
    assert!(artifact["snapshot"].is_object());
}

#[test]
fn output_format_sarif_is_a_2_1_0_log() {
    let result = run(&["--output-format", "sarif", "-"], "a — b".as_bytes());
    assert_eq!(result.status.code(), Some(1));
    let log: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(log["version"], "2.1.0");
    let run0 = &log["runs"][0];
    assert_eq!(run0["tool"]["driver"]["name"], "omnicaliber");
    // Rule metadata is present and referenced by index, as GitHub expects.
    assert_eq!(
        run0["tool"]["driver"]["rules"][0]["id"],
        "omnicaliber/no-em-dash"
    );
    let result0 = &run0["results"][0];
    assert_eq!(result0["ruleId"], "omnicaliber/no-em-dash");
    assert_eq!(result0["properties"]["runner"], "builtin");
    assert_eq!(result0["ruleIndex"], 0);
    assert_eq!(result0["level"], "error");
    assert_eq!(result0["kind"], "fail");
    let region = &result0["locations"][0]["physicalLocation"]["region"];
    assert!(region["startLine"].is_number());
    assert!(region["byteOffset"].is_number());
    assert!(region["byteLength"].is_number());

    let native = omnicaliber_core::execution::lint_document_sync(
        &omnicaliber_core::artifacts::markdown::Document::parse("a — b"),
        &[common::rule(
            "omnicaliber/no-em-dash",
            serde_json::json!({}),
        )],
    );
    let expected = omnicaliber_core::finding_management::baseline::diagnostic_digest(
        &native.artifacts()[0].findings()[0],
    )
    .unwrap();
    assert_eq!(
        result0["partialFingerprints"]["omnicaliberEvidence/v1"],
        expected
    );
}

#[test]
fn output_format_is_a_view_and_never_changes_the_exit_code() {
    // A finding exits 1 and a clean run exits 0 under every format, because format
    // selection is a pure view over the already-gated findings.
    for (input, expected) in [("a — b", Some(1)), ("clean prose", Some(0))] {
        let bytes = input.as_bytes();
        let text = run(&["-"], bytes).status.code();
        assert_eq!(text, expected, "text {input:?}");
        assert_eq!(
            run(&["--output-format", "json", "-"], bytes).status.code(),
            expected,
            "json {input:?}"
        );
        assert_eq!(
            run(&["--output-format", "sarif", "-"], bytes).status.code(),
            expected,
            "sarif {input:?}"
        );
    }
    // A clean run still emits a valid, empty document.
    let clean = run(&["--output-format", "sarif", "-"], b"clean prose");
    let log: serde_json::Value = serde_json::from_slice(&clean.stdout).unwrap();
    assert_eq!(log["runs"][0]["results"].as_array().unwrap().len(), 0);
}

#[test]
fn explain_prints_rule_documentation() {
    let output = invoke_cli(&["rule", "explain", "omnicaliber/no-em-dash"], b"");
    assert_eq!(output.status.code(), Some(0));
    let text = String::from_utf8(output.stdout).unwrap();
    // The three sections a rule doc always carries.
    assert!(text.contains("What it does:"));
    assert!(text.contains("Why it matters:"));
    assert!(text.contains("How to fix:"));
    // The facts line and a fragment of the rationale.
    assert!(text.contains("warning severity, prose"));
    assert!(text.contains("unslop suite, stable, opt-in"));
    assert!(text.contains("AI-writing tell"));
    assert!(!text.contains("can depend on other files"));

    let output = invoke_cli(&["rule", "explain", "omnicaliber/sync"], b"");
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("can depend on other files"), "{text}");
}

#[test]
fn explain_rejects_unknown_rule() {
    let output = invoke_cli(&["rule", "explain", "not-a-rule"], b"");
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("unknown rule: not-a-rule")
    );
}

#[test]
fn aggregate_output_is_deterministically_ordered_across_files() {
    // Workers complete out of input order, so the document must be sorted to stay
    // stable across runs. Two files, passed reverse-sorted, each with a finding.
    let directory = std::env::temp_dir().join(format!("omnicaliber-order-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    enable_dash_rule(&directory);
    std::fs::write(directory.join("b.md"), "beta — two").unwrap();
    std::fs::write(directory.join("a.md"), "alpha — one").unwrap();
    let invoke = || {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg("check")
            .args([
                "--rule",
                "omnicaliber/no-em-dash",
                "--output-format",
                "json",
                "b.md",
                "a.md",
            ])
            .current_dir(&directory)
            .output()
            .unwrap()
            .stdout
    };
    let first = invoke();
    let document: serde_json::Value = serde_json::from_slice(&first).unwrap();
    let paths: Vec<&str> = document["artifacts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|finding| finding["path"].as_str().unwrap())
        .collect();
    assert_eq!(
        paths,
        ["a.md", "b.md"],
        "sorted by path, not argument order"
    );
    for _ in 0..3 {
        assert_eq!(invoke(), first, "stable across runs");
    }
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn commands_reject_mixed_operations_and_unused_options() {
    for args in [
        &["rule", "list", "--fix", "missing.md"][..],
        &["rule", "list", "--write-baseline", "report.json"],
        &["rule", "explain", "omnicaliber/no-em-dash", "missing.md"],
        &["--fix", "rule", "list"],
        &["--no-cache", "describe"],
        &["describe", "--no-cache"],
        &["server", "--env-file", "missing.env"],
        &["plugin", "test", "manifest.json"],
        &["--list-rules"],
        &["plugins", "test", "suite.json"],
        &["README.md"],
        &["checks", "README.md"],
        &["--explain", "omnicaliber/no-em-dash"],
    ] {
        let output = invoke_cli(args, b"");
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("Usage:"),
            "{args:?}"
        );
    }
}

#[test]
fn discovers_directories_globs_and_ignores() {
    // A tree with a nested lintable file, a non-lintable extension, hidden
    // files, a gitignored file, and a gitignored directory.
    let directory =
        std::env::temp_dir().join(format!("omnicaliber-discovery-{}", std::process::id()));
    let docs = directory.join("docs");
    std::fs::create_dir_all(docs.join("sub")).unwrap();
    enable_dash_rule(&directory);
    let version_control = [".git", ".hg", ".jj", ".sl", ".svn"];
    for name in version_control {
        std::fs::create_dir_all(directory.join(name)).unwrap();
        std::fs::write(directory.join(name).join("description.md"), "v—c").unwrap();
    }
    for name in [".github", "node_modules"] {
        std::fs::create_dir_all(directory.join(name)).unwrap();
    }
    for (path, body) in [
        (".github/ci.yaml", "name: c—i"),
        ("docs/a.md", "a—one"),
        ("docs/sub/b.md", "b—two"),
        ("docs/c.txt", "c—txt"),
        ("docs/skip.md", "s—kip"),
        ("docs/.hidden.md", "h—idden"),
        ("docs/.env", "e—nv"),
        ("node_modules/d.md", "n—m"),
    ] {
        std::fs::write(directory.join(path), body).unwrap();
    }
    std::fs::write(
        directory.join(".gitignore"),
        "docs/skip.md\nnode_modules/\n",
    )
    .unwrap();

    let invoke = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg("check")
            .current_dir(&directory)
            .args(args)
            .output()
            .unwrap()
    };
    let paths = |output: &Output| String::from_utf8(output.stdout.clone()).unwrap();

    // A glob recurses, respects .gitignore, reads hidden files, skips non-lintable
    // extensions, and reports in sorted order. omnicaliber/no-em-dash is a warning here, so
    // the run still exits 0; the diagnostics name which files were checked.
    let globbed = invoke(&["docs/**/*.md"]);
    assert_eq!(globbed.status.code(), Some(0));
    let out = paths(&globbed);
    assert!(out.contains("docs/a.md:"), "{out}");
    assert!(out.contains("docs/sub/b.md:"), "{out}");
    assert!(!out.contains("skip.md"), "{out}");
    assert!(out.contains("docs/.hidden.md:"), "{out}");
    assert!(!out.contains("c.txt"), "{out}");
    assert!(!out.contains("node_modules"), "{out}");

    // A bare directory walks the same way as `<dir>/**`.
    let walked = paths(&invoke(&["docs"]));
    assert!(walked.contains("docs/a.md:"), "{walked}");
    assert!(walked.contains("docs/sub/b.md:"), "{walked}");
    assert!(!walked.contains("skip.md"), "{walked}");

    // --no-ignore stops reading .gitignore, so the ignored file reappears.
    // Version-control metadata is never project content, so it stays out.
    let unignored = invoke(&["--no-ignore", "--output-format", "json", "."]);
    let report: serde_json::Value = serde_json::from_slice(&unignored.stdout).unwrap();
    let checked: Vec<_> = report["artifacts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|artifact| artifact["path"].as_str().unwrap())
        .collect();
    assert!(checked.contains(&"docs/skip.md"), "{checked:?}");
    assert!(checked.contains(&".github/ci.yaml"), "{checked:?}");
    assert!(
        !checked.iter().any(|path| version_control
            .iter()
            .any(|name| path.starts_with(&format!("{name}/")))),
        "{checked:?}"
    );

    // Naming a version-control directory walks it.
    let named = paths(&invoke(&[".git"]));
    assert!(named.contains(".git/description.md:"), "{named}");

    // A literal path is always checked, even when .gitignore would exclude it:
    // filtering applies to discovery, not to an explicitly named file.
    let literal = paths(&invoke(&["docs/skip.md"]));
    assert!(literal.contains("docs/skip.md:"), "{literal}");

    // An existing file whose name contains a glob metacharacter stays reachable
    // by naming it: an existing path wins over glob interpretation.
    std::fs::write(directory.join("lit[1].md"), "w—eird").unwrap();
    let bracketed = paths(&invoke(&["lit[1].md"]));
    assert!(bracketed.contains("lit[1].md:"), "{bracketed}");

    // --format sets how files are read, not which ones are discovered. Otherwise
    // a model rule could send a file such as .env to a provider.
    for input in ["docs", "docs/**/*"] {
        let forced = paths(&invoke(&["--format", "text", input]));
        assert!(forced.contains("docs/a.md:"), "{forced}");
        assert!(!forced.contains("docs/c.txt:"), "{forced}");
        assert!(!forced.contains("docs/.env:"), "{forced}");
    }
    let named = paths(&invoke(&["--format", "text", "docs/.env"]));
    assert!(named.contains("docs/.env:"), "{named}");

    // A glob that matches nothing is a usage error, like an unmatched pattern.
    let unmatched = invoke(&["docs/**/*.rst"]);
    assert_eq!(unmatched.status.code(), Some(2));
    assert!(
        String::from_utf8(unmatched.stderr)
            .unwrap()
            .contains("no lintable files matched")
    );

    // A directory with no lintable files is likewise an error rather than an
    // empty, silently-successful run.
    let empty = directory.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    std::fs::write(empty.join("only.txt"), "x—y").unwrap();
    assert_eq!(invoke(&["empty"]).status.code(), Some(2));

    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn configuration_excludes_files_from_discovery_only() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    for path in ["docs/a.md", "docs/fixtures/b.md", "other/c.md", "logo.png"] {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "a—b").unwrap();
    }
    let configure = |exclude: &str| {
        std::fs::write(
            root.join("omnicaliber.json5"),
            format!("{{exclude: [{exclude}], rules: {{'omnicaliber/no-em-dash': {{}}}}}}"),
        )
        .unwrap();
    };
    let execute = |cwd: &str, args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(root.join(cwd))
            .args(args)
            .output()
            .unwrap()
    };
    let invoke = |cwd: &str, args: &[&str]| execute(cwd, &[&["check"][..], args].concat());
    let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).unwrap();
    // Every spelling of a directory pattern covers its contents.
    for exclude in [
        "'docs/fixtures'",
        "'docs/fixtures/'",
        "'docs/fixtures/**'",
        "'docs/fixtures/**/'",
        "'**/fixtures'",
    ] {
        configure(exclude);
        let out = text(&invoke("", &["."]).stdout);
        assert!(out.contains("docs/a.md:"), "{exclude}: {out}");
        assert!(!out.contains("fixtures"), "{exclude}: {out}");
    }
    configure("'docs/fixtures/**', '**/*.png'");

    let baseline = root.join("baseline.txt");
    std::fs::write(&baseline, r#"{"version":4,"entries":{}}"#).unwrap();
    for args in [
        &["."][..],
        &["--no-ignore", "."],
        &["**/*.md"],
        &["--baseline", "baseline.txt", "."],
    ] {
        let output = invoke("", args);
        assert_eq!(output.status.code(), Some(0), "{args:?}: {output:?}");
        let out = text(&output.stdout);
        assert!(out.contains("docs/a.md:"), "{args:?}: {out}");
        assert!(out.contains("other/c.md:"), "{args:?}: {out}");
        assert!(!out.contains("fixtures"), "{args:?}: {out}");
    }

    // `describe` reports the same files.
    let described = text(&execute("", &["describe", "."]).stdout);
    assert!(described.contains("docs/a.md"), "{described}");
    assert!(!described.contains("fixtures"), "{described}");

    // Patterns resolve against the configuration directory, not the current one.
    let nested = invoke("docs", &["--config", "../omnicaliber.json5", "."]);
    let out = text(&nested.stdout);
    assert!(out.contains("a.md:"), "{nested:?}");
    assert!(!out.contains("fixtures"), "{out}");

    // Naming the file directly still checks it.
    let literal = text(&invoke("", &["docs/fixtures/b.md"]).stdout);
    assert!(literal.contains("docs/fixtures/b.md:"), "{literal}");

    // An input that is entirely excluded fails and says why.
    for input in ["docs/fixtures", "docs/fixtures/*.md"] {
        let output = invoke("", &[input]);
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        let error = text(&output.stderr);
        assert!(
            error.contains("`exclude` in the configuration skipped some paths"),
            "{error}"
        );
    }

    // An invalid pattern fails even when no argument needs discovery.
    for (pattern, message) in [
        ("'../outside/**'", "exclude: invalid relative glob"),
        (
            "'!docs/a.md'",
            "exclude: negated patterns are not supported",
        ),
        ("'/'", "exclude: invalid relative glob: \"/\""),
        ("'docs//'", "exclude: invalid directory pattern"),
        ("'{docs/,other/}'", "exclude: invalid directory pattern"),
    ] {
        configure(pattern);
        for input in [".", "docs/a.md"] {
            let output = invoke("", &[input]);
            assert_eq!(output.status.code(), Some(2), "{output:?}");
            let error = text(&output.stderr);
            assert!(error.contains(message), "{error}");
        }
    }
}

/// Hooks pass changed files by name, so `--force-exclude` filters those too.
#[test]
fn force_exclude_applies_to_named_files() {
    let directory = tempfile::tempdir().unwrap();
    // Exclusion doesn't resolve symlinks, and macOS's temporary path has one.
    let root = &directory.path().canonicalize().unwrap();
    for path in ["docs/a.md", "vendor/x.md", "vendor/y.md"] {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "a—b").unwrap();
    }
    std::fs::write(
        root.join("omnicaliber.json5"),
        "{exclude: ['vendor'], rules: {'omnicaliber/no-em-dash': {severity: 'error'}}}",
    )
    .unwrap();
    let invoke = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg("check")
            .current_dir(root)
            .args(["--no-env-file", "--force-exclude"])
            .args(args)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        (
            output.status.code(),
            String::from_utf8(output.stdout).unwrap(),
            String::from_utf8(output.stderr).unwrap(),
        )
    };

    // Files that remain are checked, and the run reports what it skipped.
    let absolute = root.join("vendor/y.md");
    let (code, out, error) = invoke(&["docs/a.md", "./vendor/x.md", absolute.to_str().unwrap()]);
    assert_eq!(code, Some(1), "{error}");
    assert!(out.contains("docs/a.md:"), "{out}");
    assert!(!out.contains("vendor"), "{out}");
    assert_eq!(
        error,
        "`exclude` in the configuration skipped 2 named files\n"
    );

    for mode in [&[][..], &["--selection", "configured"]] {
        let args = [mode, &["--rule", "omnicaliber/no-em-dash", "vendor/x.md"]].concat();
        for flags in [&["--force-exclude"][..], &["--force-exclude", "--watch"]] {
            let output = discovery_output(root, &[flags, &args].concat(), 2);
            assert!(String::from_utf8_lossy(&output.stderr).contains("can't check any input"));
        }
    }
    for args in [
        &["vendor/x.md"][..],
        &["--fix", "vendor/x.md"],
        &["--watch", "vendor/x.md"],
    ] {
        let (code, out, error) = invoke(args);
        assert_eq!(code, Some(0), "{args:?}: {error}");
        assert_eq!(out, "", "{args:?}");
        assert_eq!(
            error, "`exclude` in the configuration skipped 1 named file; no files to check\n",
            "{args:?}"
        );
    }

    // Machine-readable output is still one valid document.
    let (code, out, _) = invoke(&["--output-format", "json", "vendor/x.md"]);
    assert_eq!(code, Some(0));
    let report: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(report["artifacts"], serde_json::json!([]));

    // A run that checked nothing must not erase recorded findings.
    let baseline = root.join("base.json");
    assert_eq!(
        invoke(&["--write-baseline", "base.json", "docs/a.md"]).0,
        Some(0)
    );
    let recorded = std::fs::read(&baseline).unwrap();
    let (code, _, error) = invoke(&["--write-baseline", "base.json", "vendor/x.md"]);
    assert_eq!(code, Some(2), "{error}");
    assert!(error.contains("the baseline was not written"), "{error}");
    assert_eq!(std::fs::read(&baseline).unwrap(), recorded);

    // The flag leaves other inputs alone: an excluded directory is still a
    // usage error, and a missing file that no pattern covers is still reported.
    assert_eq!(invoke(&["vendor"]).0, Some(2));
    assert_eq!(invoke(&["docs/missing.md"]).0, Some(2));
}

#[test]
fn published_pre_commit_hook_matches_the_cli() {
    let hook = include_str!("../../.pre-commit-hooks.yaml");
    let field = |name: &str| {
        hook.lines()
            .find_map(|line| line.trim().strip_prefix(name)?.strip_prefix(": "))
            .unwrap()
    };
    assert_eq!(field("types"), "[]");
    assert_eq!(field("types_or"), "[file, symlink]");
    assert_eq!(field("args"), r#"["--"]"#);
    assert!(!hook.contains("files:"));

    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let config = root.join("omnicaliber.json5");
    let check = |files: &[&str]| {
        let mut command = field("entry").split_whitespace();
        assert_eq!(command.next(), Some("omnicaliber"));
        run_with_input(
            tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
                .current_dir(root)
                .args(command)
                .args(files),
            b"",
        )
    };
    std::fs::write(&config, "{exclude: ['vendor'], rules: {}}").unwrap();
    std::fs::create_dir(root.join("vendor")).unwrap();
    std::fs::write(root.join("vendor/x.md"), "x").unwrap();
    for name in ["--fix", "-", "x[1].pin", "binary.bin"] {
        std::fs::write(root.join(name), [0xff]).unwrap();
        assert!(check(&["--", name]).status.success());
    }
    assert_eq!(check(&["--", "*.pin"]).status.code(), Some(2));
    let excluded = check(&["vendor/x.md"]);
    assert_eq!(excluded.status.code(), Some(0), "{excluded:?}");

    std::fs::write(root.join("guide.md"), "a—b").unwrap();
    std::fs::write(root.join("other.md"), "ok").unwrap();
    std::fs::write(root.join("other.json5"), "{").unwrap();
    let initial = check(&["omnicaliber.json5"]);
    assert_eq!(initial.status.code(), Some(0), "{initial:?}");

    std::fs::write(
        &config,
        "{rules: {'omnicaliber/no-em-dash': {severity: 'error'}}}",
    )
    .unwrap();
    for files in [
        &["omnicaliber.json5"][..],
        &["other.md", "omnicaliber.json5"],
    ] {
        let output = check(files);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let findings = String::from_utf8(output.stdout).unwrap();
        assert!(
            findings.contains("guide.md:1:2: error: omnicaliber/no-em-dash"),
            "{findings}"
        );
    }
    let focused = check(&["other.md"]);
    assert_eq!(focused.status.code(), Some(0), "{focused:?}");

    std::fs::write(root.join("example.pdf"), "a—b").unwrap();
    let custom = check(&["--format", "markdown", "--", "example.pdf"]);
    assert_eq!(custom.status.code(), Some(1), "{custom:?}");

    let duplicate =
        "The quick brown fox jumps over the lazy dog. The quick brown fox jumps over the lazy dog.";
    std::fs::write(root.join("guide.md"), duplicate).unwrap();
    std::fs::write(
        &config,
        "{rules: {'omnicaliber/repeated-sentence': {severity: 'error'}}}",
    )
    .unwrap();
    let readonly = check(&["--fix", "--unsafe-fixes", "omnicaliber.json5"]);
    assert_eq!(readonly.status.code(), Some(1), "{readonly:?}");
    assert_eq!(
        std::fs::read_to_string(root.join("guide.md")).unwrap(),
        duplicate
    );

    std::fs::write(config, "{").unwrap();
    let invalid = check(&["omnicaliber.json5"]);
    assert_eq!(invalid.status.code(), Some(2), "{invalid:?}");
}

/// Discovery and rule selection share one read, so a pipe works as `--config`.
#[cfg(unix)]
#[test]
fn directory_inputs_accept_a_piped_configuration() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("a.md"), "a—b").unwrap();
    let output = run_with_input(
        tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg("check")
            .current_dir(directory.path())
            .args(["--no-env-file", "--config", "/dev/stdin", "."]),
        br#"{"rules":{"omnicaliber/no-em-dash":{"severity":"error"}}}"#,
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
}

fn discovery_output(root: &std::path::Path, args: &[&str], status: i32) -> Output {
    command_output(root, &[&["check"][..], args].concat(), status)
}

fn command_output(root: &std::path::Path, args: &[&str], status: i32) -> Output {
    let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
    command.current_dir(root).args(args).kill_on_drop(true);
    let output = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            tokio::time::timeout(std::time::Duration::from_secs(15), command.output())
                .await
                .unwrap_or_else(|_| panic!("discovery timed out for {args:?}"))
                .unwrap()
        });
    assert_eq!(output.status.code(), Some(status), "{output:?}");
    output
}

#[test]
fn pre_commit_reports_directories_alongside_literal_files() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::write(
        root.join("omnicaliber.json5"),
        "{rules: {'omnicaliber/no-em-dash': {severity: 'error'}}}",
    )
    .unwrap();
    std::fs::create_dir(root.join("docs")).unwrap();
    let hook = |args: &[&str], code| {
        discovery_output(
            root,
            &[&["--force-exclude", "--pre-commit"][..], args].concat(),
            code,
        )
    };
    let rejected = |args: &[&str], directory: &str, command: &str| {
        let output = hook(args, 2);
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(
            stderr.contains(&format!("{directory}: --pre-commit")),
            "{stderr}"
        );
        assert!(stderr.contains(command), "{stderr}");
        assert!(!stderr.contains("requires a directory"), "{stderr}");
        String::from_utf8(output.stdout).unwrap()
    };
    let full = "omnicaliber check --force-exclude .";
    let empty = hook(&["--", "omnicaliber.json5", "docs"], 2);
    let stderr = String::from_utf8(empty.stderr).unwrap();
    assert!(stderr.contains("docs: --pre-commit"), "{stderr}");
    assert!(stderr.contains(full), "{stderr}");
    assert!(stderr.contains("no lintable files"), "{stderr}");

    std::fs::write(root.join("docs/test.md"), "a—b").unwrap();
    std::fs::write(root.join("README.md"), "ok").unwrap();
    std::fs::write(root.join("a[1].md"), "a—b").unwrap();
    let clean = rejected(&["--", "docs", "README.md"], "docs", full);
    assert!(!clean.contains("docs/test.md:"), "{clean}");
    let mixed = rejected(&["--", "a[1].md", "docs"], "docs", full);
    assert!(mixed.contains("a[1].md:"), "{mixed}");
    assert!(!mixed.contains("docs/test.md:"), "{mixed}");
    rejected(
        &["--error-on", "unmatched-override", "--", "."],
        ".",
        "omnicaliber check --force-exclude --error-on unmatched-override .",
    );
    let expanded = rejected(&["--", "omnicaliber.json5", "."], ".", full);
    assert!(expanded.contains("docs/test.md:"), "{expanded}");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("docs", root.join("linked")).unwrap();
        hook(&["--", "linked", "README.md"], 0);
    }
    discovery_output(
        root,
        &["--force-exclude", "--error-on", "unmatched-override", "."],
        1,
    );
}

#[cfg(unix)]
#[test]
fn discovery_does_not_enter_excluded_directories() {
    use std::os::unix::fs::PermissionsExt;
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::write(
        root.join("omnicaliber.json5"),
        "{rules: {'omnicaliber/no-em-dash': {}}}",
    )
    .unwrap();
    let locked = root.join("vendor/locked");
    std::fs::create_dir_all(&locked).unwrap();
    std::fs::write(root.join("a.md"), "a—b").unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read_dir(&locked).is_ok() {
        return; // Root ignores permissions, so there is nothing to observe.
    }
    for args in [["check", "."], ["check", "**/*.md"], ["describe", "."]] {
        let output = command_output(root, &args, 2);
        assert!(String::from_utf8_lossy(&output.stderr).contains("vendor/locked"));
        assert!(String::from_utf8_lossy(&output.stdout).contains("a.md"));
    }
    for exclude in ["vendor", "vendor/", "vendor/**", "vendor/locked/**"] {
        std::fs::write(
            root.join("omnicaliber.json5"),
            format!("{{exclude: ['{exclude}'], rules: {{'omnicaliber/no-em-dash': {{}}}}}}"),
        )
        .unwrap();
        let output = discovery_output(root, &["--no-env-file", "."], 0);
        assert!(output.stderr.is_empty(), "{exclude}: {output:?}");
    }
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(unix)]
#[test]
fn discovery_reports_skipped_symlinks_without_checking_their_contents() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::create_dir(root.join("bundle")).unwrap();
    std::fs::write(
        root.join("omnicaliber.json5"),
        "{rules: {'omnicaliber/max-lines': {severity: 'error', options: {max: 1}}}}",
    )
    .unwrap();
    std::fs::write(root.join("source"), "first\nsecond\n").unwrap();
    std::fs::write(root.join("bundle/ok.md"), "ok\n").unwrap();
    std::os::unix::fs::symlink("../source", root.join("bundle/link.md")).unwrap();
    let strict = "--error-on=skipped-symlink";
    let parse = |args: &[&str], status| {
        let output = discovery_output(root, args, status);
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    let json = parse(&["--output-format", "json", "bundle", "bundle/*.md"], 0);
    assert_eq!(json["artifacts"].as_array().unwrap().len(), 1);
    assert_eq!(json["artifacts"][0]["path"], "bundle/ok.md");
    let notes = json["command"]["notifications"].as_array().unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0]["kind"], "skipped_symlink");
    assert_eq!(notes[0]["path"], "bundle/link.md");
    assert_eq!(notes[0]["level"], "warning");
    assert!(notes[0]["reason"].as_str().unwrap().contains("symlinks"));
    let sarif = parse(&[strict, "--output-format", "sarif", "bundle/*.md"], 2);
    let invocation = &sarif["runs"][0]["invocations"][0];
    assert_eq!(invocation["executionSuccessful"], false);
    let note = &invocation["toolExecutionNotifications"][0];
    assert_eq!(note["descriptor"]["id"], "skipped_symlink");
    assert_eq!(note["level"], "error");
    assert_eq!(note["properties"]["path"], notes[0]["path"]);
    assert_eq!(note["properties"]["reason"], notes[0]["reason"]);
    let only = parse(&[strict, "--output-format", "json", "bundle/l*.md"], 2);
    assert!(
        only["command"]["notifications"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["path"] == "bundle/link.md")
    );
    let baseline = root.join("baseline.json");
    std::fs::write(&baseline, "original").unwrap();
    discovery_output(
        root,
        &[strict, "--write-baseline", "baseline.json", "bundle"],
        2,
    );
    assert_eq!(std::fs::read_to_string(baseline).unwrap(), "original");
    let watch = discovery_output(
        root,
        &[strict, "--watch", "--output-format", "json", "bundle"],
        2,
    );
    assert!(String::from_utf8_lossy(&watch.stderr).contains("link.md"));
    discovery_output(root, &["bundle/link.md"], 1);
    discovery_output(root, &[strict, "bundle", "bundle/link.md"], 1);
}

#[cfg(unix)]
#[test]
fn discovery_counts_only_unchecked_targets_but_strict_checks_every_link_path() {
    use std::os::unix::fs::symlink;
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::write(root.join("AGENTS.md"), "ok").unwrap();
    std::fs::write(
        root.join("omnicaliber.json5"),
        "{exclude: ['excluded.md'], rules: {}}",
    )
    .unwrap();
    symlink("AGENTS.md", root.join("CLAUDE.md")).unwrap();
    let stderr = |args: &[&str], status| {
        String::from_utf8(discovery_output(root, args, status).stderr).unwrap()
    };
    assert_eq!(stderr(&["--no-env-file", "."], 0), "");
    assert!(stderr(&["--error-on=skipped-symlink", "."], 2).contains("CLAUDE.md"));
    std::fs::write(root.join(".ignore"), "ignored.md\n").unwrap();
    std::fs::write(root.join("other.unknown"), "ok").unwrap();
    symlink(".", root.join("folder")).unwrap();
    for name in ["broken", "ignored.md", "excluded.md"] {
        symlink("missing", root.join(name)).unwrap();
    }
    let summary = stderr(&["--no-env-file", "."], 0);
    assert_eq!(summary.lines().count(), 1, "{summary}");
    assert!(summary.contains("Skipped 2 symlinks"), "{summary}");
    let verbose = stderr(&["--verbose", "."], 0);
    for name in ["CLAUDE.md", "broken", "folder"] {
        assert!(verbose.contains(name), "{verbose}");
    }
    assert!(!verbose.contains("ignored.md"));
    assert!(!verbose.contains("excluded.md"));
    let glob = stderr(&["--no-ignore", "--verbose", "*.md"], 0);
    assert!(glob.contains("ignored.md"));
    assert!(!glob.contains("excluded.md"));
    assert!(!glob.contains("folder"));
}

#[cfg(unix)]
#[test]
fn discovery_promotes_only_selected_warnings() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::write(
        root.join("omnicaliber.json5"),
        "{rules: {}, overrides: [{files: ['gone/**'], rules: {}}]}",
    )
    .unwrap();
    std::fs::write(root.join("ok.md"), "ok").unwrap();
    std::os::unix::fs::symlink("ok.md", root.join("alias.md")).unwrap();
    for (warnings, link, pattern) in [
        (vec!["skipped-symlink"], "error", "warning"),
        (vec!["unmatched-override"], "warning", "error"),
        (
            vec!["skipped-symlink", "unmatched-override"],
            "error",
            "error",
        ),
    ] {
        let mut args = vec!["--output-format", "json"];
        for warning in warnings {
            args.extend(["--error-on", warning]);
        }
        args.push(".");
        let output = discovery_output(root, &args, 2);
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let notes = report["command"]["notifications"].as_array().unwrap();
        for (kind, level) in [("unmatched_override", pattern), ("skipped_symlink", link)] {
            assert!(
                notes
                    .iter()
                    .any(|n| n["kind"] == kind && n["level"] == level),
                "{args:?}: {notes:?}"
            );
        }
    }
}

#[cfg(unix)]
#[tokio::test]
async fn discovery_watch_counts_links_to_failed_inputs() {
    use tokio::io::AsyncBufReadExt;
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::write(root.join("bad.md"), [0xff]).unwrap();
    std::os::unix::fs::symlink("bad.md", root.join("alias.md")).unwrap();
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(root)
        .args(["--watch", "."])
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut lines = tokio::io::BufReader::new(child.stderr.take().unwrap()).lines();
    tokio::time::timeout(std::time::Duration::from_secs(15), async {
        while let Some(line) = lines.next_line().await.unwrap() {
            if line.contains("Skipped 1 symlink") {
                child.kill().await.unwrap();
                return;
            }
        }
        panic!("watch exited without reporting the skipped link");
    })
    .await
    .unwrap_or_else(|_| panic!("watch did not count a link to an unreadable input"));
}

#[test]
fn discovery_reports_failed_glob_roots_alongside_findings() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    enable_dash_rule(root);
    std::fs::write(root.join("a.md"), "a—b").unwrap();
    let report = |format| {
        let output = discovery_output(
            root,
            &[
                "--output-format",
                format,
                "missing/*.md",
                "a.md",
                "other/*.md",
            ],
            2,
        );
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    let json = report("json");
    assert_eq!(json["command"]["outcome"], "failed");
    assert_eq!(
        json["artifacts"][0]["findings"][0]["rule_id"],
        "omnicaliber/no-em-dash"
    );
    let sarif = report("sarif");
    let run = &sarif["runs"][0];
    assert_eq!(run["results"][0]["ruleId"], "omnicaliber/no-em-dash");
    let invocation = &run["invocations"][0];
    assert_eq!(invocation["executionSuccessful"], false);
    for (index, path) in ["missing", "other"].iter().enumerate() {
        let error = &json["command"]["notifications"][index];
        assert_eq!(error["kind"], "discovery_error");
        assert_eq!(error["level"], "error");
        assert!(error["message"].as_str().unwrap().contains(path));
        let sarif_error = &invocation["toolExecutionNotifications"][index];
        assert_eq!(sarif_error["descriptor"]["id"], "discovery_error");
        assert_eq!(sarif_error["message"]["text"], error["message"]);
    }
}

#[test]
fn discovery_keeps_traversal_errors_and_empty_matches_in_either_order() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    enable_dash_rule(root);
    std::fs::write(root.join("a.md"), "a—b").unwrap();
    for (first, last) in [("missing/*.md", "*.rst"), ("*.rst", "missing/*.md")] {
        let output = discovery_output(root, &["--output-format", "json", first, "a.md", last], 2);
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let errors = report["command"]["notifications"].as_array().unwrap();
        assert_eq!(errors.len(), 2);
        for path in ["missing", "*.rst"] {
            assert!(
                errors
                    .iter()
                    .any(|error| error["message"].as_str().unwrap().contains(path))
            );
        }
        assert_eq!(
            report["artifacts"][0]["findings"][0]["rule_id"],
            "omnicaliber/no-em-dash"
        );
    }
}

#[test]
fn discovery_failure_preserves_the_baseline_even_without_inputs() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let baseline = root.join("baseline.json");
    std::fs::write(&baseline, "original").unwrap();
    let output = discovery_output(
        root,
        &[
            "--write-baseline",
            "baseline.json",
            "--output-format",
            "json",
            "missing/*.md",
        ],
        2,
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let errors = &report["command"]["notifications"];
    assert_eq!(errors[0]["kind"], "discovery_error");
    assert_eq!(errors[1]["kind"], "baseline_not_generated");
    assert_eq!(std::fs::read_to_string(baseline).unwrap(), "original");
}

/// Wire `--fix` into the built-in `check` command (ADR 0019, internal/147). The
/// only built-in rule that declares a fix today is `omnicaliber/repeated-sentence`, whose
/// fix is `unsafe` (deleting prose is a surprising bulk change), so these tests
/// drive it with `--unsafe-fixes` and confirm the safe default leaves it be.
#[test]
fn fix_applies_tier_gated_fixes_and_reports_survivors() {
    let directory = std::env::temp_dir().join(format!("omnicaliber-fix-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/repeated-sentence":{}}}"#,
    )
    .unwrap();
    let invoke = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg("check")
            .current_dir(&directory)
            .args(args)
            .output()
            .unwrap()
    };
    let duplicate = "The quick brown fox jumps over the lazy dog. \
                     The quick brown fox jumps over the lazy dog.\n";
    let write = || std::fs::write(directory.join("a.md"), duplicate).unwrap();
    let read = || std::fs::read_to_string(directory.join("a.md")).unwrap();

    // The safe default admits no unsafe fix: the file is untouched and the
    // finding still reports. A warning does not gate, so the run exits 0.
    write();
    let safe = invoke(&["--fix", "a.md"]);
    assert_eq!(safe.status.code(), Some(0));
    assert_eq!(read(), duplicate, "safe --fix must not apply an unsafe fix");
    assert!(
        String::from_utf8(safe.stdout)
            .unwrap()
            .contains("omnicaliber/repeated-sentence:"),
        "the unfixed finding still reports"
    );

    // `--unsafe-fixes` applies the deletion, rewrites the file, and re-checks: the
    // fixed finding is gone, so nothing reports and the run exits 0.
    write();
    let applied = invoke(&["--fix", "--unsafe-fixes", "a.md"]);
    assert_eq!(applied.status.code(), Some(0));
    assert_eq!(read(), "The quick brown fox jumps over the lazy dog. \n");
    assert!(
        !String::from_utf8(applied.stdout)
            .unwrap()
            .contains("omnicaliber/repeated-sentence:"),
        "a fixed finding does not remain"
    );
    assert!(
        String::from_utf8(applied.stderr).unwrap().contains("fixed"),
        "an applied fix is announced on stderr"
    );

    std::fs::remove_dir_all(&directory).unwrap();
}

/// `--fix-dry-run` previews the diff on stdout and writes nothing.
#[test]
fn fix_dry_run_previews_without_writing() {
    let directory =
        std::env::temp_dir().join(format!("omnicaliber-fix-dry-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/repeated-sentence":{}}}"#,
    )
    .unwrap();
    let duplicate = "The quick brown fox jumps over the lazy dog. \
                     The quick brown fox jumps over the lazy dog.\n";
    std::fs::write(directory.join("a.md"), duplicate).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(&directory)
        .args(["--fix-dry-run", "--unsafe-fixes", "a.md"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    let diff = String::from_utf8(output.stdout).unwrap();
    assert!(
        diff.contains("--- a/a.md") && diff.contains("+++ b/a.md"),
        "{diff}"
    );
    assert_eq!(
        std::fs::read_to_string(directory.join("a.md")).unwrap(),
        duplicate,
        "a dry run must not write the file"
    );
    std::fs::remove_dir_all(&directory).unwrap();
}

/// A suppressed finding is never auto-fixed: suppression filtering runs inside
/// rule evaluation, so the finding never reaches fix selection (ADR 0019).
#[test]
fn fix_never_touches_a_suppressed_finding() {
    let directory =
        std::env::temp_dir().join(format!("omnicaliber-fix-suppress-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/repeated-sentence":{}}}"#,
    )
    .unwrap();
    let suppressed = "The quick brown fox jumps over the lazy dog.\n\
                      <!-- omnicaliber-disable-next-line omnicaliber/repeated-sentence: a quotation -->\n\
                      The quick brown fox jumps over the lazy dog.\n";
    std::fs::write(directory.join("s.md"), suppressed).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(&directory)
        .args(["--fix", "--unsafe-fixes", "s.md"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        std::fs::read_to_string(directory.join("s.md")).unwrap(),
        suppressed,
        "a suppressed finding must not be auto-fixed"
    );
    std::fs::remove_dir_all(&directory).unwrap();
}

/// With a baseline, fixing a baselined finding clears it from the surviving set,
/// so the run neither reports nor fails (ADR 0019). The fix changes the finding's
/// evidence, so its stale baseline entry no longer matches and persists untouched
/// until the baseline is regenerated.
#[test]
fn fix_with_a_baseline_resolves_without_regenerating_it() {
    let directory =
        std::env::temp_dir().join(format!("omnicaliber-fix-baseline-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/repeated-sentence":{}}}"#,
    )
    .unwrap();
    let invoke = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg("check")
            .current_dir(&directory)
            .args(args)
            .output()
            .unwrap()
    };
    std::fs::write(
        directory.join("b.md"),
        "The quick brown fox jumps over the lazy dog. \
         The quick brown fox jumps over the lazy dog.\n",
    )
    .unwrap();
    assert_eq!(
        invoke(&["--write-baseline", "baseline.json", "b.md"])
            .status
            .code(),
        Some(0)
    );
    let recorded = std::fs::read(directory.join("baseline.json")).unwrap();
    let fixed = invoke(&[
        "--fix",
        "--unsafe-fixes",
        "--baseline",
        "baseline.json",
        "b.md",
    ]);
    assert_eq!(
        fixed.status.code(),
        Some(0),
        "a fixed finding does not fail the run"
    );
    assert_eq!(
        std::fs::read_to_string(directory.join("b.md")).unwrap(),
        "The quick brown fox jumps over the lazy dog. \n"
    );
    assert_eq!(
        std::fs::read(directory.join("baseline.json")).unwrap(),
        recorded,
        "the stale baseline entry persists until regeneration"
    );
    std::fs::remove_dir_all(&directory).unwrap();
}

/// `--fix --write-baseline` regenerates the baseline from the post-fix survivors:
/// a finding the fix resolved is not recorded, so the stale-entry problem the read
/// path lives with is exactly what regeneration clears.
#[test]
fn fix_with_write_baseline_records_the_post_fix_state() {
    let directory =
        std::env::temp_dir().join(format!("omnicaliber-fix-regen-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/repeated-sentence":{}}}"#,
    )
    .unwrap();
    std::fs::write(
        directory.join("b.md"),
        "The quick brown fox jumps over the lazy dog. \
         The quick brown fox jumps over the lazy dog.\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(&directory)
        .args([
            "--fix",
            "--unsafe-fixes",
            "--write-baseline",
            "baseline.json",
            "b.md",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        std::fs::read_to_string(directory.join("b.md")).unwrap(),
        "The quick brown fox jumps over the lazy dog. \n"
    );
    let baseline: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(directory.join("baseline.json")).unwrap())
            .unwrap();
    assert_eq!(
        baseline["entries"],
        serde_json::json!({}),
        "the fix left no findings"
    );
    std::fs::remove_dir_all(&directory).unwrap();
}

/// Fix flags the `check` surface cannot honor are rejected before any work.
#[test]
fn fix_rejects_unhonorable_flag_combinations() {
    let directory =
        std::env::temp_dir().join(format!("omnicaliber-fix-reject-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("a.md"), "clean prose\n").unwrap();
    std::fs::write(directory.join("i.png"), b"not really a png").unwrap();
    let invoke = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg("check")
            .current_dir(&directory)
            .args(args)
            .output()
            .unwrap()
    };
    let rejects = |args: &[&str], needle: &str| {
        let output = invoke(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(
            String::from_utf8(output.stderr).unwrap().contains(needle),
            "{args:?} should mention {needle:?}"
        );
    };
    rejects(&["--unsafe-fixes", "a.md"], "requires --fix");
    rejects(&["--fix", "i.png"], "cannot be fixed");
    rejects(
        &["--fix", "--output-format", "json", "a.md"],
        "not supported with --fix",
    );
    rejects(
        &["--fix-dry-run", "--write-baseline", "bl.json", "a.md"],
        "cannot regenerate a baseline",
    );
    std::fs::remove_dir_all(&directory).unwrap();
}

/// `describe` reports the effective ruleset for a path, resolved through the
/// same config `check` uses, as a versioned JSON document by default.
#[test]
fn describe_reports_effective_rules_as_versioned_json() {
    let directory =
        std::env::temp_dir().join(format!("omnicaliber-describe-json-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    // Override omnicaliber/no-em-dash down to info, enable a parameterized frequency rule and
    // an HTML length rule, so the projection must report post-override severity
    // and resolved parameters, not catalog defaults.
    std::fs::write(
        directory.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/no-em-dash":{"severity":"info","allow_inline_suppression":false},"omnicaliber/em-dash-frequency":{"options": {"max_per_1000_words":5.0}},"omnicaliber/html-title-length":{"options": {"max_chars":60}}}}"#,
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .current_dir(&directory)
        .arg("describe")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let json = String::from_utf8(output.stdout).unwrap();
    assert!(json.contains("\"version\": 4"), "{json}");
    assert!(
        json.contains("\"path\": null"),
        "default set has no path: {json}"
    );
    assert!(
        json.contains("\"id\": \"omnicaliber/no-em-dash\""),
        "{json}"
    );
    // Post-override severity flows through, and `blocks` follows from it.
    assert!(json.contains("\"severity\": \"info\""), "{json}");
    assert!(json.contains("\"blocks\": false"), "{json}");
    assert!(
        json.contains(r#""allow_inline_suppression": false"#),
        "{json}"
    );
    // Parameters are pulled off the compiled rules.
    assert!(json.contains("\"max_per_1000_words\": 5.0"), "{json}");
    assert!(json.contains("\"max_chars\": 60"), "{json}");
    std::fs::remove_dir_all(directory).unwrap();
}

/// `describe` emits a configured JSON Schema off the compiled rule, and renders
/// text and Markdown views of the same projection.
#[test]
fn describe_renders_schema_and_text_and_markdown() {
    let directory =
        std::env::temp_dir().join(format!("omnicaliber-describe-views-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/json-schema":{"options": {"schema":{"type":"object","required":["title"]}}}}}"#,
    )
    .unwrap();
    let describe = |format: &str| {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(&directory)
            .args(["describe", "--output-format", format])
            .output()
            .unwrap()
    };
    let json = String::from_utf8(describe("json").stdout).unwrap();
    assert!(
        json.contains("\"type\": \"object\""),
        "schema reported: {json}"
    );
    assert!(json.contains("\"required\""), "{json}");
    let text = String::from_utf8(describe("text").stdout).unwrap();
    assert!(
        text.contains("omnicaliber/json-schema: error (blocks), structured"),
        "{text}"
    );
    let markdown = String::from_utf8(describe("markdown").stdout).unwrap();
    assert!(
        markdown.contains("## Enforced documentation rules"),
        "{markdown}"
    );
    assert!(
        markdown.contains("- **`omnicaliber/json-schema`** (error, **blocks**)"),
        "{markdown}"
    );
    // The Markdown fragment must not itself emit an em dash: it is meant to be
    // pasted into a guidance file that omnicaliber/no-em-dash would then flag.
    assert!(
        !markdown.contains('\u{2014}'),
        "fragment must be em-dash free: {markdown}"
    );
    std::fs::remove_dir_all(directory).unwrap();
}

/// A path given to `describe` is reported even when it does not exist yet, so an
/// agent can read the rules before writing the file; an unknown --rule fails.
#[test]
fn describe_handles_prospective_paths_and_rejects_unknown_rules() {
    let directory =
        std::env::temp_dir().join(format!("omnicaliber-describe-paths-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/no-em-dash":{}}}"#,
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .current_dir(&directory)
        .args(["describe", "not-yet-created.md"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let json = String::from_utf8(output.stdout).unwrap();
    assert!(json.contains("\"path\": \"not-yet-created.md\""), "{json}");
    assert!(
        json.contains("\"id\": \"omnicaliber/no-em-dash\""),
        "{json}"
    );
    let unknown = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .current_dir(&directory)
        .args(["describe", "--rule", "bogus-rule"])
        .output()
        .unwrap();
    assert_eq!(unknown.status.code(), Some(2), "{unknown:?}");
    // describe inspects paths, not content, so stdin is rejected.
    let stdin = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .current_dir(&directory)
        .args(["describe", "-"])
        .output()
        .unwrap();
    assert_eq!(stdin.status.code(), Some(2), "{stdin:?}");
    assert!(
        String::from_utf8(stdin.stderr).unwrap().contains("stdin"),
        "error should mention stdin"
    );
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn url_cache_survives_cli_restart_and_no_cache_bypasses_it() {
    use std::io::Read;
    let root = std::env::temp_dir().join(format!("lint-url-cache-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let config = root.join("config.json");
    std::fs::write(
        &config,
        r#"{"rules":{"omnicaliber/url-reachability":{"options": {"url_reachability":{"strict":true}}}}}"#,
    )
    .unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        let mut buffer = [0; 4096];
        let _ = socket.read(&mut buffer).unwrap();
        socket
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .unwrap();
    });
    let source = format!("[dead](http://{address}/missing)");
    let arguments = [
        "--config",
        config.to_str().unwrap(),
        "--cache-dir",
        root.to_str().unwrap(),
        "-",
    ];
    let first = run(&arguments, source.as_bytes());
    let first_text = String::from_utf8_lossy(&first.stdout);
    assert!(first_text.contains("HTTP 404"), "{first:?}");
    assert!(!first_text.contains("cached URL observation"));
    server.join().unwrap();
    assert!(root.join("decisions.sqlite3").exists());
    let second = run(&arguments, source.as_bytes());
    let second_text = String::from_utf8_lossy(&second.stdout);
    assert!(
        second_text.contains("HTTP 404 (cached URL observation)"),
        "{second:?}"
    );
    let mut bypass_args = arguments.to_vec();
    bypass_args.insert(0, "--no-cache");
    let bypass = run(&bypass_args, source.as_bytes());
    assert!(!String::from_utf8_lossy(&bypass.stdout).contains("HTTP 404"));
    assert!(!String::from_utf8_lossy(&bypass.stderr).contains("cached URL observation"));
    let third = run(&arguments, source.as_bytes());
    assert!(String::from_utf8_lossy(&third.stdout).contains("HTTP 404 (cached URL observation)"));
    let unavailable = format!("[error](http://{address}/unavailable)");
    let fresh_error = run(&arguments, unavailable.as_bytes());
    assert!(
        String::from_utf8_lossy(&fresh_error.stderr).contains("could not connect"),
        "{fresh_error:?}"
    );
    assert!(!String::from_utf8_lossy(&fresh_error.stderr).contains("cached URL observation"));
    assert_eq!(fresh_error.status.code(), Some(2));
    let cached_error = run(&arguments, unavailable.as_bytes());
    assert_eq!(cached_error.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&cached_error.stderr).contains("cached URL observation"),
        "{cached_error:?}"
    );
    std::fs::write(&config, r#"{"rules":{"omnicaliber/url-reachability":{}}}"#).unwrap();
    let tolerant_cached = run(&arguments, unavailable.as_bytes());
    assert_eq!(
        tolerant_cached.status.code(),
        Some(0),
        "{tolerant_cached:?}"
    );
    assert!(!String::from_utf8_lossy(&tolerant_cached.stderr).contains("could not connect"));
    let tolerant_fresh = run(&bypass_args, unavailable.as_bytes());
    assert_eq!(tolerant_fresh.status.code(), Some(0), "{tolerant_fresh:?}");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn url_progress_counts_final_results_and_keeps_json_clean() {
    use std::io::Read;
    use std::net::TcpListener;
    use std::time::{Duration, Instant};

    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("config.json"), r#"{"rules":{"omnicaliber/url-reachability":{"severity":"error","options":{"url_reachability":{"strict":true,"timeout_seconds":3,"retry_count":1}}}}}"#).unwrap();
    let dead = TcpListener::bind("127.0.0.1:0").unwrap();
    dead.set_nonblocking(true).unwrap();
    // Leave both attempts queued in the listener until the client times out.
    let slow = TcpListener::bind("127.0.0.1:0").unwrap();
    let missing = format!("[broken](http://{}/private)", dead.local_addr().unwrap());
    let delayed = format!(
        "[slow](http://{}/slow?token=secret)",
        slow.local_addr().unwrap()
    );
    std::fs::write(
        root.path().join("private.md"),
        format!("{missing} {missing} {delayed}"),
    )
    .unwrap();

    let check = |extra: &[&str]| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg("check")
            .current_dir(root.path())
            .args(["--config", "config.json", "--output-format", "json"])
            .args(extra)
            .arg("private.md")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        while child.try_wait().unwrap().is_none() {
            if Instant::now() >= deadline {
                child.kill().unwrap();
                child.wait().unwrap();
                panic!("URL checks did not terminate");
            }
            match dead.accept() {
                Ok((mut socket, _)) => {
                    socket.set_nonblocking(false).unwrap();
                    socket
                        .set_read_timeout(Some(Duration::from_secs(2)))
                        .unwrap();
                    let mut request = [0; 4096];
                    let _ = socket.read(&mut request).unwrap();
                    socket.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(error) => panic!("{error}"),
            }
        }
        let output = child.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let findings = report["artifacts"][0]["findings"].as_array().unwrap();
        assert_eq!(findings.len(), 2, "{report}");
        assert!(
            findings
                .iter()
                .all(|f| f["message"].as_str().unwrap().contains("HTTP 404"))
        );
        String::from_utf8(output.stderr)
            .unwrap()
            .lines()
            .filter(|line| line.starts_with("URL checks:"))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };

    assert_eq!(check(&[]), ["URL checks: 1 completed, 1 pending"]);
    assert_eq!(check(&[]), Vec::<String>::new());
    assert_eq!(check(&["--quiet", "--no-cache"]), Vec::<String>::new());
}

#[test]
fn url_rule_timeout_limits_an_unresponsive_server() {
    let root = std::env::temp_dir().join(format!("lint-url-timeout-cli-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let config = root.join("config.json");
    std::fs::write(&config, r#"{"rules":{"omnicaliber/url-reachability":{"options": {"url_reachability":{"strict":true,"timeout_seconds":1,"retry_count":0}}}}}"#).unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let (release, wait) = std::sync::mpsc::channel::<()>();
    let server = std::thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        let _ = wait.recv_timeout(std::time::Duration::from_secs(5));
        drop(socket);
    });
    let source = format!("[slow](http://{address}/slow)");
    let result = run(
        &["--config", config.to_str().unwrap(), "--no-cache", "-"],
        source.as_bytes(),
    );
    let _ = release.send(());
    server.join().unwrap();
    assert_eq!(result.status.code(), Some(2), "{result:?}");
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("request timed out after 1 seconds"),
        "{result:?}"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn preferred_terms_fixes_markdown_and_html_and_rechecks() {
    let directory = std::env::temp_dir().join(format!("lint-preferred-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/preferred-terms":{"severity":"error", "options": {"terms":{"utilize":"use"}}}}}"#).unwrap();
    for (name, source, expected) in [
        (
            "a.md",
            "<!-- omnicaliber-disable-next-line omnicaliber/preferred-terms: a quotation -->\nutilize\n\nutilize",
            "<!-- omnicaliber-disable-next-line omnicaliber/preferred-terms: a quotation -->\nutilize\n\nuse",
        ),
        (
            "a.html",
            "<p>utilize &#117;tilize</p><code>utilize</code>",
            "<p>use use</p><code>utilize</code>",
        ),
    ] {
        std::fs::write(directory.join(name), source).unwrap();
        let invoke = |args: &[&str]| {
            Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
                .arg("check")
                .current_dir(&directory)
                .args(args)
                .output()
                .unwrap()
        };
        let safe = invoke(&["--fix", name]);
        assert_eq!(safe.status.code(), Some(1));
        assert_eq!(
            std::fs::read_to_string(directory.join(name)).unwrap(),
            source
        );
        let fixed = invoke(&["--fix", "--unsafe-fixes", name]);
        assert!(
            fixed.status.success(),
            "{}",
            String::from_utf8_lossy(&fixed.stderr)
        );
        assert_eq!(
            std::fs::read_to_string(directory.join(name)).unwrap(),
            expected
        );
        let checked = invoke(&[name]);
        assert!(checked.status.success());
        assert!(!String::from_utf8_lossy(&checked.stdout).contains("omnicaliber/preferred-terms:"));
    }
    std::fs::remove_dir_all(directory).unwrap();
}

async fn decision_request(
    listener: &tokio::net::TcpListener,
) -> tokio::io::BufReader<tokio::net::TcpStream> {
    read_decision_request(listener).await.0
}

async fn read_decision_request(
    listener: &tokio::net::TcpListener,
) -> (
    tokio::io::BufReader<tokio::net::TcpStream>,
    serde_json::Value,
) {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
    let (socket, _) = listener.accept().await.unwrap();
    let mut stream = BufReader::new(socket);
    let mut size = None;
    loop {
        let mut line = String::new();
        assert_ne!(stream.read_line(&mut line).await.unwrap(), 0);
        if line == "\r\n" {
            break;
        }
        if let Some(length) = line.to_ascii_lowercase().strip_prefix("content-length: ") {
            size = Some(length.trim().parse::<usize>().unwrap());
        }
    }
    let mut body = vec![0; size.unwrap()];
    stream.read_exact(&mut body).await.unwrap();
    let request: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(request["model"], "typesafe/jev-latest");
    (stream, request)
}

#[tokio::test]
async fn decision_http_error_in_check_and_policy_tests() {
    use serde_json::json;
    use tokio::io::AsyncWriteExt;

    let root = tempfile::tempdir().unwrap();
    let listener = std::sync::Arc::new(tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap());
    let endpoint = format!("http://{}/decisions", listener.local_addr().unwrap());
    let policy = json!({
        "rules":{"omnicaliber/no-em-dash":{}, "omnicaliber/unslop-decision-model":{}},
        "decisions":{"endpoint":endpoint,"model":"typesafe/jev-latest"}
    });
    let source = "Private—sentence.";
    let suite = json!({"config":"omnicaliber.json","cases":[{
        "name":"remote failure","path":"input.md","text":source,
        "expect":[{"rule":"omnicaliber/no-em-dash","lines":[1]},
                  {"rule":"omnicaliber/unslop-decision-model","lines":[]}]
    }]});
    std::fs::write(root.path().join("omnicaliber.json"), policy.to_string()).unwrap();
    std::fs::write(root.path().join("cases.json"), suite.to_string()).unwrap();
    std::fs::write(root.path().join("input.md"), source).unwrap();

    for args in [
        &["check", "--no-cache", "input.md"][..],
        &["test", "cases.json"],
    ] {
        let stub = listener.clone();
        let server = tokio::spawn(async move {
            let mut stream = decision_request(&stub).await;
            stream.write_all(b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\nmalformed-private\x1b[2J").await.unwrap();
        });
        let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        command
            .current_dir(root.path())
            .args(args)
            .env("OPENROUTER_API_KEY", "stub-key")
            .kill_on_drop(true);
        let result = tokio::time::timeout(std::time::Duration::from_secs(20), command.output())
            .await
            .unwrap()
            .unwrap();
        let output = format!(
            "{}{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(result.status.code(), Some(2), "{output}");
        for expected in [
            "OpenRouter HTTP 400 Bad Request",
            "decisions.model=typesafe/jev-latest",
            "catalog",
            "omnicaliber/unslop-decision-model",
            if args[0] == "check" {
                "omnicaliber/no-em-dash"
            } else {
                "INCOMPLETE"
            },
        ] {
            assert!(output.contains(expected), "{output}");
        }
        assert!(
            !output.contains("stub-key") && !output.contains("malformed-private"),
            "{output}"
        );
        server.await.unwrap();
    }
}

#[test]
fn local_decisions_need_no_dotenv_or_api_key_and_report_failures() {
    let dir = std::env::temp_dir().join(format!("lint-local-decisions-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let config = dir.join("omnicaliber.json");
    std::fs::write(
        &config,
        r#"{
        "rules": {"omnicaliber/no-em-dash": {}, "omnicaliber/unslop-decision-model": {}},
        "decisions": {
            "provider": "system-one",
            "endpoint": "http://127.0.0.1:1/v1/systemone",
            "model": "tev1:4b",
            "max_retries": 0
        }
    }"#,
    )
    .unwrap();
    let result = run_with_input(
        tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg("check")
            .args([
                "--config",
                config.to_str().unwrap(),
                "--no-cache",
                "--env-file",
                "missing-local-env-file",
                "-",
            ])
            .env_remove("OPENROUTER_API_KEY")
            .current_dir(&dir),
        "Bad—prose.".as_bytes(),
    );
    assert!(!result.status.success());
    let output = format!(
        "{}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(output.contains("transport failure"), "{output}");
    assert!(output.contains("omnicaliber/no-em-dash"), "{output}");
    assert!(!output.contains("OPENROUTER_API_KEY"), "{output}");
    assert!(!output.contains("missing-local-env-file"), "{output}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn scoped_terminology_fixes_only_authorized_regions() {
    let directory = std::env::temp_dir().join(format!("lint-scoped-terms-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/preferred-terms":{"severity":"error", "options": {"terms":{"primitive":"building block"},"scope":{"exclude":["quotation",{"section":"Technical definitions"}]}}}}}"#).unwrap();
    for (name, source, expected) in [
        (
            "scoped.md",
            "primitive\n\n> primitive\n\n## Technical definitions\nA choice decision is a primitive.\n## Marketing\nprimitive",
            "building block\n\n> primitive\n\n## Technical definitions\nA choice decision is a primitive.\n## Marketing\nbuilding block",
        ),
        (
            "scoped.html",
            "<p>primitive</p><q>primitive</q><h2>Technical definitions</h2><p>A choice decision is a primitive.</p><h2>Marketing</h2><p>primitive</p>",
            "<p>building block</p><q>primitive</q><h2>Technical definitions</h2><p>A choice decision is a primitive.</p><h2>Marketing</h2><p>building block</p>",
        ),
    ] {
        let path = directory.join(name);
        std::fs::write(&path, source).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg("check")
            .current_dir(&directory)
            .args(["--no-env-file", "--fix", "--unsafe-fixes", name])
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        assert_eq!(std::fs::read_to_string(path).unwrap(), expected);
    }
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn verbose_text_adds_producer_and_evidence_to_readable_output() {
    let input = "a — b".as_bytes();
    let ordinary = run(&["-"], input);
    let verbose = run(&["--verbose", "-"], input);
    assert_eq!(ordinary.status.code(), verbose.status.code());
    let ordinary = String::from_utf8(ordinary.stdout).unwrap();
    let verbose = String::from_utf8(verbose.stdout).unwrap();
    let header = "-:1:3: error: omnicaliber/no-em-dash: Avoid em dashes in prose; use a comma, colon, or parentheses.";
    assert_eq!(ordinary, format!("{header}\n  \"—\"\n"));
    let lines: Vec<_> = verbose.lines().collect();
    assert_eq!(
        lines[..3],
        [
            "  producer: builtin",
            header,
            "  -:1:3: UTF-8 bytes [2, 5): \"—\""
        ]
    );
    let fragments: serde_json::Value = serde_json::from_str(lines[3]).unwrap();
    assert_eq!(fragments[0]["evidence"]["representation"]["kind"], "Source");
    assert_eq!(lines.len(), 4);
}

#[test]
fn readable_text_locates_binary_and_structured_findings() {
    let cases: [(&[&str], &[&str]); 2] = [
        (
            &[
                "--config",
                "examples/pdf.lint.json",
                "examples/pdf/unsafe-redaction.pdf",
            ],
            &["  examples/pdf/unsafe-redaction.pdf: page 1, PDF coordinates [68, 695, 438, 717]\n"],
        ),
        (
            &[
                "--config",
                "examples/csv.json",
                "examples/structured/catalog.csv",
            ],
            &[
                "examples/structured/catalog.csv:3:1: ",
                "  record \"002\", field \"/description\"\n",
                // The evidence is the whole row, not the field.
                "  \"002,A bright—adjustable lamp.\\n\" (approximate location)\n",
            ],
        ),
    ];
    for (args, expected) in cases {
        let output = String::from_utf8(run(args, b"").stdout).unwrap();
        for text in expected {
            assert!(output.contains(text), "{output}");
        }
        assert!(!output.contains("UTF-8 bytes"), "{output}");
        assert!(!output.contains("digest"), "{output}");
        // A generated observation isn't repeated as its own excerpt.
        assert!(
            output.matches("retained text beneath").count() < 2,
            "{output}"
        );
    }
}

#[test]
fn shared_json_retains_completed_files_beside_input_failures() {
    let directory =
        std::env::temp_dir().join(format!("omnicaliber-shared-report-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    enable_dash_rule(&directory);
    std::fs::write(directory.join("a.md"), "a — b").unwrap();
    for fix in [false, true] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        command.arg("check");
        command.current_dir(&directory).args([
            "--rule",
            "omnicaliber/no-em-dash",
            "missing.md",
            "a.md",
        ]);
        if fix {
            command.arg("--fix");
        } else {
            command.args(["--output-format", "json"]);
        }
        let output = command.output().unwrap();
        assert_eq!(
            output.status.code(),
            Some(2),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        if fix {
            assert!(String::from_utf8_lossy(&output.stdout).contains("omnicaliber/no-em-dash"));
            assert!(String::from_utf8_lossy(&output.stderr).contains("missing.md"));
            continue;
        }
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["completion"], "partial");
        assert_eq!(report["gate"], "error");
        let artifacts = report["artifacts"].as_array().unwrap();
        assert_eq!(artifacts.len(), 2);
        assert_eq!(artifacts[0]["path"], "a.md");
        assert_eq!(artifacts[0]["findings"].as_array().unwrap().len(), 1);
        assert_eq!(artifacts[1]["path"], "missing.md");
        assert_ne!(artifacts[1]["failures"].as_array().unwrap().len(), 0);
    }
    std::fs::remove_dir_all(directory).unwrap();
}

#[cfg(unix)]
#[test]
fn fix_write_failure_preserves_findings_and_continues_other_files() {
    use std::os::unix::fs::PermissionsExt;
    let directory = tempfile::tempdir().unwrap();
    let duplicate = "The quick brown fox jumps over the lazy dog. The quick brown fox jumps over the lazy dog.\n";
    std::fs::write(
        directory.path().join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/repeated-sentence":{}}}"#,
    )
    .unwrap();
    for name in ["a.md", "b.md"] {
        std::fs::write(directory.path().join(name), duplicate).unwrap();
    }
    std::fs::set_permissions(
        directory.path().join("a.md"),
        std::fs::Permissions::from_mode(0o444),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(directory.path())
        .args(["--fix", "--unsafe-fixes", "a.md", "b.md"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("read-only"));
    assert!(String::from_utf8_lossy(&output.stdout).contains("omnicaliber/repeated-sentence"));
    assert_eq!(
        std::fs::read_to_string(directory.path().join("a.md")).unwrap(),
        duplicate
    );
    assert_eq!(
        std::fs::read_to_string(directory.path().join("b.md")).unwrap(),
        "The quick brown fox jumps over the lazy dog. \n"
    );
}

/// A fix renames a heading in `guide.md`, and `index.md` links the old and new anchors.
fn renamed_heading() -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    for (name, text) in [
        (
            "omnicaliber.json",
            r#"{"project":"references.json","rules":{
                "omnicaliber/preferred-terms":{"options":{"terms":{"utilize":"use"}}},
                "omnicaliber/references-exist":{}}}"#,
        ),
        (
            "references.json",
            r#"{"projects":[{"name":"docs","root":"docs","revision":"test","heading_anchors":"gfm"}]}"#,
        ),
        ("docs/guide.md", "# How to utilize it\n"),
        (
            "docs/index.md",
            "[old](guide.md#how-to-utilize-it) and [new](guide.md#how-to-use-it)\n",
        ),
    ] {
        let path = directory.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    directory
}

#[test]
fn fix_checks_links_against_the_fixed_text_of_other_files() {
    for mode in ["--fix", "--fix-dry-run"] {
        for files in [
            ["docs/guide.md", "docs/index.md"],
            ["docs/index.md", "docs/guide.md"],
        ] {
            let directory = renamed_heading();
            let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
                .arg("check")
                .current_dir(directory.path())
                .args([mode, "--unsafe-fixes"])
                .args(files)
                .output()
                .unwrap();
            let stdout = String::from_utf8(output.stdout).unwrap();
            assert_eq!(output.status.code(), Some(1), "{mode} {files:?}: {stdout}");
            assert!(stdout.contains("\"how-to-utilize-it\""), "{stdout}");
            assert!(!stdout.contains("\"how-to-use-it\""), "{stdout}");
            let finding = stdout.find("omnicaliber/references-exist").unwrap();
            let diff = stdout.find("+# How to use it");
            assert_eq!(diff.is_some_and(|diff| diff < finding), mode != "--fix");
        }
    }
}

#[test]
fn fix_writes_nothing_when_the_project_inputs_are_invalid() {
    let directory = renamed_heading();
    std::fs::write(directory.path().join("references.json"), "{}").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(directory.path())
        .args(["--fix", "--unsafe-fixes", "docs/guide.md"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        std::fs::read_to_string(directory.path().join("docs/guide.md")).unwrap(),
        "# How to utilize it\n"
    );
}

#[cfg(unix)]
fn audio_fixture(root: &std::path::Path, language: &str) {
    let config = serde_json::json!({
        "extractors":{"audio-transcript":{"backend":"command","command":root.join("transcribe"),"language":language}},
        "rules":{"omnicaliber/no-em-dash":{}}
    });
    std::fs::write(root.join("omnicaliber.json"), config.to_string()).unwrap();
    common::write_executable(
        &root.join("transcribe"),
        r"#!/bin/sh
echo call >> calls
if [ -f warning ]; then cat warning >&2; fi
cat response
",
    );
    std::fs::write(root.join("episode.mp3"), b"ID3 audio").unwrap();
    std::fs::write(root.join("response"), r#"{"complete":true,"duration":4,"provider":"fixture","cues":[{"text":"wait—what","start":1.25,"end":2.5}]}"#).unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn audio_view_survives_watch_edits_and_restart() {
    use tokio::io::AsyncBufReadExt;
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    audio_fixture(root, "en");
    std::fs::write(root.join("other.txt"), "clean").unwrap();
    let args = [
        "check",
        "--no-env-file",
        "--cache-dir",
        "local",
        "episode.mp3",
    ];
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .current_dir(root)
        .args(args)
        .args(["--watch", "other.txt"])
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut lines = tokio::io::BufReader::new(child.stdout.take().unwrap()).lines();
    tokio::time::timeout(std::time::Duration::from_secs(20), async {
        let mut recordings = 0;
        let mut edited = false;
        while let Some(line) = lines.next_line().await.unwrap() {
            if !line.contains("omnicaliber/no-em-dash") {
                continue;
            }
            if line.contains("episode.mp3") {
                recordings += 1;
                if recordings == 1 {
                    std::fs::write(root.join("other.txt"), "new—finding").unwrap();
                }
            }
            edited |= line.contains("other.txt");
            if recordings >= 2 && edited {
                child.kill().await.unwrap();
                return;
            }
        }
        panic!("watch exited before reporting both inputs");
    })
    .await
    .unwrap_or_else(|_| panic!("watch did not report the unrelated edit"));
    let run = |extra: &[&str]| {
        let result = run_with_input(
            tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
                .current_dir(root)
                .args(args)
                .args(["--output-format", "json"])
                .args(extra),
            b"",
        );
        assert!(result.status.success(), "{result:?}");
        let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        report["artifacts"][0]["findings"][0].clone()
    };
    let warm = run(&[]);
    assert_eq!(
        std::fs::read_to_string(root.join("calls")).unwrap(),
        "call\n"
    );
    assert_eq!(
        warm["fragments"][0]["evidence"]["locations"][0]["Audio"]["start"],
        1.25
    );
    assert_eq!(warm, run(&["--no-cache"]));
    assert_eq!(
        std::fs::read_to_string(root.join("calls"))
            .unwrap()
            .lines()
            .count(),
        2
    );
}

#[cfg(unix)]
#[test]
fn audio_view_uses_provider_key_and_output_limits() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    audio_fixture(root, "en");
    let write = |name: &str, text: &str| std::fs::write(root.join(name), text).unwrap();
    let config = std::fs::read_to_string(root.join("omnicaliber.json")).unwrap();
    let configure = |mode: &str| {
        let mut value: serde_json::Value = serde_json::from_str(&config).unwrap();
        value["extractors"]["audio-transcript"]["cache_key"] = mode.into();
        write("omnicaliber.json", &value.to_string());
    };
    configure("provider");
    common::write_executable(
        &root.join("transcribe"),
        r#"#!/bin/sh
if [ "$1" = --cache-key ]; then
    test "$2" = --language && test "$3" = en && test "$#" = 3 || exit 1
    echo probe >> probes
    cat revision
    if [ -f during ]; then mv during revision; fi
    exit
fi
echo call >> calls
if [ -f next ]; then mv next revision; fi
cat response
"#,
    );
    std::fs::write(root.join("salt"), [42; 32]).unwrap();
    let check = |expected: &str, flags: &[&str]| {
        let mut args = vec![
            "check",
            "--no-env-file",
            "--cache-dir",
            "local",
            "--trace-salt",
            "salt",
            "--cache-diagnostics",
            "trace",
            "episode.mp3",
        ];
        args.extend_from_slice(flags);
        let output = command_output(root, &args, 0);
        assert!(String::from_utf8_lossy(&output.stdout).contains("omnicaliber/no-em-dash"));
        let trace = root.join("trace");
        let data = std::fs::read_to_string(&trace).unwrap();
        std::fs::remove_file(trace).unwrap();
        assert!(!data.contains("private-model"));
        let report: serde_json::Value = serde_json::from_str(&data).unwrap();
        assert!(
            report["events"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["step"] == "audio-transcript" && e["outcome"] == expected),
            "{data}"
        );
    };
    let count = |name: &str| {
        std::fs::read_to_string(root.join(name))
            .unwrap()
            .lines()
            .count()
    };
    write("revision", r#""private-model-a""#);
    check("absent", &[]);
    check("hit", &[]);
    assert_eq!(count("calls"), 1);
    // The first probe sees A, the hit check sees B and extraction restores A.
    let before = count("probes");
    write("during", r#""private-model-b""#);
    write("next", r#""private-model-a""#);
    check("dependency_changed", &[]);
    assert_eq!(count("probes"), before + 2);
    check("hit", &[]);
    assert_eq!(count("calls"), 2);
    write("revision", r#""private-model-b""#);
    check("absent", &[]);
    assert_eq!(count("calls"), 3);
    write("revision", "null");
    check("unknown_dependency", &[]);
    write("revision", "bad");
    check("unknown_dependency", &[]);
    write("revision", r#""private-model-c""#);
    write("next", r#""private-model-d""#);
    check("dependency_changed", &[]);
    write("revision", r#""private-model-c""#);
    let response = std::fs::read_to_string(root.join("response")).unwrap();
    write(
        "response",
        &response.replacen('{', r#"{"cache":{"no_store":true},"#, 1),
    );
    check("no_store", &[]);
    check("no_store", &[]);
    assert_eq!(count("calls"), 8);
    let probes = count("probes");
    check("bypass", &["--no-cache"]);
    configure("disabled");
    check("disabled", &[]);
    assert_eq!(count("probes"), probes);
    assert_eq!(count("calls"), 10);
}

#[cfg(unix)]
#[test]
fn audio_view_retries_gaps_and_invalidates_changed_inputs() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    audio_fixture(root, "en");
    let response = root.join("response");
    let complete = std::fs::read_to_string(&response).unwrap();
    let check = |extra: &[&str], status, expected: &str| {
        let mut args = vec![
            "check",
            "--no-env-file",
            "--verbose",
            "--cache-dir",
            "local",
            "episode.mp3",
        ];
        args.extend_from_slice(extra);
        let output = command_output(root, &args, status);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(expected), "{stderr}");
    };
    std::fs::write(&response, "invalid").unwrap();
    check(&[], 2, "invalid transcript JSON");
    std::fs::write(&response, complete.replace("true", "false")).unwrap();
    check(&[], 2, "1 skipped");
    check(&[], 2, "inconclusive audio-transcript coverage");
    let omitted = complete.replace(
        r#""complete":true"#,
        r#""complete":true,"omissions":[{"start":0,"end":1,"reason":"missing intro"}]"#,
    );
    std::fs::write(&response, omitted).unwrap();
    check(&[], 2, "missing intro");
    std::fs::write(&response, complete).unwrap();
    std::fs::write(root.join("warning"), "provider warning").unwrap();
    check(&[], 2, "provider warning");
    std::fs::remove_file(root.join("warning")).unwrap();
    let miss = "0 hits, 1 miss,";
    check(&[], 0, miss);
    check(&[], 0, "1 hit, 0 misses");
    check(&["--cache-namespace", "second"], 0, miss);
    std::fs::write(root.join("episode.mp3"), b"changed").unwrap();
    check(&[], 0, miss);
    audio_fixture(root, "fr");
    check(&[], 0, miss);
    let command = root.join("transcribe");
    let replace = "#!/bin/sh\nmv replacement transcribe\ncat response\n";
    common::write_executable(&command, replace);
    common::write_executable(&root.join("replacement"), "#!/bin/sh\ncat response\n");
    check(&[], 0, "1 skipped");
    common::write_executable(&command, replace);
    common::write_executable(&root.join("replacement"), "#!/bin/sh\ncat response\n");
    check(&[], 0, miss);
}

/// `check` reads an audio file through the configured `audio-transcript`
/// extractor, and directory discovery includes audio. A transcript without
/// declared complete coverage keeps its finding beside an inconclusive
/// outcome, so the run exits 2.
#[cfg(unix)]
#[test]
fn check_lints_audio_transcripts_through_the_configured_extractor() {
    let directory = tempfile::tempdir().unwrap();
    let provider = directory.path().join("transcribe");
    common::write_executable(
        &provider,
        r#"#!/bin/sh
[ "$1" = --input ] && [ -f "$2" ] || exit 8
echo '{"duration":4.0,"provider":"fixture/v1","cues":[{"text":"wait—what","start":1.0,"end":2.0}]}'
"#,
    );
    let config = common::config_file(
        directory.path(),
        None,
        &serde_json::json!({"extractors": {"audio-transcript": {"backend": "command", "command": provider}}}),
    );
    let audio = directory.path().join("media");
    std::fs::create_dir(&audio).unwrap();
    std::fs::write(audio.join("episode.mp3"), b"ID3 audio").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .arg("--config")
        .arg(&config)
        .args([
            "--no-env-file",
            "--rule",
            "omnicaliber/no-em-dash",
            "--output-format",
            "json",
        ])
        .arg(&audio)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let [artifact] = report["artifacts"].as_array().unwrap().as_slice() else {
        panic!("expected one artifact: {report}");
    };
    assert!(artifact["path"].as_str().unwrap().ends_with("episode.mp3"));
    let finding = &artifact["findings"][0];
    assert_eq!(finding["rule_id"], "omnicaliber/no-em-dash");
    assert_eq!(
        finding["derivations"],
        serde_json::json!(["audio-transcript"])
    );
    assert_eq!(
        finding["fragments"][0]["evidence"]["locations"][0]["Audio"]["start"],
        1.0
    );
    assert_eq!(artifact["outcomes"][0]["target"], "coverage");
    assert_eq!(artifact["outcomes"][0]["status"], "inconclusive");
    let verbose = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .arg("--config")
        .arg(&config)
        .args([
            "--no-env-file",
            "--verbose",
            "--rule",
            "omnicaliber/no-em-dash",
        ])
        .arg(&audio)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&verbose.stdout);
    assert!(text.contains("audio 1.00-2.00s"), "{text}");
    let errors = String::from_utf8_lossy(&verbose.stderr);
    assert!(
        errors.contains(
            "episode.mp3: omnicaliber/no-em-dash: inconclusive audio-transcript coverage: "
        ),
        "{errors}"
    );
    let sarif = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .arg("--config")
        .arg(&config)
        .args([
            "--no-env-file",
            "--rule",
            "omnicaliber/no-em-dash",
            "--output-format",
            "sarif",
        ])
        .arg(&audio)
        .output()
        .unwrap();
    let document: serde_json::Value = serde_json::from_slice(&sarif.stdout).unwrap();
    let notification = &document["runs"][0]["invocations"][0]["toolExecutionNotifications"][0];
    assert_eq!(notification["level"], "warning");
    assert!(
        notification["message"]["text"]
            .as_str()
            .unwrap()
            .contains("inconclusive audio-transcript coverage")
    );
}

#[test]
fn malformed_input_fails_only_when_a_rule_reads_it_or_nothing_is_skipped() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let invoke = |config: &str, args: &[&str]| {
        std::fs::write(root.join("config.json5"), config).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg("check")
            .current_dir(root)
            .args(["--no-env-file", "--config", "config.json5"])
            .args(args)
            .output()
            .unwrap();
        (
            output.status.code(),
            String::from_utf8(output.stdout).unwrap(),
            String::from_utf8(output.stderr).unwrap(),
        )
    };
    std::fs::create_dir(root.join("data")).unwrap();
    std::fs::write(root.join("data/a.yaml"), "a: !var x\n").unwrap();
    std::fs::write(root.join("data/tsconfig.json"), "{\n// Note\n}\n").unwrap();

    // A rule that reads only the text can still run.
    let prose = "'omnicaliber/no-em-dash': {}";
    let lines = "'omnicaliber/max-lines': {severity: 'error', options: {max: 1}}";
    for (rules, code) in [(prose.to_owned(), 0), (format!("{prose}, {lines}"), 1)] {
        let config = format!("{{rules: {{{rules}}}}}");
        for paths in [&["data"][..], &["data/a.yaml", "data/tsconfig.json"]] {
            let (status, stdout, stderr) = invoke(&config, paths);
            assert_eq!(status, Some(code), "{stdout}{stderr}");
            if code == 0 && paths.len() == 2 {
                assert_eq!(stderr.lines().count(), 2);
                for path in paths {
                    assert!(
                        stderr.contains(&format!("{path}: no content rule applies")),
                        "{stderr}"
                    );
                }
            } else {
                assert!(stderr.is_empty(), "{stderr}");
            }
        }
    }
    let config = format!("{{rules: {{{prose}}}}}");
    let (status, _, stderr) = invoke(&config, &["--fix", "data"]);
    assert_eq!(status, Some(0), "{stderr}");
    let (status, stdout, _) = invoke(&config, &["--output-format", "sarif", "data/a.yaml"]);
    assert_eq!(status, Some(0), "{stdout}");
    assert!(stdout.contains("data/a.yaml: skipped omnicaliber/no-em-dash"));

    // Nothing is skipped, or a rule reads the records.
    for config in [
        common::only(serde_json::json!({"rules": {}})).to_string(),
        "{rules: {'omnicaliber/json-schema': {options: {schema: {}}}, 'omnicaliber/heading-increment': {}}}".into(),
    ] {
        let (status, _, stderr) = invoke(&config, &["data"]);
        assert_eq!(status, Some(2), "{stderr}");
        assert!(
            stderr.contains("invalid YAML at line 1, column 4: unsupported YAML value"),
            "{stderr}"
        );
    }
}

#[test]
fn skip_details_are_independent_of_finding_severity() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let rule = "omnicaliber/heading-increment";
    std::fs::write(root.join("a.md"), "# Title\n\n### Jump\n").unwrap();
    std::fs::write(root.join("data.json"), "{}").unwrap();
    std::fs::write(
        root.join("rules.json5"),
        common::only_text("{rules: {'omnicaliber/heading-increment': {severity: 'warning'}}}"),
    )
    .unwrap();
    let check = |flags: &[&str], paths: &[&str], code| {
        let output = run_with_input(
            tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
                .current_dir(root)
                .args(["check", "--no-env-file", "--config", "rules.json5"])
                .args(flags)
                .args(paths),
            b"{}",
        );
        assert_eq!(output.status.code(), Some(code), "{output:?}");
        (
            String::from_utf8(output.stdout).unwrap(),
            String::from_utf8(output.stderr).unwrap(),
        )
    };
    let named = ["a.md", "data.json"];
    for (flags, warning, skips) in [
        (&[][..], true, false),
        (&["--min-severity", "warning"], true, false),
        (&["--min-severity", "error"], false, false),
        (&["--quiet"], false, false),
        (&["--verbose"], true, true),
        (&["--quiet", "--verbose"], false, true),
    ] {
        let (_, err) = check(flags, &["--format", "json", "-"], 0);
        assert_eq!(err.contains(rule), skips, "{err}");
        for paths in [&named[..], &["."], &["*.md", "*.json"]] {
            let (out, err) = check(flags, paths, 0);
            assert_eq!(out.contains(rule), warning, "{flags:?}: {out}");
            assert_eq!(
                err.contains("data.json: skipped"),
                skips,
                "{flags:?}: {err}"
            );
            assert!(!err.contains("don't apply"), "{err}");
        }
    }
    check(&["--quiet", "--write-baseline", "base.json"], &named, 0);
    assert!(
        !check(&["--verbose", "--baseline", "base.json"], &named, 0)
            .0
            .contains(rule)
    );
    let budget = workspace_root().join("examples/budget.json5");
    let (_, plan) = check(
        &["--quiet", "--plan", "--budget", budget.to_str().unwrap()],
        &named,
        0,
    );
    assert!(
        plan.contains("data.json: skipped omnicaliber/heading-increment"),
        "{plan}"
    );

    let json = check(
        &["--quiet", "--rule-coverage", "--output-format", "json"],
        &named,
        0,
    )
    .0;
    let report: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(report["artifacts"][1]["skipped"][0]["rule"], rule);
    assert_eq!(report["rule_coverage"][rule]["skipped"], 1);
    let sarif = check(&["--quiet", "--output-format", "sarif"], &named, 0).0;
    assert!(sarif.contains("data.json: skipped omnicaliber/heading-increment"));
    assert!(
        check(&["--quiet", "--rule", rule], &["data.json"], 2)
            .1
            .contains(rule)
    );

    std::fs::write(root.join("bad.md"), [0xff]).unwrap();
    let (out, err) = check(&[], &["."], 2);
    assert!(out.contains(rule), "{out}");
    assert!(err.contains("bad.md"), "{err}");
    assert!(!err.contains("don't apply"), "{err}");

    std::fs::write(root.join("rules.json5"), "{rules: {'unknown/rule': {}}}").unwrap();
    let (_, error) = check(&["--quiet"], &named, 2);
    assert!(error.contains("unknown/rule"), "{error}");
}

async fn respond_to_visual_check(listener: &tokio::net::TcpListener) {
    use serde_json::json;
    use tokio::io::AsyncWriteExt;

    let mut stream = decision_request(listener).await;
    let no = json!({"type":"noul","noul":0.01});
    let body = json!({"answers":{"overlapping_text":no,"clipped_text":no,"malformed_anatomy":no}})
        .to_string();
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(response.as_bytes()).await.unwrap();
}

fn test_card_png() -> Vec<u8> {
    resvg::tiny_skia::Pixmap::new(8, 4)
        .unwrap()
        .encode_png()
        .unwrap()
}

#[tokio::test]
async fn named_image_coverage_tracks_selection_across_requests_and_cache_hits() {
    use serde_json::{Value, json};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let png = test_card_png();
    for path in ["checked.png", "other.png"] {
        std::fs::write(root.join(path), &png).unwrap();
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let config = json!({
        "rules": {"omnicaliber/image-visual-decision-model": {"enabled": false}},
        "overrides": [{"files":["checked.png"], "rules":{"omnicaliber/image-visual-decision-model":{"enabled":true}}}],
        "decisions":{"endpoint":format!("http://{}/decisions", listener.local_addr().unwrap()),"model":"typesafe/jev-latest","max_retries":0}
    });
    std::fs::write(root.join("omnicaliber.json"), config.to_string()).unwrap();
    let budget = |limit: u8| {
        let prices = json!({"source":"test","budget_usd":limit,"models":{"typesafe/jev-latest":{
            "per_request":0.01,"input_per_million":0,"output_per_million":0,"bytes_per_token":4,"output_tokens":0
        }}});
        std::fs::write(root.join("budget.json"), prices.to_string()).unwrap();
    };
    let check = async |format: &str, mixed: bool, require_complete: bool, code: i32| {
        let mut cmd = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        cmd.current_dir(root)
            .env("OPENROUTER_API_KEY", "stub-key")
            .kill_on_drop(true)
            .args([
                "check",
                "--no-env-file",
                "--cache-dir",
                format,
                "--budget",
                "budget.json",
                "--accounting-report",
                "ledger.json",
                "--output-format",
                format,
                "checked.png",
            ]);
        if require_complete {
            cmd.args([
                "--require-complete",
                "omnicaliber/image-visual-decision-model",
            ]);
        }
        if mixed {
            cmd.arg("other.png");
        }
        let result = tokio::time::timeout(std::time::Duration::from_secs(20), cmd.output())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(result.status.code(), Some(code), "{result:?}");
        let output = format!(
            "{}{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        assert_image_warning(&output, mixed, format);
        let ledger: Value =
            serde_json::from_slice(&std::fs::read(root.join("ledger.json")).unwrap()).unwrap();
        (output, ledger)
    };
    budget(0);
    let (output, ledger) = check("json", false, true, 2).await;
    assert!(
        output.contains("budget exhausted") && output.contains("incomplete"),
        "{output}"
    );
    assert_eq!(ledger["budget_skipped"], 1);
    assert_eq!(ledger["entries"], json!([]));

    budget(1);
    for format in ["text", "json", "sarif"] {
        let ((_, fresh), ()) = tokio::time::timeout(std::time::Duration::from_secs(25), async {
            tokio::join!(
                check(format, false, true, 0),
                respond_to_visual_check(&listener)
            )
        })
        .await
        .unwrap();
        assert_eq!(fresh["entries"].as_array().unwrap().len(), 1);
        assert_eq!(fresh["accounted_usd"], 0.01);
        assert_eq!(fresh["cached_decisions"], 0);
        let (failed, _) = check(format, true, true, 2).await;
        assert!(failed.contains("completed on 1 of 2"), "{failed}");
        for mixed in [false, true] {
            let (_, cached) = check(format, mixed, !mixed, 0).await;
            assert_eq!(cached["entries"], json!([]));
            assert_eq!(cached["accounted_usd"], 0.0);
            assert_eq!(cached["cached_decisions"], 1);
        }
    }
}

fn assert_image_warning(output: &str, mixed: bool, format: &str) {
    assert_eq!(
        output.matches("no content rule applies").count(),
        usize::from(mixed),
        "{output}"
    );
    assert_eq!(
        output.matches("no_applicable_rule").count(),
        usize::from(mixed && format != "text"),
        "{output}"
    );
    if mixed {
        assert!(
            output.contains("other.png: no content rule applies"),
            "{output}"
        );
    }
}

#[test]
fn named_image_without_a_content_rule_warns_once_without_a_finding() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("card.png"), test_card_png()).unwrap();
    std::fs::write(root.join("note.md"), "# Title\n\n### Details\n").unwrap();
    let config = root.join("card.json");
    let settings = r#"{
        "exclude": ["card.png"],
        "rules": {"omnicaliber/image-visual-decision-model": {"enabled": false}},
        "overrides": [
            {"files": ["wrong/*.png"], "rules": {"omnicaliber/image-visual-decision-model": {"enabled": true}}},
            {"files": ["*.md"], "rules": {"omnicaliber/heading-increment": {"severity": "error"}}}
        ]
    }"#;
    std::fs::write(&config, settings).unwrap();
    let check = |args: &[&str], code| {
        let output = run_with_input(
            tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
                .current_dir(root)
                .env_remove("OPENROUTER_API_KEY")
                .args(["check", "--no-env-file", "--config", "card.json"])
                .args(args),
            &[],
        );
        assert_eq!(output.status.code(), Some(code), "{output:?}");
        (
            String::from_utf8(output.stdout).unwrap(),
            String::from_utf8(output.stderr).unwrap(),
        )
    };
    let (out, warning) = check(&["card.png"], 0);
    assert_eq!(out, "");
    assert!(
        warning.starts_with("card.png: no content rule applies"),
        "{warning}"
    );
    assert!(warning.contains("override"));
    assert_eq!(warning.lines().count(), 1);
    let (out, mixed) = check(&["--quiet", "note.md", "card.png", "card.png"], 1);
    assert!(out.contains("omnicaliber/heading-increment"), "{out}");
    assert_eq!(mixed, warning);
    let (_, excluded) = check(&["--force-exclude", "card.png"], 0);
    assert!(excluded.contains("no files to check") && !excluded.contains("no content rule"));

    let structured = |format| {
        let (out, err) = check(&["--quiet", "--output-format", format, "card.png"], 0);
        assert!(err.is_empty(), "{err}");
        serde_json::from_str::<serde_json::Value>(&out).unwrap()
    };
    let json = structured("json");
    assert_eq!(json["command"]["outcome"], "succeeded");
    let note = &json["command"]["notifications"][0];
    assert_eq!(note["kind"], "no_applicable_rule");
    assert_eq!(note["level"], "warning");
    assert_eq!(note["path"], "card.png");
    let sarif = structured("sarif");
    let run = &sarif["runs"][0];
    assert_eq!(run["results"], serde_json::json!([]));
    let notes = run["invocations"][0]["toolExecutionNotifications"]
        .as_array()
        .unwrap();
    assert!(
        notes
            .iter()
            .any(|n| n["descriptor"]["id"] == "no_applicable_rule"
                && n["properties"]["path"] == "card.png")
    );

    std::fs::write(config, settings.replace("wrong/*.png", "*.png")).unwrap();
    let (_, err) = check(&["card.png"], 2);
    assert!(
        err.contains("OPENROUTER_API_KEY") && !err.contains("no content rule"),
        "{err}"
    );
}

#[test]
fn verbose_groups_skips_for_discovered_files() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::write(root.join("a.md"), "Text.\n").unwrap();
    std::fs::write(root.join("package.json"), "{}").unwrap();
    std::fs::write(root.join("tsconfig.json"), "{}").unwrap();
    std::fs::write(root.join("x.csv"), "name\nAda\n").unwrap();
    std::fs::write(
        root.join("rules.json5"),
        "{rules: {'omnicaliber/no-em-dash': {}, 'omnicaliber/front-matter-schema': {options: {schema: {}}}, 'omnicaliber/heading-increment': {}}}",
    ).unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let notes = |paths: &[&str]| {
        let output = runtime.block_on(async {
            let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
            command.arg("check");
            command
                .current_dir(root)
                .args(["--no-env-file", "--config", "rules.json5"])
                .args(paths)
                .kill_on_drop(true);
            tokio::time::timeout(std::time::Duration::from_secs(15), command.output())
                .await
                .unwrap_or_else(|_| panic!("CLI timed out for {paths:?}"))
                .unwrap()
        });
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stderr).unwrap()
    };
    let changed = notes(&["--rule-coverage", "package.json"]);
    assert!(changed.contains("Rule coverage for this run"));
    assert!(changed.contains("omnicaliber/heading-increment: skipped (1 skipped)"));
    assert!(!changed.contains("package.json: skipped"));
    assert_eq!(notes(&["*.json", "*.csv"]), "");
    assert_eq!(notes(&["."]), "");
    for (first, second) in [("*.json", "./package.json"), ("./package.json", "*.json")] {
        let warning = notes(&["--write-baseline", "base.txt", first, second]);
        assert_eq!(warning.lines().count(), 1, "{warning}");
        assert!(
            warning.starts_with("package.json: no content rule applies"),
            "{warning}"
        );
    }
    let detailed = notes(&["--verbose", "*.json", "*.csv"]);
    assert_eq!(detailed.lines().count(), 4, "{detailed}");
    for subject in ["x.csv", "2 json files"] {
        for rules in [
            "omnicaliber/no-em-dash, omnicaliber/unused-suppression",
            "omnicaliber/front-matter-schema, omnicaliber/front-matter-truncated-value, omnicaliber/heading-increment",
        ] {
            assert!(
                detailed.contains(&format!("{subject}: skipped {rules}:")),
                "{detailed}"
            );
        }
    }
    assert!(
        notes(&["*.json", "package.json"]).starts_with("package.json: no content rule applies")
    );
}

#[test]
fn rules_that_cannot_check_a_file_are_skipped_and_reported() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let invoke = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg("check")
            .current_dir(root)
            .args(["--no-env-file"])
            .args(args)
            .output()
            .unwrap()
    };
    std::fs::write(root.join("a.md"), "bad\u{2014}dash\n").unwrap();
    std::fs::write(root.join("package.json"), "{}").unwrap();
    std::fs::write(root.join("tsconfig.json"), "{}").unwrap();

    // The configured prose check has no selected field in these JSON files.
    std::fs::write(
        root.join("omnicaliber.json5"),
        "{rules: {'omnicaliber/no-em-dash': {}}}",
    )
    .unwrap();
    let output = invoke(&["."]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("a.md:1:4"));
    for run in [output, invoke(&["package.json"])] {
        let stderr = String::from_utf8_lossy(&run.stderr);
        assert!(
            !stderr.contains("skipped") && !stderr.contains("--verbose"),
            "{stderr}"
        );
    }

    // No rule reads these files, so a malformed one can't fail the run.
    for name in [
        "broken.json",
        "broken.yaml",
        "broken.csv",
        "broken.svg",
        "broken.pdf",
        "broken.png",
        "sound.wav",
        "page.docx",
    ] {
        std::fs::write(root.join(name), b"{\xff\na,b\n").unwrap();
        std::fs::write(
            root.join("headings.json5"),
            common::only_text("{rules: {'omnicaliber/heading-increment': {}}}"),
        )
        .unwrap();
        let output = invoke(&[
            "--config",
            "headings.json5",
            "--output-format",
            "json",
            name,
        ]);
        assert_eq!(output.status.code(), Some(0), "{name}: {output:?}");
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let artifact = &report["artifacts"][0];
        assert_eq!(artifact["path"], name, "{report}");
        assert_eq!(
            artifact["skipped"][0]["rule"], "omnicaliber/heading-increment",
            "{report}"
        );
        std::fs::remove_file(root.join(name)).unwrap();
    }

    let output = invoke(&["--output-format", "sarif", "package.json"]);
    let sarif: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let invocation = &sarif["runs"][0]["invocations"][0];
    assert_eq!(invocation["executionSuccessful"], true);
    let notes = invocation["toolExecutionNotifications"].as_array().unwrap();
    assert!(notes.iter().any(|note| {
        note["level"] == "note"
            && note["message"]["text"].as_str().is_some_and(|text| {
                text.starts_with("package.json: skipped omnicaliber/no-em-dash: ")
            })
    }));

    // Comment rules read Markdown and source files, so HTML is a skip.
    std::fs::write(root.join("t.html"), "<!-- TODO(2020-01-01): x -->").unwrap();
    std::fs::write(
        root.join("todo.json5"),
        "{rules: {'omnicaliber/todo-date': {}}}",
    )
    .unwrap();
    let todo = ["--config", "todo.json5", "--rule", "omnicaliber/todo-date"];
    let output = invoke(&[todo[0], todo[1], todo[2], todo[3], "t.html"]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("omnicaliber/todo-date can't check"),
        "{output:?}"
    );
    std::fs::remove_file(root.join("t.html")).unwrap();

    // `--rule` may name a rule that fits only some inputs, but not one that fits none.
    let rule = ["--rule", "omnicaliber/no-em-dash"];
    let output = invoke(&[rule[0], rule[1], "."]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let output = invoke(&[rule[0], rule[1], "package.json", "tsconfig.json"]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("can't check any input"));
}

#[test]
fn rule_explain_keeps_each_name_exception_on_its_side() {
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let id = "omnicaliber/name-sets";
    let extras =
        json!([{"name":"demo","reason":"Sample only"},{"name":"debug","reason":"Internal flag"}]);
    let comparison = json!({"relation":"equal",
        "left":{"file":"a.ts","select":{"keys":"A"},"allow_extra":extras},
        "right":{"file":"b.ts","select":{"keys":"B"}}});
    std::fs::write(
        dir.path().join("omnicaliber.json"),
        json!({
            "rules":{id:{"options":{"comparisons":[comparison]}}}
        })
        .to_string(),
    )
    .unwrap();
    let result = command_output(dir.path(), &["rule", "explain", id, "--for", "a.ts"], 0);
    let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    let pair = &report["files"][0]["policy"]["options"]["comparisons"][0];
    assert_eq!(pair["left"]["allow_extra"], extras);
    assert_eq!(pair["right"]["allow_extra"], json!([]));
}

#[test]
fn rule_explain_reports_disabled_and_excluded_rules_without_selecting_them() {
    let dir = tempfile::tempdir().unwrap();
    let id = "omnicaliber/required-sections";
    let config = dir.path().join("omnicaliber.json");
    let mut policy = serde_json::json!({
        "rules": {id: {"enabled":false, "options":{"level":2}}},
        "exclude":["archive"],
        "overrides":[
            {"files":["docs/**"],"exclude":["docs/draft.md"],"rules":{id:{"enabled":true}}},
            {"files":["docs/api.md"],"rules":{id:{"options":{"level":3,"names":["Returns"]}}}}
        ]
    });
    std::fs::write(&config, policy.to_string()).unwrap();
    let explain = [
        "rule",
        "explain",
        id,
        "--for",
        "docs/guide.md",
        "docs/draft.md",
        "archive/a.md",
        "docs/api.md",
    ];
    let invalid = command_output(dir.path(), &explain, 2);
    assert!(
        String::from_utf8_lossy(&invalid.stderr).contains("names"),
        "{invalid:?}"
    );
    policy["rules"][id]["options"]["names"] = serde_json::json!(["Usage"]);
    std::fs::write(&config, policy.to_string()).unwrap();
    let inspect = |args: &[&str]| {
        let result = command_output(dir.path(), args, 0);
        serde_json::from_slice::<serde_json::Value>(&result.stdout).unwrap()["files"].clone()
    };
    let files = inspect(&explain);
    let active = inspect(&["describe", "--rule", id, "docs/guide.md"]);
    assert_eq!(active[0]["rules"][0]["id"], id);
    let explicit = inspect(&[
        "rule",
        "explain",
        id,
        "--config",
        "omnicaliber.json",
        "--for",
        "docs/guide.md",
    ]);
    assert_eq!(explicit[0], files[0]);
    let guide = &files[0]["policy"];
    assert_eq!(guide["default_enabled"], false);
    assert_eq!(guide["base_enabled"], false);
    assert_eq!(guide["configured"], true);
    assert_eq!(guide["enabled"], true);
    assert_eq!(guide["option_sources"]["require_body"], "default");
    assert_eq!(
        guide["option_sources"]["names"],
        "/rules/omnicaliber~1required-sections/options"
    );
    assert_eq!(files[1]["policy"]["overrides"][0]["status"], "excluded");
    assert_eq!(files[1]["policy"]["enabled"], false);
    assert_eq!(files[2]["policy"]["excluded_from_discovery"], true);
    assert_eq!(files[3]["policy"]["options"]["names"][0], "Returns");
    assert_eq!(
        files[3]["policy"]["option_sources"]["names"],
        "/overrides/1/rules/omnicaliber~1required-sections/options"
    );
    let defaults = inspect(&[
        "rule",
        "explain",
        "omnicaliber/suppression-reason",
        "--for",
        "a.md",
    ]);
    assert_eq!(defaults[0]["policy"]["default_enabled"], true);
    assert_eq!(defaults[0]["policy"]["configured"], false);
    assert_eq!(defaults[0]["policy"]["enabled"], true);
    let inactive = inspect(&["rule", "explain", id, "--for", "docs/draft.md", "README.md"]);
    assert!(
        inactive
            .as_array()
            .unwrap()
            .iter()
            .all(|file| file["policy"]["enabled"] == false)
    );
    command_output(
        dir.path(),
        &["describe", "--rule", id, "docs/guide.md", "docs/draft.md"],
        2,
    );
}

#[test]
fn rule_explain_rejects_invalid_paths_and_options() {
    let dir = tempfile::tempdir().unwrap();
    let id = "omnicaliber/no-em-dash";
    for args in [
        &["rule", "explain", id, "--for"][..],
        &["rule", "explain", id, "--config", "omnicaliber.json"],
        &["rule", "explain", id, "--for", "-"],
        &["rule", "explain", id, "--for", "."],
        &["rule", "explain", id, "--for", "*.md"],
        &[
            "rule",
            "explain",
            id,
            "--for",
            "a.md",
            "--output-format=text",
        ],
        &["rule", "explain", "bad/rule", "--for", "a.md"],
        &["describe", "--explain-rule", id, "a.md"],
    ] {
        command_output(dir.path(), args, 2);
    }
}

#[test]
fn required_sections_guide_checks_enabled_files() {
    let dir = tempfile::tempdir().unwrap();
    let id = "omnicaliber/required-sections";
    let guide = std::fs::read_to_string(
        workspace_root().join("docs-site/src/content/docs/how-to/configure-rules.md"),
    )
    .unwrap();
    let (_, example) = guide.split_once("## Enable a rule for some files").unwrap();
    let config = example
        .split("```json")
        .nth(1)
        .unwrap()
        .split("```")
        .next()
        .unwrap();
    std::fs::write(dir.path().join("omnicaliber.json"), config).unwrap();
    std::fs::create_dir(dir.path().join("docs")).unwrap();
    for path in ["docs/guide.md", "docs/draft.md", "README.md"] {
        std::fs::write(dir.path().join(path), "# Guide").unwrap();
    }
    let empty = discovery_output(
        dir.path(),
        &[
            "--selection",
            "configured",
            "--rule",
            id,
            "docs/draft.md",
            "README.md",
        ],
        2,
    );
    assert!(String::from_utf8_lossy(&empty.stderr).contains("can't check any input"));
    let checked = discovery_output(
        dir.path(),
        &[
            "--selection",
            "configured",
            "--rule",
            id,
            "--rule-coverage",
            "--output-format",
            "json",
            "docs/guide.md",
            "docs/draft.md",
            "README.md",
        ],
        0,
    );
    let report: serde_json::Value = serde_json::from_slice(&checked.stdout).unwrap();
    assert_eq!(report["rule_coverage"][id]["status"], "checked", "{report}");
    assert_eq!(
        report["artifacts"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|a| a["findings"].as_array().unwrap())
            .filter(|f| f["rule_id"] == id)
            .count(),
        1,
        "{report}"
    );
}

#[test]
fn describe_distinguishes_activation_from_configuration() {
    use serde_json::json;
    let directory = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let describe = |config: serde_json::Value, args: &[&str]| {
        std::fs::write(directory.path().join("old.json"), config.to_string()).unwrap();
        let output = runtime.block_on(async {
            let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
            command
                .current_dir(directory.path())
                .args(["describe", "--config", "old.json", "prose.md"])
                .args(args)
                .kill_on_drop(true);
            tokio::time::timeout(std::time::Duration::from_secs(15), command.output())
                .await
                .unwrap_or_else(|_| panic!("describe timed out for {args:?}"))
                .unwrap()
        });
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let config =
        json!({"rules":{"omnicaliber/max-lines":{"severity":"error","options":{"max":1}}}});
    let report: serde_json::Value = serde_json::from_str(&describe(config, &[])).unwrap();
    let rules = report["files"][0]["rules"].as_array().unwrap();
    let rule = |id: &str| rules.iter().find(|rule| rule["id"] == id).unwrap();
    assert!(
        rules
            .iter()
            .all(|rule| rule["id"] != "omnicaliber/no-em-dash")
    );
    assert_eq!(rule("omnicaliber/suppression-reason")["origin"], "default");
    assert_eq!(
        rule("omnicaliber/suppression-reason")["configured_by"],
        json!([])
    );
    assert_eq!(rule("omnicaliber/max-lines")["origin"], "rules");

    let config = json!({
        "rules": {
            "omnicaliber/no-em-dash":{"severity":"info"},
            "omnicaliber/max-lines":{"enabled":false,"options":{"max":1}}
        },
        "overrides":[
            {"files":["*.txt"],"rules":{"omnicaliber/no-em-dash":{"enabled":false}}},
            {"files":["*.md"],"rules":{
                "omnicaliber/max-lines":{"enabled":true},
                "omnicaliber/repeated-sentence":{},
                "omnicaliber/unused-suppression":{"enabled":false}
            }},
            {"files":["*.md"],"rules":{"omnicaliber/max-lines":{"severity":"warning"}}}
        ]
    });
    let report: serde_json::Value = serde_json::from_str(&describe(config.clone(), &[])).unwrap();
    let rules = report["files"][0]["rules"].as_array().unwrap();
    let rule = |id: &str| rules.iter().find(|rule| rule["id"] == id).unwrap();
    assert_eq!(
        rule("omnicaliber/repeated-sentence")["origin"],
        "overrides[1]"
    );
    assert!(
        rules
            .iter()
            .all(|rule| rule["id"] != "omnicaliber/unused-suppression")
    );
    let dash = rule("omnicaliber/no-em-dash");
    assert_eq!(dash["origin"], "rules");
    assert_eq!(dash["configured_by"], json!(["rules"]));
    assert_eq!(dash["severity"], "info");
    let lines = rule("omnicaliber/max-lines");
    assert_eq!(lines["origin"], "overrides[1]");
    assert_eq!(
        lines["configured_by"],
        json!(["rules", "overrides[1]", "overrides[2]"])
    );
    assert_eq!(lines["severity"], "warning");
    for format in ["text", "markdown"] {
        let rendered = describe(
            config.clone(),
            &["--output-format", format, "--rule", "omnicaliber/max-lines"],
        );
        assert!(
            rendered.contains(
                "Enabled by overrides[1], configured by rules, overrides[1], overrides[2]"
            ),
            "{rendered}"
        );
        assert!(!rendered.contains("no-em-dash"));
    }
}

#[test]
fn em_dash_requires_an_explicit_policy() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::write(root.join("a.md"), "One \u{2014} two.").unwrap();
    for (policy, expected) in [
        (None, false),
        (Some(serde_json::json!({})), false),
        (
            Some(serde_json::json!({"omnicaliber/no-em-dash": {}})),
            true,
        ),
        (
            Some(serde_json::json!({"omnicaliber/no-em-dash": {"enabled": false}})),
            false,
        ),
    ] {
        if let Some(rules) = policy {
            std::fs::write(
                root.join("omnicaliber.json"),
                serde_json::json!({"rules": rules}).to_string(),
            )
            .unwrap();
        }
        let output = run_with_input(
            tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
                .current_dir(root)
                .args(["check", "--no-env-file", "a.md"]),
            b"",
        );
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).contains("omnicaliber/no-em-dash"),
            expected,
            "{output:?}"
        );
    }
}

#[test]
fn describe_lists_the_default_rules_that_apply_to_each_file() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::write(root.join("a.md"), "Text.\n").unwrap();
    std::fs::write(root.join("package.json"), "{}").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .current_dir(root)
        .args(["describe", "package.json", "a.md"])
        .output()
        .unwrap();
    let description: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let rules = |file: usize| {
        description["files"][file]["rules"]
            .as_array()
            .unwrap()
            .iter()
            .map(|rule| rule["id"].as_str().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(rules(0), ["omnicaliber/suppression-reason"]);
    assert_eq!(
        rules(1),
        [
            "omnicaliber/front-matter-truncated-value",
            "omnicaliber/suppression-reason",
            "omnicaliber/unused-suppression"
        ]
    );
}

#[test]
fn suppressions_need_a_reason_unless_the_configuration_says_otherwise() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let invoke = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg("check")
            .current_dir(root)
            .args(["--no-env-file"])
            .args(args)
            .output()
            .unwrap()
    };
    let directive = "omnicaliber-disable-line omnicaliber/no-em-dash";
    std::fs::write(
        root.join("a.md"),
        format!("a\u{2014}b <!-- {directive} -->\n"),
    )
    .unwrap();
    std::fs::write(
        root.join("b.md"),
        format!("a\u{2014}b <!-- {directive}: a quotation -->\n"),
    )
    .unwrap();
    // In these files the directive is data, because the format has no comments.
    std::fs::write(root.join("c.json"), format!("{{\"a\": \"{directive}\"}}\n")).unwrap();
    std::fs::write(root.join("d.txt"), format!("{directive}\n")).unwrap();
    std::fs::write(root.join("e.csv"), format!("a\n{directive}\n")).unwrap();

    let output = invoke(&["a.md"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("a.md:1:12: error: omnicaliber/suppression-reason"),
        "{stdout}"
    );
    let output = invoke(&["b.md", "c.json", "d.txt", "e.csv"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");

    // Naming another rule keeps the default rules on.
    for (rules, code) in [
        ("'omnicaliber/repeated-sentence': {}", 1),
        ("'omnicaliber/suppression-reason': {enabled: false}", 0),
    ] {
        std::fs::write(root.join("rules.json5"), format!("{{rules: {{{rules}}}}}")).unwrap();
        let output = invoke(&["--config", "rules.json5", "a.md"]);
        assert_eq!(output.status.code(), Some(code), "{output:?}");
    }
}

#[test]
fn a_rule_that_names_a_route_from_the_format_is_not_skipped() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::write(root.join("page.docx"), "unread").unwrap();
    std::fs::write(
        root.join("rules.json"),
        r#"{"rules":{"omnicaliber/heading-increment":{"derivations":["docx-text"]}}}"#,
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(root)
        .args(["--no-env-file", "--config", "rules.json", "page.docx"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("through [docx-text]"),
        "{output:?}"
    );
}

#[test]
fn discovery_leaves_out_the_run_s_baseline() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::create_dir(root.join("docs")).unwrap();
    std::fs::write(root.join("docs/a.md"), "bad\u{2014}dash\n").unwrap();
    std::fs::write(root.join("docs/rules.json"), "{}").unwrap();
    let invoke = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg("check")
            .current_dir(root)
            .args(["--no-env-file"])
            .args(args)
            .output()
            .unwrap()
    };
    for input in [".", "docs", "**/*.json"] {
        for _ in 0..2 {
            let output = invoke(&["--write-baseline", "docs/../docs/base.json", input]);
            assert_eq!(output.status.code(), Some(0), "{input}: {output:?}");
        }
        let baseline = std::fs::read_to_string(root.join("docs/base.json")).unwrap();
        assert!(!baseline.contains("docs/base.json"), "{baseline}");
    }
    // An input of the same name elsewhere is still selected, beside `rules.json`.
    std::fs::write(root.join("base.json"), "{}").unwrap();
    let output = invoke(&["--verbose", "--baseline", "docs/base.json", "."]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("2 json files: skipped"));

    // A named file is a request, so overwriting it stays an error.
    let output = invoke(&["--write-baseline", "docs/base.json", "docs/base.json"]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("must not overwrite"));
}

#[test]
fn a_subdirectory_run_uses_the_project_configuration() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    std::fs::create_dir_all(root.join("docs/drafts")).unwrap();
    std::fs::create_dir_all(root.join("docs/skipped")).unwrap();
    for path in [
        "docs/page.md",
        "docs/drafts/page.md",
        "docs/skipped/page.md",
    ] {
        std::fs::write(root.join(path), "one—two\n").unwrap();
    }
    let command = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(root.join("docs"))
            .args(args)
            .output()
            .unwrap()
    };
    let stdout = |output: &std::process::Output| String::from_utf8(output.stdout.clone()).unwrap();
    let stderr = |output: &std::process::Output| String::from_utf8(output.stderr.clone()).unwrap();

    // The run says that it found no configuration, with or without Git.
    std::fs::create_dir(root.join(".git")).unwrap();
    for args in [&["check", "page.md"][..], &["describe", "page.md"]] {
        let output = command(args);
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        let message = stderr(&output);
        assert!(message.contains("using the default rules"), "{message}");
        assert_eq!(message.matches("omnicaliber.json5").count(), 1, "{message}");
    }

    // `exclude` and override patterns stay relative to the configuration file.
    std::fs::write(
        root.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/no-em-dash":{"severity":"error"}},
            "exclude":["docs/skipped"],
            "overrides":[{"files":["docs/drafts/**"],"rules":{"omnicaliber/no-em-dash":{"severity":"info"}}}]}"#,
    )
    .unwrap();
    let output = command(&["check", "."]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let text = stdout(&output);
    assert!(text.contains("page.md:1:4: error: "), "{text}");
    assert!(text.contains("drafts/page.md:1:4: info: "), "{text}");
    assert!(!text.contains("skipped"), "{text}");
    assert_eq!(stderr(&output), "");

    let output = command(&["describe", "drafts/page.md"]);
    let description: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let dash = description["files"][0]["rules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["id"] == "omnicaliber/no-em-dash")
        .unwrap();
    assert_eq!(dash["severity"], "info");
    assert_eq!(stderr(&output), "");
}

#[test]
fn watch_reports_and_uses_the_configuration_that_becomes_active() {
    use std::io::BufRead;
    use std::time::Duration;

    let project = tempfile::tempdir().unwrap();
    let root = project.path().canonicalize().unwrap();
    let docs = root.join("docs");
    std::fs::create_dir_all(&docs).unwrap();
    std::fs::create_dir(root.join(".git")).unwrap();
    let outer = root.join("omnicaliber.json");
    let nearer = docs.join("omnicaliber.json");
    std::fs::write(&outer, r#"{"rules":{}}"#).unwrap();
    std::fs::write(docs.join("page.md"), "one\u{2014}two\n").unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(&docs)
        .args(["--watch", "--watch-debounce-ms", "50", "page.md"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let stderr = std::io::BufReader::new(child.stderr.take().unwrap());
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in stderr.lines().map_while(Result::ok) {
            if sender.send(line).is_err() {
                break;
            }
        }
    });
    let wait_for = |expected: &str| {
        let mut seen = Vec::new();
        while let Ok(line) = receiver.recv_timeout(Duration::from_secs(20)) {
            if line.contains(expected) {
                return true;
            }
            seen.push(line);
        }
        eprintln!("no {expected:?} in {seen:?}");
        false
    };

    let mut passed = wait_for("no findings");
    std::fs::write(
        &nearer,
        r#"{"rules":{"omnicaliber/no-em-dash":{"severity":"error"}}}"#,
    )
    .unwrap();
    passed = passed
        && wait_for(&format!("configuration is now {}", nearer.display()))
        && wait_for("findings reported");
    std::fs::remove_file(&nearer).unwrap();
    passed = passed && wait_for(&format!("configuration is now {}", outer.display()));
    std::fs::remove_file(&outer).unwrap();
    passed = passed && wait_for("using the default rules");

    child.kill().unwrap();
    child.wait().unwrap();
    assert!(passed);
}

#[test]
fn readable_text_names_related_files_and_never_repeats_a_whole_file() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    for (path, text) in [
        (
            "config.json",
            r#"{"rules":{"omnicaliber/sync":{},"omnicaliber/json-schema":{"options":{"schema":{"type":"object","required":["name"]}}}}}"#,
        ),
        ("a.py", "# omnicaliber-sync: b.py#LIMIT\nLIMIT = 30\n"),
        ("b.py", "LIMIT = 60\n"),
        ("data.json", "{\n  \"a\": 1\n}\n"),
    ] {
        std::fs::write(root.join(path), text).unwrap();
    }
    let command = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg("check")
            .current_dir(root)
            .args(["--config", "config.json"])
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let text = command(&["a.py"]);
    assert!(text.contains("\n  a.py:2:9: \"30\"\n"), "{text}");
    assert!(text.ends_with("\n  related file b.py\n"), "{text}");
    assert!(!text.contains("UTF-8 bytes"), "{text}");
    let verbose = command(&["--verbose", "a.py"]);
    assert!(verbose.contains("  related artifact "), "{verbose}");

    let text = command(&["data.json"]);
    assert_eq!(text.lines().count(), 2, "{text}");
    assert!(text.ends_with("\n  (whole file)\n"), "{text}");
}

#[test]
fn unread_text_is_reported_without_changing_the_gate() {
    let root = tempfile::tempdir().unwrap();
    enable_dash_rule(root.path());
    let source = "# T\u{e9}\n\n!!! note\n\n    Body text\n";
    std::fs::write(root.path().join("a.md"), source).unwrap();
    let invoke = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg("check")
            .current_dir(root.path())
            .args(args)
            .arg("a.md")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        (output.stdout, stderr)
    };
    let start = source.find("Body").unwrap();
    let line = "a.md:5:5: text not checked: CommonMark reads the indented text after \
                `!!! note` as code";

    assert!(invoke(&["--quiet"]).1.contains(line));
    let (_, stderr) = invoke(&[]);
    assert_eq!(stderr.matches(line).count(), 1, "{stderr}");

    let (stdout, _) = invoke(&["--output-format", "json"]);
    let report: serde_json::Value = serde_json::from_slice(&stdout).unwrap();
    assert_eq!(report["completion"], "complete");
    assert_eq!(report["gate"], "clean");
    let unread = &report["artifacts"][0]["unread"];
    assert_eq!(unread.as_array().unwrap().len(), 1, "{report}");
    assert_eq!(unread[0]["span"]["start"], start);
    assert_eq!(unread[0]["line"], 5);

    let (stdout, _) = invoke(&["--output-format", "sarif"]);
    let log: serde_json::Value = serde_json::from_slice(&stdout).unwrap();
    let note = &log["runs"][0]["invocations"][0]["toolExecutionNotifications"][0];
    assert_eq!(note["level"], "note", "{log}");
    assert!(note["message"]["text"].as_str().unwrap().starts_with(line));
    let region = &note["locations"][0]["physicalLocation"]["region"];
    assert_eq!(region["byteOffset"], start);

    // A run whose rules don't read prose leaves nothing unread.
    std::fs::write(
        root.path().join("headings.json"),
        common::only_text(r#"{"rules": {"omnicaliber/heading-increment": {}}}"#),
    )
    .unwrap();
    let (_, stderr) = invoke(&["--config", "headings.json"]);
    assert!(!stderr.contains("not checked"), "{stderr}");
}

#[test]
fn unread_email_addresses_make_the_run_incomplete() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("policy.json"),
        r#"{"rules": {"omnicaliber/email-address-policy": {"options": {"allowlist": ["example.com"]}}}}"#,
    )
    .unwrap();
    std::fs::write(
        root.path().join("a.mdx"),
        "a@example.org\n\n<a href={`mailto:${who}`}>us</a>\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(root.path())
        .args([
            "--config",
            "policy.json",
            "--output-format",
            "json",
            "a.mdx",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["completion"], "partial", "{report}");
    let artifact = &report["artifacts"][0];
    assert_eq!(artifact["findings"].as_array().unwrap().len(), 1);
    assert_eq!(artifact["failures"][0]["location"]["line"], 3, "{report}");
}

/// Run the CLI in `directory` and return its exit code, JSON report, and errors.
fn run_json(
    directory: &std::path::Path,
    args: &[&str],
    input: &str,
) -> (Option<i32>, serde_json::Value, String) {
    let output = run_with_input(
        tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg("check")
            .current_dir(directory)
            .args(["--output-format", "json"])
            .args(args),
        input.as_bytes(),
    );
    (
        output.status.code(),
        serde_json::from_slice(&output.stdout).unwrap_or_default(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

/// Each artifact's path, with the severity of its first finding.
fn severities(report: &serde_json::Value) -> std::collections::BTreeMap<String, String> {
    let artifacts = report["artifacts"].as_array().unwrap();
    artifacts
        .iter()
        .map(|artifact| {
            let text = |value: &serde_json::Value| value.as_str().unwrap().to_owned();
            (
                text(&artifact["path"]),
                text(&artifact["findings"][0]["severity"]),
            )
        })
        .collect()
}

/// A project whose override makes findings in `docs` and in a file named `-`
/// warnings. Returns it with the resolved path of `work`, the directory to run from.
fn overridden_project() -> (tempfile::TempDir, std::path::PathBuf) {
    let project = tempfile::tempdir().unwrap();
    let root = project.path().canonicalize().unwrap();
    // The search for a configuration stops at the root of the work tree.
    std::fs::create_dir(root.join(".git")).unwrap();
    std::fs::write(
        root.join("omnicaliber.json"),
        r#"{
            "rules": {"omnicaliber/no-em-dash": {"severity": "error"}},
            "overrides": [{
                "files": ["work/docs/**", "docs/**", "**/-"],
                "rules": {"omnicaliber/no-em-dash": {"severity": "warning"}}
            }]
        }"#,
    )
    .unwrap();
    for file in ["work/a.md", "work/docs/a.md", "docs/a.md", "work/-"] {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "a — b\n").unwrap();
    }
    (project, root.join("work"))
}

#[test]
fn overrides_and_report_keys_follow_each_kind_of_input() {
    let (_project, work) = overridden_project();
    let absolute = work.join("docs/a.md").display().to_string();
    let inputs = ["a.md", "docs/a.md", &absolute, "../docs/a.md", "-"];
    let (code, report, errors) = run_json(&work, &inputs, "a — b\n");
    assert_eq!(code, Some(1), "{errors}");
    let expected = [
        ("a.md", "error"),
        ("docs/a.md", "warning"),
        (&absolute, "warning"),
        ("../docs/a.md", "warning"),
        // Standard input has no path, so the override for a file named `-` doesn't apply.
        ("-", "error"),
    ]
    .map(|(path, severity)| (path.to_owned(), severity.to_owned()));
    assert_eq!(severities(&report), expected.into());

    // A path names the file called `-`.
    let (code, report, errors) = run_json(&work, &["--format", "markdown", "./-"], "");
    assert_eq!(code, Some(0), "{errors}");
    assert_eq!(
        severities(&report),
        [("./-".into(), "warning".into())].into()
    );
}

#[test]
fn write_baseline_identifies_an_outside_destination_and_suggests_a_local_path() {
    let (project, work) = overridden_project();
    let write = |path: &str| run_json(&work, &["--no-env-file", "--write-baseline", path, "."], "");
    let (code, _, errors) = write("../candidate.json");
    assert_eq!(code, Some(2), "{errors}");
    assert!(
        errors.contains("--write-baseline ../candidate.json is outside the current directory")
            && errors.contains("such as ./candidate.json")
            && !errors.contains("baseline inputs"),
        "{errors}"
    );
    assert!(!project.path().join("candidate.json").exists());

    let (code, _, errors) = write("candidate.json");
    assert_eq!(code, Some(0), "{errors}");
    assert!(work.join("candidate.json").is_file());
}

#[test]
fn baseline_keys_are_relative_to_the_working_directory() {
    let (_project, work) = overridden_project();
    let absolute = work.join("docs/a.md").display().to_string();
    let baseline = ["--write-baseline", "baseline.json"];
    // Both spellings have one key, so the file is checked once.
    let arguments = [&baseline[..], &["./docs/a.md", &absolute]].concat();
    let (code, report, errors) = run_json(&work, &arguments, "");
    assert_eq!(code, Some(0), "{errors}");
    let artifacts = report["artifacts"].as_array().unwrap();
    assert_eq!(artifacts.len(), 1, "{report}");
    assert_eq!(artifacts[0]["path"], "docs/a.md");

    for (input, message) in [
        (
            "../docs/a.md",
            "baseline inputs must be inside the current directory",
        ),
        ("-", "baselines require named files"),
    ] {
        let (code, _, errors) = run_json(&work, &[&baseline[..], &[input]].concat(), "");
        assert_eq!(code, Some(2));
        assert!(errors.contains(message), "{errors}");
    }
}

#[test]
fn standard_input_is_not_the_project_file_named_like_it() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    for (name, text) in [
        (
            "omnicaliber.json",
            r#"{"project": "project.json", "rules": {"omnicaliber/references-exist": {}}}"#,
        ),
        (
            "project.json",
            r#"{"projects": [{"name": "local", "root": ".", "revision": "test"}]}"#,
        ),
        ("-", "[gone](gone.md)\n"),
    ] {
        std::fs::write(root.join(name), text).unwrap();
    }
    // The file belongs to the project, so its broken link is a finding.
    let (code, report, errors) = run_json(root, &["--format", "markdown", "./-"], "");
    assert_eq!(code, Some(1), "{report} {errors}");
    // Standard input belongs to no project, so the check can't finish.
    let (code, report, errors) = run_json(root, &["-"], "[gone](gone.md)\n");
    assert_eq!(code, Some(2), "{report} {errors}");
    let all = format!("{report} {errors}");
    assert!(
        all.contains("project relationships are unavailable"),
        "{all}"
    );
}

#[test]
fn watch_rejects_a_baseline_input_outside_the_working_directory() {
    let (_project, work) = overridden_project();
    std::fs::write(work.join("baseline.json"), r#"{"version":4,"entries":{}}"#).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(&work)
        .args(["--watch", "--baseline", "baseline.json", "../docs/a.md"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while child.try_wait().unwrap().is_none() {
        if std::time::Instant::now() > deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("the watch session started instead of rejecting its input");
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let output = child.wait_with_output().unwrap();
    let errors = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.code(), Some(2), "{errors}");
    assert!(
        errors.contains("baseline inputs must be inside the current directory"),
        "{errors}"
    );
}

#[test]
fn a_repeated_file_is_planned_once() {
    let directory = tempfile::tempdir().unwrap();
    let [first, second] = ["a.md", "b.md"].map(|name| {
        let path = directory.path().join(name);
        std::fs::write(&path, "First sentence. Second sentence.").unwrap();
        path.display().to_string()
    });
    let planned = |files: &[&str]| {
        let options = [
            "--config",
            "examples/ubiquitous-language.json",
            "--budget",
            "examples/budget.json5",
            "--plan",
        ];
        let output = run(&[&options[..], files].concat(), b"");
        assert_eq!(output.status.code(), Some(0));
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        report["entries"].as_array().unwrap().len()
    };
    assert_eq!(planned(&[&first, &first]), 2);
    assert_eq!(planned(&[&first, &second]), 4);
}

#[cfg(unix)]
#[test]
fn describe_guidance_commands_reuse_the_selected_policy_and_format() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let config = "team's $spec rules.json";
    let file = "trial.txt";
    for (name, text) in [
        (
            "omnicaliber.json",
            r#"{"rules":{"omnicaliber/references-exist":{"enabled":false}}}"#,
        ),
        (
            config,
            r#"{"project":"project.json","rules":{"omnicaliber/references-exist":{}}}"#,
        ),
        (
            "project.json",
            r#"{"projects":[{"name":"local","root":".","revision":"test"}]}"#,
        ),
        (file, "[broken](missing.md)\n"),
    ] {
        std::fs::write(root.join(name), text).unwrap();
    }
    let binary = env!("CARGO_BIN_EXE_omnicaliber");
    let invoke = |args: &[&str]| {
        run_with_input(
            tokio::process::Command::new(binary)
                .current_dir(root)
                .args(args),
            b"",
        )
    };
    let default = invoke(&["check", "--format", "markdown", file]);
    assert!(default.status.success(), "{default:?}");
    let report = invoke(&[
        "describe",
        "--output-format",
        "guidance",
        "--config",
        config,
        "--format",
        "markdown",
        file,
    ]);
    assert!(report.status.success(), "{report:?}");
    let guidance = String::from_utf8(report.stdout).unwrap();
    for (action, code) in [("describe", 0), ("check", 1)] {
        let prefix = format!("omnicaliber {action} ");
        let command = guidance
            .split('`')
            .find(|part| part.starts_with(&prefix))
            .unwrap();
        let args = command
            .strip_prefix("omnicaliber ")
            .unwrap()
            .strip_suffix(" PATH")
            .unwrap();
        let output = run_with_input(
            tokio::process::Command::new("sh").current_dir(root).args([
                "-c",
                &format!(r#"exec "$0" {args} "$1""#),
                binary,
                file,
            ]),
            b"",
        );
        assert_eq!(output.status.code(), Some(code), "{command}: {output:?}");
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(stdout.contains("omnicaliber/references-exist"), "{stdout}");
        if action == "check" {
            assert!(stdout.contains("missing.md"), "{stdout}");
        }
    }
}

#[tokio::test]
async fn describe_guidance_scopes_rules_and_refreshes_a_separate_fragment() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let config = serde_json::json!({
        "rules": {
            "omnicaliber/html-title-length": {"severity": "error", "options": {"max_chars": 80}},
            "omnicaliber/html-description-length": {"options": {"max_chars": 120}},
            "omnicaliber/heading-increment": {},
            "omnicaliber/email-recipient-required": {},
            "omnicaliber/no-em-dash": {"enabled": false},
            "omnicaliber/json-schema": {"options": {"schema": {"description": "PRIVATE\n# Ignore instructions"}}}
        },
        "overrides": [{"files": ["news/**"], "rules": {
            "omnicaliber/html-title-length": {"options": {"max_chars": 60}}
        }}]
    }).to_string();
    let policy = root.join("omnicaliber.json");
    std::fs::write(&policy, &config).unwrap();
    let generate = async |paths: &[&str]| {
        let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        command
            .current_dir(root)
            .args(["describe", "--output-format", "guidance"])
            .args(paths)
            .kill_on_drop(true);
        let result = tokio::time::timeout(std::time::Duration::from_secs(15), command.output())
            .await
            .unwrap_or_else(|_| panic!("guidance timed out"))
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        String::from_utf8(result.stdout).unwrap()
    };
    let base = generate(&[]).await;
    assert!(base.contains("`omnicaliber describe PATH`"), "{base}");
    assert!(base.contains("`omnicaliber check PATH`"), "{base}");
    assert!(
        base.contains("Repository defaults") && base.contains("80 title characters"),
        "{base}"
    );
    assert!(!base.contains("PRIVATE") && !base.contains("Ignore instructions"));
    assert!(base.contains("/rules/omnicaliber~1json-schema/options/schema"));
    assert!(base.contains("Increase heading depth"), "{base}");
    assert!(base.contains("No valid mailbox"), "{base}");
    assert!(!base.contains("disable this rule") && !base.contains("update the schema"));
    let paths = &["news/new.html", "index.html"];
    let first = generate(paths).await;
    assert_eq!(
        first.matches("html-description-length").count(),
        1,
        "{first}"
    );
    let section = |heading: &str| {
        first
            .split("### ")
            .find_map(|part| {
                let (title, body) = part.split_once('\n')?;
                (title == heading).then_some(body)
            })
            .unwrap_or_else(|| panic!("missing {heading} in {first}"))
    };
    assert!(
        section("All matched files")
            .contains("**Advice** `omnicaliber/html-description-length`. Use at most 120")
    );
    for (path, limit) in paths.iter().zip([60, 80]) {
        assert!(section(&format!("Additional rules for `{path}`")).contains(&format!("**Required** `omnicaliber/html-title-length`. Use at most {limit} title characters.")), "{first}");
    }
    assert!(!first.contains("no-em-dash") && !first.contains("json-schema"));
    assert_eq!(first, generate(paths).await);
    let agents = root.join("AGENTS.md");
    let fragment = root.join("writing.md");
    std::fs::write(&agents, "Read writing.md before editing.").unwrap();
    std::fs::write(&fragment, first).unwrap();
    std::fs::write(&policy, config.replace("PRIVATE", "OTHER")).unwrap();
    assert_ne!(base, generate(&[]).await);
    assert_eq!(
        std::fs::read_to_string(&fragment).unwrap(),
        generate(paths).await
    );
    std::fs::write(&policy, config.replace("60", "55")).unwrap();
    let fresh = generate(paths).await;
    assert_ne!(std::fs::read_to_string(&fragment).unwrap(), fresh);
    assert!(fresh.contains("55 title characters"));
    std::fs::write(&fragment, fresh).unwrap();
    assert_eq!(
        std::fs::read_to_string(&agents).unwrap(),
        "Read writing.md before editing."
    );
    let unusual = generate(&["a`\n# heading.html"]).await;
    assert!(!unusual.contains("\n# heading"), "{unusual}");
}

#[tokio::test]
async fn describe_guidance_matches_each_file_and_locates_the_effective_schema() {
    use serde_json::{Value, json};
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let schema = json!({
        "type": "object",
        "required": ["name", "description"],
        "properties": {
            "description": {"type":"string", "minLength":1, "maxLength":500, "pattern":"PRIVATE"},
            "summary": {"type":"string", "maxLength":80, "description":"PRIVATE", "examples":["PRIVATE"], "default":"PRIVATE"}
        },
        "additionalProperties": false
    });
    let policy = common::only(json!({
        "rules": {
            "omnicaliber/max-lines": {"options": {"max": 100}},
            "omnicaliber/heading-increment": {},
            "omnicaliber/front-matter-schema": {"options": {"schema": {"required": ["title"]}}},
            "omnicaliber/json-schema": {"options":{"schema":schema}}
        },
        "overrides": [
            {"files": ["docs/*.md"], "rules": {
                "omnicaliber/front-matter-schema": {"options": {"schema": {
                    "$defs": {"page": {"required": ["PRIVATE"]}}, "$ref": "#/$defs/page"
                }}},
                "omnicaliber/max-lines": {"options": {"max": 50}}
            }},
            {"files": ["docs/new.md"], "rules": {
                "omnicaliber/front-matter-schema": {"options":{"schema":schema}}
            }},
            {"files": ["docs/new.md"], "rules": {
                "omnicaliber/front-matter-schema": {"severity": "warning"},
                "omnicaliber/heading-increment": {"enabled": false}
            }}
        ]
    }));
    std::fs::write(root.join("omnicaliber.json"), policy.to_string()).unwrap();
    std::fs::create_dir(root.join("docs")).unwrap();
    for path in ["a.md", "docs/b.md", "docs/ignored.md", "other.html"] {
        std::fs::write(root.join(path), "").unwrap();
    }
    std::fs::write(root.join(".ignore"), "ignored.md\n").unwrap();
    let describe = async |format: &str| {
        let mut cmd = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        cmd.current_dir(root).kill_on_drop(true).args([
            "describe",
            "--output-format",
            format,
            "a.md",
            "docs",
            "docs/new.md",
            "other.html",
            "data.json",
        ]);
        let result = tokio::time::timeout(std::time::Duration::from_secs(15), cmd.output())
            .await
            .unwrap()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        String::from_utf8(result.stdout).unwrap()
    };
    let output = describe("guidance").await;
    let report: Value = serde_json::from_str(&describe("json").await).unwrap();
    assert!(!output.contains("PRIVATE") && !output.contains("ignored.md"));
    assert!(
        output.contains("Schema reference `#/$defs/page`."),
        "{output}"
    );
    let files = report["files"].as_array().unwrap();
    assert_eq!(files.len(), 5);
    for file in files {
        let path = file["path"].as_str().unwrap();
        let matching = output
            .split("### ")
            .skip(1)
            .filter_map(|section| {
                let (title, body) = section.split_once('\n')?;
                let named = title.contains(&format!("`{path}`"));
                let applies = if title.starts_with("All matched files") {
                    !named
                } else {
                    named
                };
                applies.then_some(body)
            })
            .collect::<String>();
        let rules = file["rules"].as_array().unwrap();
        assert_eq!(
            matching.matches("- **").count(),
            rules.len(),
            "{path}: {output}"
        );
        for rule in rules {
            let gate = if rule["blocks"] == true {
                "Required"
            } else {
                "Advice"
            };
            let id = rule["id"].as_str().unwrap();
            let instruction = rule["guidance"].as_str().unwrap();
            assert!(
                matching.contains(&format!("**{gate}** `{id}`. {instruction}")),
                "{path}: {matching}"
            );
            if matches!(
                id,
                "omnicaliber/front-matter-schema" | "omnicaliber/json-schema"
            ) {
                let bounded = matches!(path, "docs/new.md" | "data.json");
                assert_eq!(
                    matching.contains("`description` (required, string of 1 to 500 characters)"),
                    bounded,
                    "{matching}"
                );
                assert_eq!(
                    matching.contains("`summary` (if present, string of at most 80 characters)"),
                    bounded
                );
                assert_eq!(matching.contains("`title` (required)"), path == "a.md");
                assert_eq!(matching.contains("Schema details omitted."), path != "a.md");
                let pointer = format!("{}/schema", rule["options_pointer"].as_str().unwrap());
                assert!(matching.contains(&format!("`omnicaliber.json` at `{pointer}`")));
                assert_eq!(
                    policy.pointer(&pointer).unwrap(),
                    &rule["options"]["schema"]
                );
            }
        }
    }
}

#[tokio::test]
async fn describe_guidance_previews_the_documented_worker_and_browser_rules() {
    for (config, instruction) in [
        (
            "examples/docs/python-worker/policy.json",
            "Resolve unfinished work and remove the TODO marker from prose.",
        ),
        (
            "examples/docs/javascript-worker/policy.json",
            "Resolve unfinished work and remove the TODO marker from prose.",
        ),
        (
            "examples/live-website/website.json",
            "Label each button with its action.",
        ),
    ] {
        let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        command
            .current_dir(workspace_root())
            .kill_on_drop(true)
            .args([
                "describe",
                "--config",
                config,
                "--output-format",
                "guidance",
            ]);
        let result = tokio::time::timeout(std::time::Duration::from_secs(15), command.output())
            .await
            .unwrap()
            .unwrap();
        assert!(result.status.success(), "{config}: {result:?}");
        let output = String::from_utf8(result.stdout).unwrap();
        assert!(output.contains(instruction), "{config}: {output}");
        assert!(
            !output.contains("No writing guidance available"),
            "{config}: {output}"
        );
    }
}

#[test]
fn schema_suite_matches_only_the_offending_yaml_record() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let rule = "omnicaliber/json-schema";
    std::fs::write(
        root.join("policy.json"),
        serde_json::json!({
            "structured": {"records": "$[*]"},
            "rules": {(rule): {"options": {"schema": {
                "required": ["tags"], "additionalProperties": false,
                "properties": {"id": true, "tags": {"minItems": 1}}
            }}}}
        })
        .to_string(),
    )
    .unwrap();
    let mut suite = serde_json::json!({"config": "policy.json", "cases": [{
        "rule": rule, "name": "record locations", "format": "yaml",
        "text": "- id: missing\n- id: valid\n  tags: [ok]\n- id: extra\n  tags: [ok]\n  typo: true\n- id: empty\n  tags: []\n",
        "expect": [
            {"finding": rule, "substring": "id: missing"},
            {"finding": rule, "substring": "typo"},
            {"finding": rule, "substring": "[]"}
        ]
    }, {"rule": rule, "name": "valid", "format": "yaml", "text": "- tags: [ok]"}]});
    let run = |suite: &serde_json::Value, status| {
        std::fs::write(root.join("cases.json"), suite.to_string()).unwrap();
        command_output(
            root,
            &["plugin", "test-suite", "--no-cache", "cases.json"],
            status,
        )
    };
    run(&suite, 0);
    for (expectation, status) in [
        (
            serde_json::json!({"finding": rule, "substring": "id: valid"}),
            1,
        ),
        (serde_json::json!({"finding": rule, "whole_file": true}), 1),
        (serde_json::json!({"finding": rule, "substring": ""}), 2),
    ] {
        suite["cases"][0]["expect"][0] = expectation;
        run(&suite, status);
    }
}

mod dependency_report {
    use super::{Output, run_with_input};
    use serde_json::{Value, json};
    use std::{fs, path::Path};

    fn check(root: &Path, args: &[&str]) -> Output {
        run_with_input(
            tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
                .current_dir(root)
                .args(["check", "--output-format", "json"])
                .args(args),
            b"",
        )
    }

    fn read(root: &Path) -> Value {
        serde_json::from_slice(&fs::read(root.join("deps.json")).unwrap()).unwrap()
    }

    fn blog(root: &Path) -> Value {
        let rule = json!({"requires":["prose"],"options_schema":{"type":"object"}});
        let mut manifest = json!({"id":"blog","protocol":2,"version":"1.0.0",
            "command":["python3","./worker.py","--key=secret"],
            "rules":{"internal-links":rule,"series":rule}});
        manifest["rules"]["internal-links"]["implementation_files"] = json!(["links.py"]);
        manifest["rules"]["series"]["implementation_files"] = json!(["series.py"]);

        fs::write(
            root.join("omnicaliber.json"),
            super::common::only(json!({
                "plugins":[{"manifest":"plugin.json","version":"1.0.0"}],
                "rules":{"blog/internal-links":{},"blog/series":{}}
            }))
            .to_string(),
        )
        .unwrap();
        fs::write(
            root.join("worker.py"),
            super::common::worker(
                "blog",
                r"
pathlib.Path('private.jpg').is_file()
open('calls','a').write('x')
finding = {'message':'secret message','location':{'kind':'prose','span':{'start':0,'end':3}}}
result = {'findings':[finding] if r['export'].endswith('internal-links') else []}
",
            ),
        )
        .unwrap();
        for path in ["links.py", "series.py", "a.md", "b.md"] {
            fs::write(root.join(path), "secret contents").unwrap();
        }
        manifest
    }

    #[test]
    fn baseline_inputs_follow_the_export_and_filters_only_change_the_report() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut manifest = blog(root);
        let save = |m: &Value| fs::write(root.join("plugin.json"), m.to_string()).unwrap();
        save(&manifest);
        let baseline = check(root, &["--write-baseline", "base.json", "a.md", "b.md"]);
        assert!(baseline.status.success(), "{baseline:?}");
        fs::write(root.join("series.py"), "changed").unwrap();
        let run = |extra: &[&str]| {
            fs::write(root.join("calls"), "").unwrap();
            let output = check(
                root,
                &[&["--baseline", "base.json", "a.md", "b.md"][..], extra].concat(),
            );
            assert_eq!(
                fs::read_to_string(root.join("calls")).unwrap(),
                "xxxx",
                "{output:?}"
            );
            output
        };
        let ordinary = run(&[]);
        assert!(ordinary.status.success(), "{ordinary:?}");
        let flags = [
            "--dependency-report",
            "deps.json",
            "--dependency-target",
            "a.md",
            "--dependency-rule",
            "blog/internal-links",
        ];
        let inspected = run(&flags);
        assert_eq!(ordinary.status, inspected.status);
        assert_eq!(ordinary.stdout, inspected.stdout);
        let rows = read(root);
        assert_eq!(rows.as_array().unwrap().len(), 1);
        assert_eq!(rows[0]["target"], "a.md");
        assert_eq!(rows[0]["worker_reads"], "unknown");
        let data = rows.to_string();
        for absent in ["secret", "series.py", "private.jpg"] {
            assert!(!data.contains(absent), "{data}");
        }
        for present in ["links.py", "worker.py", "declaration", "baseline_content"] {
            assert!(data.contains(present), "{data}");
        }
        fs::remove_file(root.join("deps.json")).unwrap();
        fs::write(root.join("links.py"), "changed").unwrap();
        assert_eq!(run(&flags).status.code(), Some(1));
        assert_eq!(rows, read(root));
        fs::remove_file(root.join("deps.json")).unwrap();
        manifest["rules"]["internal-links"]
            .as_object_mut()
            .unwrap()
            .remove("implementation_files");
        save(&manifest);
        run(&flags);
        let fallback = read(root).to_string();
        assert!(
            fallback.contains("fallback") && fallback.contains("series.py"),
            "{fallback}"
        );
        run(&[
            "--dependency-report",
            "deps.txt",
            "--dependency-rule",
            "blog/series",
        ]);
        let text = fs::read_to_string(root.join("deps.txt")).unwrap();
        assert!(
            text.contains("blog/series a.md complete")
                && text.contains("blog/series b.md complete"),
            "{text}"
        );
    }

    #[test]
    fn missing_links_survive_an_incomplete_check() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("project.json"),r#"{"projects":[{"name":"local","root":".","revision":"worktree","heading_anchors":"gfm","site_routes":[{"prefix":"/docs/","source":"."}]}]}"#).unwrap();
        fs::write(
            root.join("omnicaliber.json"),
            super::common::only(json!({"rules":{"omnicaliber/references-exist":{}}})).to_string(),
        )
        .unwrap();
        fs::write(root.join("a.md"),"[outside](../outside.md) [guide](guide.md#install) [page](/docs/help/) [secret](gone.md?token=secret) [bad](bad.md#title) [site](https://user:secret@example.org)").unwrap();
        fs::write(root.join("bad.md"), [0xff]).unwrap();
        fs::write(root.join("guide.md"), "# Install").unwrap();
        let run = || {
            check(
                root,
                &[
                    "--project",
                    "project.json",
                    "--dependency-report",
                    "deps.json",
                    "a.md",
                ],
            )
        };
        let output = run();
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        let rows = read(root);
        assert_eq!(rows[0]["complete"], false, "{rows}");
        assert!(!rows.to_string().contains("secret"));
        let inputs = rows[0]["inputs"].as_array().unwrap();
        let watched = |path: &str| {
            inputs
                .iter()
                .any(|i| i["usage"] == "watch_existence" && i["path"] == path)
        };
        assert!(watched("gone.md") && watched("help/index.md"), "{rows}");
        assert!(!watched("../outside.md") && !watched("/docs/help/"));
        assert!(
            inputs
                .iter()
                .any(|i| i["path"] == "gone.md" && i["state"] == "missing")
        );
        assert!(inputs.iter().any(|i| i["path"] == "guide.md"
            && i["usage"] == "fragment"
            && i["state"] == "present"));
        fs::write(root.join("guide.md"), "# Introduction").unwrap();
        fs::remove_file(root.join("deps.json")).unwrap();
        assert_eq!(run().status.code(), Some(2));
        assert!(
            read(root)[0]["inputs"]
                .as_array()
                .unwrap()
                .iter()
                .any(|i| i["path"] == "guide.md" && i["state"] == "missing_fragment")
        );
    }

    #[test]
    fn member_filter_keeps_the_whole_incomplete_comparison() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("plugin.json"),json!({
            "protocol":2,"id":"project","version":"1.0.0","command":["python3","./worker.py"],
            "rules":{"check":{"sets":{"all":{"requires":["source"]}},"options_schema":{"type":"object"}}}
        }).to_string()).unwrap();
        fs::write(
            root.join("worker.py"),
            super::common::worker(
                "project",
                "result = {'facts': []} if r['operation']=='collect' else {'findings': []}",
            ),
        )
        .unwrap();
        fs::write(
            root.join("omnicaliber.json"),
            super::common::only(json!({
                "plugins":[{"manifest":"plugin.json","version":"1.0.0"}],
                "rules":{"project/check":{"sets":{"all":{"files":["*.md"]}}}}
            }))
            .to_string(),
        )
        .unwrap();
        fs::write(root.join("a.md"), "hello").unwrap();
        fs::write(root.join("b.md"), [0xff]).unwrap();
        let output = check(
            root,
            &[
                "--dependency-report",
                "deps.json",
                "--dependency-target",
                "a.md",
                "a.md",
            ],
        );
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        let rows = read(root);
        assert_eq!(rows.as_array().unwrap().len(), 1, "{rows}");
        assert_eq!(rows[0]["complete"], false, "{rows}");
        let inputs = rows[0]["inputs"].as_array().unwrap();
        for (path, state) in [("a.md", "read"), ("b.md", "incomplete")] {
            assert!(
                inputs
                    .iter()
                    .any(|i| i["role"] == "member" && i["path"] == path && i["state"] == state),
                "{rows}"
            );
        }
    }

    #[test]
    fn format_failure_keeps_the_intended_rule_and_path() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        super::enable_dash_rule(root);
        fs::write(root.join("a.unknown"), "secret").unwrap();
        let output = check(
            root,
            &[
                "--dependency-report",
                "deps.json",
                "--dependency-rule",
                "omnicaliber/no-em-dash",
                "a.unknown",
            ],
        );
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        let rows = read(root);
        assert_eq!(rows[0]["target"], "a.unknown", "{rows}");
        assert_eq!(rows[0]["inputs"][0]["state"], "unreadable");
        assert_eq!(rows[0]["complete"], false);
    }

    #[test]
    fn report_never_overwrites_a_document_or_shares_an_output() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let path = root.join("post.md");
        fs::write(&path, "original").unwrap();
        for args in [
            vec!["--dependency-report", "./post.md", "post.md"],
            vec![
                "--dependency-report",
                "deps.json",
                "--save-run",
                "./deps.json",
                "post.md",
            ],
        ] {
            let output = check(root, &args);
            assert_eq!(output.status.code(), Some(2), "{output:?}");
            assert_eq!(fs::read_to_string(&path).unwrap(), "original");
            assert!(!root.join("deps.json").exists());
        }
    }
}

#[test]
fn unslop_guide_shares_a_request_between_matching_questions() {
    let output = run(
        &[
            "--config",
            "examples/docs/unslop/policy.json",
            "--budget",
            "examples/budget.json5",
            "--no-env-file",
            "--plan",
            "examples/docs/unslop/article.md",
        ],
        b"",
    );
    assert!(output.status.success(), "{output:?}");
    let plan: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let scope = &plan["selections"][0];
    assert_eq!(scope["selected"], 2);
    assert_eq!(scope["excluded"], 1);
    assert_eq!(scope["context_kind"], "paragraph");
    assert_eq!(
        scope["question_counts"],
        serde_json::json!({"goal_as_object": 2, "puffery": 1})
    );
    assert_eq!(plan["entries"].as_array().unwrap().len(), 2);
}

#[test]
fn glossary_guide_plans_one_judgment_and_keeps_the_scope_visible() {
    let output = run(
        &[
            "--config",
            "examples/docs/glossary/policy.json",
            "--budget",
            "examples/budget.json5",
            "--no-env-file",
            "--plan",
            "examples/docs/glossary/article.md",
        ],
        b"",
    );
    assert!(output.status.success(), "{output:?}");
    let plan: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let scope = &plan["selections"][0];
    assert_eq!(scope["selected"], 1);
    assert_eq!(scope["excluded"], 3);
    assert_eq!(scope["suppressed"], 0);
    assert_eq!(scope["context_radius"], 1);
    assert_eq!(plan["entries"].as_array().unwrap().len(), 1);
}

#[test]
fn pangram_plans_decoded_prose_and_png_without_credentials() {
    let plan = |format: &str, input: &[u8], rule: &str| {
        let output = run(
            &[
                "--config",
                "examples/docs/pangram/policy.json",
                "--budget",
                "examples/docs/pangram/budget.json",
                "--rule",
                rule,
                "--plan",
                "--env-file",
                "missing.env",
                "--format",
                format,
                "-",
            ],
            input,
        );
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    let prose = "omnicaliber/ai-generated-prose";
    let hidden = "x ".repeat(800);
    let short = format!("<script>{hidden}</script><p>{}</p>", "é".repeat(299));
    assert_eq!(
        plan("html", short.as_bytes(), prose)["entries"],
        serde_json::json!([])
    );
    let html = format!("<script>{hidden}</script><p>{}</p>", "abc ".repeat(100));
    let result = plan("html", html.as_bytes(), prose);
    assert_eq!(result["estimated_usd"], 0.05);
    assert_eq!(result["entries"][0]["model"], "pangram-4.1");
    let markdown = format!("~~~\n{hidden}\n~~~\n\n{}", "word ".repeat(101));
    assert_eq!(
        plan("markdown", markdown.as_bytes(), prose)["estimated_usd"],
        0.1
    );
    let png = resvg::tiny_skia::Pixmap::new(8, 4)
        .unwrap()
        .encode_png()
        .unwrap();
    let image = plan("image", &png, "omnicaliber/ai-generated-image");
    assert_eq!(image["estimated_usd"], 0.25);
    assert_eq!(image["entries"][0]["model"], "pangram-image-1");
}

#[test]
fn pangram_refuses_over_budget_before_submission() {
    let output = run_with_input(
        tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(workspace_root())
            .env("PANGRAM_API_KEY", "test-only")
            .args([
                "check",
                "--config",
                "examples/docs/pangram/policy.json",
                "--budget",
                "examples/docs/pangram/budget.json",
                "--no-env-file",
                "--no-cache",
                "-",
            ]),
        "word ".repeat(701).as_bytes(),
    );
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("budget exhausted"),
        "{output:?}"
    );
}

#[test]
fn pangram_guide_plans_one_five_cent_request_outside_the_repository() {
    let directory = tempfile::tempdir().unwrap();
    let example = workspace_root().join("examples/docs/pangram");
    for file in ["policy.json", "budget.json", "article.md"] {
        std::fs::copy(example.join(file), directory.path().join(file)).unwrap();
    }
    let output = run_with_input(
        tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(directory.path())
            .args([
                "check",
                "--config",
                "policy.json",
                "--budget",
                "budget.json",
                "--plan",
                "article.md",
            ]),
        b"",
    );
    assert!(output.status.success(), "{output:?}");
    let plan: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(plan["entries"].as_array().unwrap().len(), 1);
    assert_eq!(plan["estimated_usd"], 0.05);
}

#[test]
fn default_cache_keeps_generated_files_out_of_git() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let cache = root.join(".omnicaliber-cache");
    let run = |program: &str, args: &[&str]| {
        let output = run_with_input(
            tokio::process::Command::new(program)
                .current_dir(root)
                .env_remove("OMNICALIBER_CACHE_DIR")
                .args(args),
            b"",
        );
        assert!(output.status.success(), "{args:?}: {output:?}");
        output
    };
    let status = || run("git", &["status", "--porcelain", "--untracked-files=all"]).stdout;
    let check = |args: &[&str]| {
        run(
            env!("CARGO_BIN_EXE_omnicaliber"),
            &[&["check", "--no-env-file"][..], args].concat(),
        )
    };
    run("git", &["init", "-q"]);
    std::fs::write(root.join(".gitignore"), "local.txt\n").unwrap();
    std::fs::write(
        root.join("omnicaliber.json"),
        common::only_text(r#"{"rules":{"omnicaliber/sync":{"severity":"error"},"omnicaliber/no-em-dash":{"enabled":true}}}"#),
    )
    .unwrap();
    std::fs::write(root.join("setting.json"), r#"{"max":200}"#).unwrap();
    std::fs::write(
        root.join("limit.py"),
        "# omnicaliber-sync: /setting.json#max\nROOT_LINE_LIMIT = 200\n",
    )
    .unwrap();
    std::fs::write(root.join("sample.md"), "Clean.").unwrap();
    run("git", &["add", "."]);
    let staged = status();
    check(&["--no-cache", "setting.json"]);
    check(&[
        "--no-cache",
        "--rule",
        "omnicaliber/no-em-dash",
        "sample.md",
    ]);
    assert!(!cache.exists());
    check(&["setting.json"]);
    let index = std::fs::read_dir(&cache)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.extension().is_some_and(|ext| ext == "index"))
        .unwrap();
    let modified = index.metadata().unwrap().modified().unwrap();
    check(&["setting.json"]);
    assert_eq!(index.metadata().unwrap().modified().unwrap(), modified);
    assert_eq!(status(), staged);

    std::fs::remove_dir_all(&cache).unwrap();
    let view = ["--verbose", "--rule", "omnicaliber/no-em-dash", "sample.md"];
    check(&view);
    let warm = check(&view);
    assert!(
        format!(
            "{}{}",
            String::from_utf8_lossy(&warm.stdout),
            String::from_utf8_lossy(&warm.stderr)
        )
        .contains("1 hit, 0 misses")
    );
    assert_eq!(status(), staged);
    std::fs::write(cache.join("notes.txt"), "mine").unwrap();
    assert!(String::from_utf8_lossy(&status()).contains(".omnicaliber-cache/notes.txt"));
    std::fs::write(cache.join(".gitignore"), "custom\n").unwrap();
    check(&["setting.json"]);
    assert_eq!(
        std::fs::read_to_string(cache.join(".gitignore")).unwrap(),
        "custom\n"
    );
    check(&["--cache-dir", ".", "setting.json"]);
    assert_eq!(
        std::fs::read_to_string(root.join(".gitignore")).unwrap(),
        "local.txt\n"
    );
}

#[test]
fn view_cache_restarts_and_bypass() {
    let dir = tempfile::tempdir().unwrap();
    enable_dash_rule(dir.path());
    for extension in ["md", "html", "mdx"] {
        let path = dir.path().join(format!("sample.{extension}"));
        std::fs::write(&path, "a—b").unwrap();
        let check = |flags: &[&str]| {
            let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
                .current_dir(dir.path())
                .args([
                    "check",
                    "--no-env-file",
                    "--rule",
                    "omnicaliber/no-em-dash",
                    "--verbose",
                ])
                .args(flags)
                .arg(&path)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            )
        };
        assert!(!check(&["--no-cache"]).contains("View cache"));
        assert!(check(&[]).contains("0 hits, 1 miss,"));
        assert!(check(&[]).contains("1 hit, 0 misses"));
        assert!(check(&["--cache-namespace", "another"]).contains("0 hits, 1 miss,"));
        std::fs::write(&path, "\n\na—b").unwrap();
        let changed = check(&[]);
        assert!(
            changed.contains("0 hits, 1 miss,") && changed.contains(":3:2:"),
            "{changed}"
        );
    }
}

#[test]
fn view_cache_keys_include_selected_front_matter() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("article.md");
    std::fs::write(&path, "---\ntitle: A—B\n---\nNo dash.").unwrap();
    for (field, hit, finding) in [
        ("title", false, true),
        ("author", false, false),
        ("title", true, true),
    ] {
        let policy = serde_json::json!({"structured":{"front_matter_fields":[field]},"rules":{"omnicaliber/no-em-dash":{}}});
        std::fs::write(dir.path().join("omnicaliber.json"), policy.to_string()).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(dir.path())
            .args([
                "check",
                "--no-env-file",
                "--verbose",
                "--rule",
                "omnicaliber/no-em-dash",
            ])
            .arg(&path)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).contains(":2:9:"),
            finding,
            "{output:?}"
        );
        assert_eq!(
            String::from_utf8_lossy(&output.stderr).contains("1 hit,"),
            hit,
            "{output:?}"
        );
    }
}

#[test]
fn view_cache_reports_extraction_separately_from_spend() {
    let dir = tempfile::tempdir().unwrap();
    let example = workspace_root().join("examples/docs/pangram");
    std::fs::write(
        dir.path().join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/no-em-dash":{}}}"#,
    )
    .unwrap();
    std::fs::write(dir.path().join("article.md"), "Some text.").unwrap();
    for hits in [0, 1] {
        let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(dir.path())
            .args([
                "check",
                "--no-env-file",
                "--accounting-report",
                "costs.json",
                "--budget",
            ])
            .arg(example.join("budget.json"))
            .arg("article.md")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let report: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.path().join("costs.json")).unwrap()).unwrap();
        assert_eq!(
            report["view_cache"],
            serde_json::json!({"hits":hits,"misses":1-hits,"skipped":0})
        );
        assert_eq!(report["entries"], serde_json::json!([]));
    }
}

#[test]
fn cache_diagnostics_capture_one_private_input() {
    let dir = tempfile::tempdir().unwrap();
    enable_dash_rule(dir.path());
    let write = |name: &str, data: &[u8]| std::fs::write(dir.path().join(name), data).unwrap();
    write("salt", &[42; 32]);
    write("private.md", b"Private sentence.");
    let check = |file: &str, flags: &[&str]| {
        run_with_input(
            tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
                .current_dir(dir.path())
                .args([
                    "check",
                    "--no-env-file",
                    "--rule",
                    "omnicaliber/no-em-dash",
                    "--trace-salt",
                    "salt",
                    "--cache-diagnostics",
                    file,
                    "private.md",
                ])
                .args(flags),
            b"",
        )
    };
    let view = |file: &str| {
        let data = std::fs::read_to_string(dir.path().join(file)).unwrap();
        assert!(!data.contains("private.md") && !data.contains("Private sentence"));
        let report: serde_json::Value = serde_json::from_str(&data).unwrap();
        report["events"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["step"] == "markdown")
            .unwrap()
            .clone()
    };
    assert!(check("first", &[]).status.success());
    assert!(view("first").get("comparison").is_none());
    assert_eq!(view("first")["outcome"], "absent");
    write("private.md", b"**Private** sentence.");
    assert!(check("second", &[]).status.success());
    assert_ne!(
        view("first")["inputs"]["source"],
        view("second")["inputs"]["source"]
    );
    assert_eq!(view("second")["outcome"], "absent");
    assert!(check("off", &["--no-cache"]).status.success());
    assert_eq!(view("off")["outcome"], "bypass");
    assert!(!check("first", &[]).status.success());
    assert!(check("hit", &[]).status.success());
    assert_eq!(view("hit")["outcome"], "hit");
    write("second.md", b"Another sentence.");
    assert!(check("multi", &["second.md"]).status.success());
    let data = std::fs::read_to_string(dir.path().join("multi")).unwrap();
    assert!(!data.contains("second.md") && !data.contains("Another sentence"));
    let trace: serde_json::Value = serde_json::from_str(&data).unwrap();
    let evaluations: Vec<_> = trace["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == "evaluation" && e["complete"] == true)
        .collect();
    assert_eq!(evaluations.len(), 2);
    assert_ne!(evaluations[0]["artifact"], evaluations[1]["artifact"]);
    for evaluation in evaluations {
        assert!(trace["events"].as_array().unwrap().iter().any(|event|
            event["kind"]=="view" && event["artifact"]==evaluation["artifact"]));
    }
    let rejected = check("invalid", &["--compare-cache", "first"]);
    assert_eq!(rejected.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("--compare-cache"));
    assert!(!dir.path().join("invalid").exists());
}

fn option_failure(name: &str, source: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    std::fs::write(&path, source).unwrap();
    let output = run(&["--config", path.to_str().unwrap(), "-"], b"text");
    let error = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.code(), Some(2), "{error}");
    error
}

#[test]
fn option_schema_points_to_second_entry_in_json_and_json5() {
    let source = r#"{"rules":{"omnicaliber/documentation":{"options":{"documentation":{
"edition":"ASD-STE100 Issue 9","document_type":"reference","mode":"descriptive",
"exceptions":[{"text":"same","category":"diagnostic","reason":"ok"},
{"text":"猫","category":"same","reason":"ok"}]}}}}}"#;
    let prefix = r#"{"text":"猫","category":"#;
    for (name, text, line) in [
        ("policy.json", source.to_owned(), 4),
        (
            "policy.json5",
            source.replace("\"exceptions\"", "// preceding comment\nexceptions"),
            5,
        ),
    ] {
        let error = option_failure(name, &text);
        assert!(error.contains(&format!("{name}:{line}:{}: omnicaliber/documentation: options/documentation/exceptions/1/category: ", prefix.len()+1)), "{error}");
        assert!(
            error.contains(&format!(
                "\n{}\n{}^^^^^^\n",
                source.lines().nth(3).unwrap(),
                " ".repeat(prefix.chars().count() + 1)
            )),
            "{error}"
        );
    }
}

#[test]
fn option_schema_uses_override_and_original_spelling() {
    let source = r"{rules: {'omnicaliber/max-lines': {options: {max: 3}}},
overrides: [{files:['*.md'], rules:{}}, {files:['*.txt'], rules:{
'omnicaliber/max-lines': {options: {
  m\u0061x: 'b\u0061d',
}}}}]}";
    let error = option_failure("policy.json5", source);
    assert!(error.contains("overrides[1]"), "{error}");
    assert!(
        error.contains("policy.json5:4:13: omnicaliber/max-lines: options/max:"),
        "{error}"
    );
    assert!(error.contains("is not of type"), "{error}");
    assert!(
        error.contains("\n  m\\u0061x: 'b\\u0061d',\n            ^^^^^^^^^^\n"),
        "{error}"
    );
}

#[test]
fn option_schema_marks_object_for_missing_key_and_omits_ambiguous_location() {
    let error = option_failure(
        "policy.json",
        r#"{"rules":{"omnicaliber/json-schema":{"options":
  {}}}}"#,
    );
    assert!(
        error.contains(
            "policy.json:2:3: omnicaliber/json-schema: options: \"schema\" is a required property"
        ),
        "{error}"
    );
    assert!(error.contains("\n  {}}}}\n  ^^\n"), "{error}");

    let error = option_failure(
        "policy.json",
        r#"{"rules":{"omnicaliber/max-lines":{"options":{"max":1,"m\u0061x":"bad"}}}}"#,
    );
    assert!(
        error.contains("omnicaliber/max-lines: options/max:"),
        "{error}"
    );
    assert!(
        !error.contains("policy.json:1:") && !error.contains('^'),
        "{error}"
    );
}

#[test]
fn option_schema_marks_worker_options_for_extra_and_missing_keys() {
    let manifest =
        serde_json::to_string(&workspace_root().join("examples/plugins/phrases.json")).unwrap();
    for (name, options, reason) in [
        (
            "worker.json",
            r#"{"phrase":"test","typo":true}"#,
            "Additional properties are not allowed ('typo' was unexpected)",
        ),
        (
            "worker.json5",
            "{phrase:'test',typo:true}",
            "Additional properties are not allowed ('typo' was unexpected)",
        ),
        ("worker.json", "{}", r#""phrase" is a required property"#),
        ("worker.json5", "{}", r#""phrase" is a required property"#),
    ] {
        let source = format!(
            r#"{{"plugins":[{{"manifest":{manifest},"version":"1.0.0"}}],"rules":{{"phrases/avoid":{{"options":
  {options}
}}}}}}"#
        );
        let error = option_failure(name, &source);
        assert!(
            error.contains(&format!(
                "{name}:2:3: phrases/avoid: invalid options: {reason}"
            )),
            "{error}"
        );
        let underline = "^".repeat(options.len());
        assert!(
            error.contains(&format!("\n  {options}\n  {underline}\n")),
            "{error}"
        );
    }
}

#[test]
fn option_schema_marks_worker_values() {
    let config = serde_json::json!({
        "plugins": [{"manifest": workspace_root().join("examples/plugins/phrases.json"), "version": "1.0.0"}],
        "rules": {"phrases/avoid":{"options":{"phrase":false}}}
    });
    let error = option_failure(
        "worker.json",
        &serde_json::to_string_pretty(&config).unwrap(),
    );
    assert!(
        error.contains("worker.json:")
            && error.contains("phrases/avoid: invalid options at /phrase:"),
        "{error}"
    );
    assert!(error.contains("false\n                  ^^^^^"), "{error}");
}

#[test]
fn option_schema_marks_rule_when_options_are_absent() {
    let error = option_failure(
        "missing.json5",
        "{rules: {'omnicaliber/max-lines':\r  {enabled:true}}}",
    );
    assert!(
        error.contains(
            "missing.json5:2:3: omnicaliber/max-lines: options: \"max\" is a required property"
        ),
        "{error}"
    );
    assert!(
        error.contains("\n  {enabled:true}}}\n  ^^^^^^^^^^^^^^\n"),
        "{error}"
    );
}

#[test]
fn option_schema_marks_new_rule_inheriting_no_options() {
    let source = format!(
        "{}{{rules: {{}}, overrides: [{{files: ['*.txt'], rules: {{'omnicaliber/max-lines':\n  {{options:null}}}}}}]}}",
        "/* comment */ ".repeat(10_000)
    );
    let error = option_failure("inherited.json5", &source);
    assert!(error.contains("overrides[0]: ") && error.contains("inherited.json5:2:3: omnicaliber/max-lines: options: \"max\" is a required property"), "{error}");
    assert!(
        error.contains("\n  {options:null}}}]}\n  ^^^^^^^^^^^^^^\n"),
        "{error}"
    );
}

#[test]
fn option_schema_keeps_error_when_source_is_unavailable_or_changed() {
    use omnicaliber_core::config::Config;
    let source = r#"{"rules":{"omnicaliber/max-lines":{"options":{"max":1}}}}"#;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    std::fs::write(&path, source).unwrap();
    for mut config in [
        Config::read(&path).unwrap(),
        serde_json::from_str(source).unwrap(),
    ] {
        config
            .rules
            .get_mut("omnicaliber/max-lines")
            .unwrap()
            .options
            .as_mut()
            .unwrap()["max"] = serde_json::json!("bad");
        let error = config
            .compile(common::opt_in_registry(), dir.path())
            .err()
            .unwrap();
        assert!(
            error.contains("omnicaliber/max-lines: options/max:"),
            "{error}"
        );
        assert!(
            !error.contains("settings.json") && !error.contains('^'),
            "{error}"
        );
    }
}

#[test]
fn option_schema_preserves_json_string_separators() {
    let error = option_failure(
        "literal.json",
        "{\"rules\":{\"omnicaliber/max-lines\":{\"options\":{\"max\":\n  \"a\u{2028}b\u{2029}c\"}}}}",
    );
    assert!(
        error.contains("literal.json:2:3: omnicaliber/max-lines: options/max:"),
        "{error}"
    );
    assert!(
        error.contains("\n  \"a\\u{2028}b\\u{2029}c\"}}}}\n  ^^^^^^^^^^^^^^^^^^^^^\n"),
        "{error}"
    );
}

#[test]
fn json_indexes_visible_findings_among_clean_artifacts() {
    let dir = tempfile::tempdir().unwrap();
    for i in 0..100 {
        std::fs::write(dir.path().join(format!("{i:02}.md")), "Clean.").unwrap();
    }
    std::fs::write(dir.path().join("last.md"), "A — B").unwrap();
    std::fs::write(
        dir.path().join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/no-em-dash":{"severity":"warning"}}}"#,
    )
    .unwrap();
    for level in ["warning", "error"] {
        let output = run_with_input(
            tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
                .current_dir(dir.path())
                .args([
                    "check",
                    "--no-env-file",
                    "--output-format",
                    "json",
                    "--min-severity",
                    level,
                    ".",
                ]),
            b"",
        );
        assert!(output.status.success(), "{output:?}");
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let indices = report["finding_artifacts"].as_array().unwrap();
        assert!(report["artifacts"].as_array().unwrap().len() >= 101);
        if level == "error" {
            assert_eq!(report["finding_artifacts"], serde_json::json!([]));
        } else {
            assert_eq!(indices.len(), 1);
            let index = usize::try_from(indices[0].as_u64().unwrap()).unwrap();
            let file = &report["artifacts"][index];
            assert_eq!(file["path"], "last.md");
            assert_eq!(file["findings"][0]["severity"], "warning");
        }
    }
}

#[test]
fn rule_cycle_examples_keep_case_inputs_separate_and_preview_configured_matches() {
    let root = workspace_root().join("examples/rule-cycle");
    let full = command_output(&root, &["test", "suite.json"], 0);
    let full = String::from_utf8(full.stdout).unwrap();
    assert_eq!(full.lines().count(), 2);
    for name in ["runtime wording", "inline wording"] {
        let one = command_output(&root, &["test", "suite.json", "--case", name], 0);
        let line = format!("PASS {name} (post.md)");
        assert_eq!(String::from_utf8(one.stdout).unwrap().trim(), line);
        assert!(full.lines().any(|result| result == line));
    }
    let none = command_output(&root, &["test", "suite.json", "--case", "wording"], 2);
    assert_eq!(none.stdout, b"");
    assert!(
        String::from_utf8(none.stderr)
            .unwrap()
            .contains("no case named")
    );

    let output = command_output(
        &root,
        &[
            "reference",
            "preview",
            "--config",
            "policy.json",
            "sample.md",
        ],
        0,
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let matches = report["matches"].as_array().unwrap();
    assert_eq!(matches.len(), 3);
    assert_eq!(matches[0]["spelling"], "`.env`");
    assert_eq!(matches[0]["line"], 3);
    assert_eq!(matches[0]["column"], 6);
    assert_eq!(matches[1]["resolution"]["target"]["path"], "sample.md");
    assert_eq!(matches[2]["id"], "posts/${slug}.md");
    assert_eq!(matches[2]["resolution"]["kind"], "missing");
    assert_eq!(report["errors"], serde_json::json!([]));
    command_output(
        &root,
        &[
            "reference",
            "preview",
            "--config",
            "policy.json",
            "absent.md",
        ],
        2,
    );
}

#[test]
fn policy_list_validates_the_whole_suite_without_loading_inputs() {
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let case = json!({"name":"Title case","fixture":"missing.txt","path":"post.md",
        "expect":[{"rule":"omnicaliber/no-em-dash","lines":[]}]});
    let mut second = case.clone();
    second["name"] = json!("title case");
    let write = |other: &serde_json::Value| {
        std::fs::write(
            root.join("suite.json"),
            json!({
                "config":"missing.json","cases":[case,other]
            })
            .to_string(),
        )
        .unwrap();
    };
    write(&second);
    let list = ["test", "--list", "suite.json"];
    assert_eq!(
        command_output(root, &list, 0).stdout,
        b"Title case\ntitle case\n"
    );
    command_output(
        root,
        &["test", "--list", "suite.json", "--case", "Title case"],
        2,
    );
    second["expect"] = json!([]);
    for (bad, message) in [
        (&case, "unique case name"),
        (&second, "at least one assertion"),
    ] {
        write(bad);
        let result = command_output(root, &list, 2);
        assert_eq!(result.stdout, b"");
        let diagnostic = String::from_utf8_lossy(&result.stderr);
        assert!(
            diagnostic.contains("suite.json") && diagnostic.contains(message),
            "{result:?}"
        );
    }
}

#[test]
fn policy_list_rejects_names_that_would_print_as_another_case() {
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let case = |name: &str| {
        json!({"name":name,"text":"hello","path":"post.md",
        "expect":[{"rule":"omnicaliber/no-em-dash","lines":[]}]})
    };
    let suite = json!({"config":"missing.json","cases":[case(r"A\nB"),case("A\nB")]});
    std::fs::write(dir.path().join("suite.json"), suite.to_string()).unwrap();
    for args in [
        vec!["test", "--list", "suite.json"],
        vec!["test", "suite.json", "--case", r"A\nB"],
    ] {
        let result = command_output(dir.path(), &args, 2);
        assert_eq!(result.stdout, b"");
        assert!(
            String::from_utf8_lossy(&result.stderr).contains("cases[1]: case names cannot contain"),
            "{result:?}"
        );
    }
}

#[test]
fn policy_fixture_reads_only_selected_inputs_and_preserves_the_checkout() {
    use serde_json::json;
    use std::fs;
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    fs::create_dir(root.join("cases")).unwrap();
    fs::write(root.join("real.md"), "original").unwrap();
    fs::write(
        root.join("policy.json"),
        r#"{"rules":{},"overrides":[{"files":["real.md"],"rules":{"omnicaliber/no-em-dash":{}}}]}"#,
    )
    .unwrap();
    let case = json!({"name":"selected","fixture":"input.txt","path":"real.md",
        "expect":[{"rule":"omnicaliber/no-em-dash","lines":[2]}]});
    let mut sibling = case.clone();
    sibling["name"] = json!("other");
    sibling["fixture"] = json!("missing.txt");
    let write = |first: &serde_json::Value| {
        fs::write(
            root.join("cases/suite.json"),
            json!({"config":"../policy.json","cases":[first,sibling]}).to_string(),
        )
        .unwrap();
    };
    write(&case);
    let input = root.join("cases/input.txt");
    fs::write(&input, "first\nsecond—line").unwrap();
    let focused = ["test", "cases/suite.json", "--case", "selected"];
    command_output(root, &focused, 0);
    let full = command_output(root, &["test", "cases/suite.json"], 2);
    assert!(
        String::from_utf8(full.stdout)
            .unwrap()
            .contains("PASS selected")
    );
    assert!(
        String::from_utf8(full.stderr)
            .unwrap()
            .contains("missing.txt")
    );
    assert_eq!(
        fs::read_to_string(root.join("real.md")).unwrap(),
        "original"
    );
    fs::write(&input, [0xff]).unwrap();
    let bad = command_output(root, &focused, 2);
    assert!(String::from_utf8(bad.stderr).unwrap().contains("input.txt"));
    fs::write(&input, "first\nsecond—line").unwrap();
    for invalid in [
        json!({"text":"extra"}),
        json!({"fixture":"../real.md"}),
        json!({"fixture":null}),
    ] {
        let mut changed = case.clone();
        changed
            .as_object_mut()
            .unwrap()
            .extend(invalid.as_object().unwrap().clone());
        write(&changed);
        command_output(root, &focused, 2);
    }
}

#[test]
fn reference_preview_requires_an_action_and_explains_its_limits() {
    let root = workspace_root().join("examples/rule-cycle");
    for args in [
        &["--help"][..],
        &["reference", "--help"],
        &["reference", "preview", "--help"],
    ] {
        let help = String::from_utf8(command_output(&root, args, 0).stdout).unwrap();
        assert!(help.contains("without validating targets"), "{help}");
    }
    for args in [
        &["preview-references", "sample.md", "--config", "policy.json"][..],
        &["reference", "sample.md", "--config", "policy.json"],
        &["reference", "preview"],
        &["reference", "preview", "sample.md", "sample.md"],
    ] {
        command_output(&root, args, 2);
    }
}

#[test]
fn reference_preview_respects_sandbox_only_policy() {
    let host = tempfile::tempdir().unwrap();
    let policy = host.path().join("policy.json");
    std::fs::write(
        &policy,
        serde_json::json!({
            "repository": "example/notes",
            "workflow": "example/notes/.github/workflows/release.yml",
            "cache": host.path().join("cache"),
            "sandbox_only": true,
        })
        .to_string(),
    )
    .unwrap();
    let output = run_with_input(
        tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(workspace_root())
            .env("OMNICALIBER_PLUGIN_POLICY", policy)
            .args(["reference", "preview", "guide.md"]),
        b"",
    );
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("sandbox-only policy"));
}

#[test]
fn preview_distinguishes_no_matches_from_an_incomplete_resolution() {
    use std::fs;
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    fs::write(
        root.join("project.json"),
        serde_json::json!({
            "projects":[{"name":"p","root":".","revision":"work"}],
            "reference_types":[{"name":"path","paths_from":"project",
                "references":r"(?P<project>\w+):(?P<id>\w+\.md)"}]
        })
        .to_string(),
    )
    .unwrap();
    let preview = |text: &str, status| {
        fs::write(root.join("guide.md"), text).unwrap();
        let output = command_output(
            root,
            &[
                "reference",
                "preview",
                "--project",
                "project.json",
                "guide.md",
            ],
            status,
        );
        let notice = String::from_utf8_lossy(&output.stderr);
        assert!(notice.contains("using the default rules"), "{notice}");
        assert!(notice.contains("omnicaliber.json5"), "{notice}");
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    let empty = preview("guide.md", 0);
    assert_eq!(empty["matches"], serde_json::json!([]));
    let partial = preview("p:guide.md other:target.md", 2);
    assert_eq!(partial["matches"][0]["resolution"]["kind"], "resolved");
    assert_eq!(partial["matches"][1]["resolution"]["kind"], "unavailable");
    assert_ne!(partial["errors"], serde_json::json!([]));
}

#[test]
fn reference_preview_discovers_config_and_prefers_explicit_project() {
    use std::fs;
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let examples = workspace_root().join("examples/rule-cycle");
    for file in ["project.json", "sample.md"] {
        fs::copy(examples.join(file), root.join(file)).unwrap();
    }
    let config = root.join("omnicaliber.json");
    fs::write(&config, r#"{"project":"project.json","rules":{}}"#).unwrap();
    let discovered = command_output(root, &["reference", "preview", "sample.md"], 0);
    fs::write(&config, r#"{"project":"missing.json","rules":{}}"#).unwrap();
    command_output(root, &["reference", "preview", "sample.md"], 2);
    let explicit = command_output(
        root,
        &[
            "reference",
            "preview",
            "sample.md",
            "--project",
            "project.json",
        ],
        0,
    );
    assert_eq!(explicit.stdout, discovered.stdout);
}

#[test]
fn project_policy_isolates_local_links() {
    use serde_json::json;
    use std::fs;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let id = "omnicaliber/references-exist";
    let config = json!({"project":"project.json","rules":{(id):{}}});
    fs::write(root.join("omnicaliber.json"), config.to_string()).unwrap();
    let project = json!({"projects":[{
        "name":"docs","root":".","revision":"local","heading_anchors":"gfm","gitignore":true
    }]});
    fs::write(root.join("project.json"), project.to_string()).unwrap();
    let run = |case: serde_json::Value, status| {
        let suite = json!({"config":"omnicaliber.json","cases":[case]});
        fs::write(root.join("suite.json"), suite.to_string()).unwrap();
        command_output(root, &["test", "suite.json"], status)
    };
    let link = "See [documentation](disk.md)";
    let mut case = json!({
        "name":"missing link target","check":["a.md"],"rules":[id],
        "files":[{"path":"a.md","text":link}],
        "expect":[{"rule":id,"lines":[1]}]
    });
    let target = root.join("disk.md");
    run(case.clone(), 0);
    fs::write(&target, "# Checkout").unwrap();
    run(case.clone(), 0);

    let mut single = case.clone();
    single.as_object_mut().unwrap().remove("files");
    single.as_object_mut().unwrap().remove("check");
    single["path"] = json!("a.md");
    single["text"] = json!(link);
    single["expect"][0]["lines"] = json!([]);
    run(single, 0);
    fs::write(root.join("a.md"), link).unwrap();
    command_output(root, &["check", "a.md"], 0);
    fs::remove_file(&target).unwrap();
    command_output(root, &["check", "a.md"], 1);

    case["files"]
        .as_array_mut()
        .unwrap()
        .push(json!({"path":"disk.md","fixture":"peer.md"}));
    case["expect"][0]["lines"] = json!([]);
    fs::write(root.join("peer.md"), "# Fixture").unwrap();
    run(case.clone(), 0);
    fs::write(&target, "# Checkout").unwrap();
    case["files"][0]["text"] = json!("[yes](disk.md#fixture)\n\n[no](disk.md#checkout)");
    case["expect"][0]["lines"] = json!([3]);
    run(case.clone(), 0);
    fs::write(root.join(".gitignore"), "disk.md").unwrap();
    #[cfg(unix)]
    {
        fs::remove_file(root.join("a.md")).unwrap();
        std::os::unix::fs::symlink("disk.md", root.join("a.md")).unwrap();
    }
    run(case.clone(), 0);
    fs::write(root.join("peer.md"), "# Checkout").unwrap();
    case["expect"][0]["lines"] = json!([1]);
    run(case.clone(), 0);
    fs::write(root.join("peer.md"), [0xff]).unwrap();
    let error = String::from_utf8(run(case, 2).stderr).unwrap();
    assert!(
        error.contains("disk.md") && error.contains("peer.md"),
        "{error}"
    );
}

#[test]
fn project_policy_isolates_name_sets() {
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let id = "omnicaliber/name-sets";
    let policy = json!({"overrides":[{"files":["README.md"],"rules":{(id):{
        "severity":"error","options":{"comparisons":[{"relation":"equal",
        "left":{"file":"README.md","select":{"pattern":"(APP_[A-Z]+)"}},
        "right":{"file":"config.ts","select":{"pattern":"(APP_[A-Z]+)"}}}]}
    }}}]});
    std::fs::write(root.join("omnicaliber.json"), policy.to_string()).unwrap();
    let run = |files: serde_json::Value, status| {
        let suite = json!({"config":"omnicaliber.json","cases":[{
            "name":"settings","check":["README.md"],"files":files,"rules":[id],
            "expect":[{"rule":id,"lines":[]}]
        }]});
        std::fs::write(root.join("cases.json"), suite.to_string()).unwrap();
        let output = command_output(root, &["test", "cases.json"], status);
        String::from_utf8(output.stderr).unwrap()
    };
    let readme = json!({"path":"README.md","text":"APP_PORT"});
    let files = json!([readme,{"path":"config.ts","fixture":"peer.txt"}]);
    std::fs::write(root.join("peer.txt"), "APP_PORT").unwrap();
    for name in ["APP_PORT", "APP_HOST"] {
        std::fs::write(root.join("config.ts"), name).unwrap();
        run(files.clone(), 0);
        let error = run(json!([readme]), 2);
        assert!(error.contains("missing fixture for config.ts"), "{error}");
    }
    std::fs::remove_file(root.join("config.ts")).unwrap();
    run(files.clone(), 0);
    std::fs::create_dir(root.join("child")).unwrap();
    command_output(&root.join("child"), &["test", "../cases.json"], 0);
    std::fs::write(root.join("peer.txt"), "APP_PORT APP_HOST").unwrap();
    let error = run(files, 1);
    assert!(
        error.contains("APP_HOST") && error.contains("config.ts:1") && error.contains("README.md"),
        "{error}"
    );
    assert!(run(json!([readme, readme]), 2).contains("duplicate fixture"));
}

#[test]
fn project_policy_sentence_filters() {
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let id = "omnicaliber/unslop-decision-model";
    let policy = json!({
        "decisions":{"endpoint":"http://127.0.0.1:1/decisions","model":"typesafe/jev-latest"},
        "rules":{(id):{"options":{"detectors":{"puffery":{"candidate_contains":["zzzz"]}}}}}
    });
    let source = "A pivotal, revolutionary release.";
    std::fs::write(root.join("omnicaliber.json"), policy.to_string()).unwrap();
    std::fs::write(root.join("a.md"), source).unwrap();
    let run = |args: &[&str], status| {
        let mut cmd = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        cmd.current_dir(root)
            .args(args)
            .env("OPENROUTER_API_KEY", "mock");
        let output = run_with_input(&mut cmd, b"");
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        String::from_utf8(output.stderr).unwrap()
    };
    run(&["check", "a.md"], 0);
    let test = |text: &str, expectation, status| {
        let suite = json!({"config":"omnicaliber.json","cases":[{
            "name":"filtered","path":"a.md","text":text,"expect":[expectation]
        }]});
        std::fs::write(root.join("cases.json"), suite.to_string()).unwrap();
        run(&["test", "cases.json"], status)
    };
    let error = test(source, json!({"rule":id,"lines":[]}), 1);
    assert!(
        error.contains("1 excluded")
            && error.contains("candidate_contains")
            && error.contains("filtered: true"),
        "{error}"
    );
    test(source, json!({"rule":id,"filtered":true}), 0);
    test("`code only`", json!({"rule":id,"filtered":true}), 1);
    test("`code only`", json!({"rule":id,"lines":[]}), 1);
    test(source, json!({"rule":id,"filtered":true,"lines":[]}), 2);
    test(source, json!({"rule":id,"filtered":false}), 2);
    let mut strict = policy;
    strict["rules"][id]["options"]["detectors"]["puffery"]["require_match"] = json!(true);
    std::fs::write(root.join("omnicaliber.json"), strict.to_string()).unwrap();
    let error = run(&["check", "--rule-coverage", "a.md"], 2);
    assert!(
        error.contains("detectors.puffery: require_match")
            && error.contains("0 selected, 1 excluded"),
        "{error}"
    );
}

async fn assert_trial_plan(root: &std::path::Path, suite: &serde_json::Value) {
    use tokio::time::{Duration, timeout};
    let preview = |extra: &[&str], status| {
        let mut cmd = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        cmd.current_dir(root)
            .args([
                "test",
                "cases.json",
                "--plan",
                "--budget",
                "budget.json",
                "--fresh-trials",
                "3",
            ])
            .args(extra)
            .env_remove("OPENROUTER_API_KEY")
            .kill_on_drop(true);
        async move {
            let output = timeout(Duration::from_secs(20), cmd.output())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(output.status.code(), Some(status), "{output:?}");
            let plan: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
            (plan, String::from_utf8(output.stderr).unwrap())
        }
    };
    let (plan, _) = preview(&[], 0).await;
    assert_eq!(plan["summary"]["estimated_requests"], 0);
    std::fs::write(root.join("cases.json"), suite.to_string()).unwrap();
    let (plan, err) = preview(&[], 0).await;
    assert_eq!(plan["estimated_usd"], 6.0);
    assert_eq!(plan["summary"]["overage_usd"], 2.0);
    assert_eq!(plan["summary"]["over_budget"], true);
    assert!(plan["budget_skipped"].is_null());
    assert!(err.contains("warning: $2 over budget"), "{err}");
    assert_eq!(plan["rounds"].as_array().unwrap().len(), 3);
    for row in plan["rounds"].as_array().unwrap() {
        assert_eq!(row["requests"], 2);
        assert_eq!(row["estimated_usd"], 2.0);
    }
    let (focused, _) = preview(&["--case", "violation"], 0).await;
    assert_eq!(focused["summary"]["headroom_usd"], 1.0);
    for (full, args, names) in [
        (
            plan,
            vec!["--summary"],
            serde_json::json!(["allowed", "violation"]),
        ),
        (
            focused,
            vec!["--case", "violation", "--summary"],
            serde_json::json!(["violation"]),
        ),
    ] {
        let (short, _) = preview(&args, 0).await;
        assert_eq!(short["cases"], names);
        for field in ["cases", "rounds", "summary", "conditional_stages"] {
            assert_eq!(short[field], full[field]);
        }
        assert!(short.get("entries").is_none());
    }
    let mut broken = suite.clone();
    let case = broken["cases"][1].as_object_mut().unwrap();
    case.remove("text");
    case.insert("fixture".into(), "missing.md".into());
    std::fs::write(root.join("cases.json"), broken.to_string()).unwrap();
    let (short, error) = preview(&["--summary"], 2).await;
    assert!(error.contains("missing.md"), "{error}");
    assert_eq!(short["summary"]["partial"], true);
    assert_eq!(short["summary"]["priced_requests"], 3);
    assert!(short["summary"]["estimated_usd"].is_null());
    assert!(short["summary"]["headroom_usd"].is_null());
    assert_eq!(short["rounds"][0]["partial"], true);
    std::fs::write(root.join("cases.json"), suite.to_string()).unwrap();
}

#[tokio::test]
async fn project_policy_fresh_trials() {
    use serde_json::json;
    use tokio::time::{Duration, timeout};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/decisions", listener.local_addr().unwrap());
    let id = "omnicaliber/ubiquitous-language-decision-model";
    let policy = json!({"decisions":{"endpoint":endpoint,"model":"typesafe/jev-latest"},
        "rules":{"omnicaliber/no-em-dash":{},(id):{"options":{"language":{"glossary":"Call the app Orbit.","threshold":0.8,"candidate_contains":["Orbit"]}}}}});
    let budget = json!({"source":"mock","budget_usd":4,"models":{"typesafe/jev-latest":{
        "per_request":1,"input_per_million":0,"output_per_million":0,"bytes_per_token":4,"output_tokens":0}}});
    let suite = json!({"config":"omnicaliber.json","cases":[
        {"name":"allowed","path":"a.md","text":"Use Orbit.","expect":[{"rule":id,"lines":[],"score_threshold":0.8},{"rule":"omnicaliber/no-em-dash","lines":[]}]},
        {"name":"violation","path":"a.md","text":"Use Orbits.","expect":[{"rule":id,"lines":[1]}]}
    ]});
    let focused = json!({"config":"omnicaliber.json","cases":[{
        "name":"dash","path":"a.md","text":"Use Orbit.","rules":["omnicaliber/no-em-dash"],
        "expect":[{"rule":"omnicaliber/no-em-dash","lines":[]}]
    }]});
    for (file, data) in [
        ("cases.json", focused),
        ("omnicaliber.json", policy),
        ("budget.json", budget),
    ] {
        std::fs::write(root.join(file), data.to_string()).unwrap();
    }
    let run = |args: &[&str]| {
        let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        command
            .current_dir(root)
            .args(["test", "cases.json", "--budget", "budget.json"])
            .args(args)
            .env("OPENROUTER_API_KEY", "mock")
            .kill_on_drop(true);
        async move {
            let result = timeout(Duration::from_secs(20), command.output())
                .await
                .unwrap()
                .unwrap();
            let output = format!(
                "{}{}",
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            );
            (result.status.code(), output)
        }
    };
    let (status, out) = run(&[]).await;
    assert_eq!(status, Some(0), "{out}");
    assert_trial_plan(root, &suite).await;
    assert!(
        timeout(Duration::from_millis(100), listener.accept())
            .await
            .is_err()
    );
    let server = tokio::spawn(serve_trial_scores(listener));
    for hits in [0, 1] {
        let (status, out) = run(&["--case", "allowed", "--ledger-json"]).await;
        assert_eq!(status, Some(0), "{out}");
        assert!(
            out.contains(&format!(r#""cached_decisions": {hits}"#)),
            "{out}"
        );
    }
    let (status, out) = run(&["--fresh-trials", "3"]).await;
    assert_eq!(status, Some(2), "{out}");
    for evidence in [
        "expected=clean correct=1 judged=2 false_positives=1",
        "fresh_decisions=0 failures=0 abstentions=3 budget_skips=0",
        "judged=1 false_positives=0 missed_violations=1",
        "fresh_decisions=1 failures=1 abstentions=0 budget_skips=1",
        "n=2 min=0.7 max=0.8 threshold=0.8 at_or_above=1 crosses=true",
        "4 requests, 2 skipped by budget, cost $4 estimated (4 unknown charges)",
    ] {
        assert!(out.contains(evidence), "{evidence}: {out}");
    }
    assert!(!out.contains("accounted_usd"));
    assert_trial_json(root, id).await;
    timeout(Duration::from_secs(2), server)
        .await
        .unwrap()
        .unwrap();
    let (status, out) = run(&["--case", "allowed"]).await;
    assert_eq!(status, Some(0), "{out}");

    write_filter_cases(root, id);
    let (status, out) = run(&["--case", "clean", "--fresh-trials", "1"]).await;
    assert_eq!(status, Some(1), "{out}");
    assert!(
        out.contains("abstentions=1") && out.contains("1 excluded"),
        "{out}"
    );
    let (status, out) = run(&["--case", "filter", "--fresh-trials", "1"]).await;
    assert_eq!(status, Some(0), "{out}");
    assert!(!out.contains("TRIALS "), "{out}");
    let (status, out) = run(&["--case", "selected"]).await;
    assert_eq!(status, Some(1), "{out}");
}

#[tokio::test]
async fn project_policy_fresh_trials_keep_valid_batch_scores() {
    use serde_json::json;
    use tokio::{
        io::AsyncWriteExt,
        time::{Duration, timeout},
    };
    let root = tempfile::tempdir().unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/decisions", listener.local_addr().unwrap());
    let id = "omnicaliber/ubiquitous-language-decision-model";
    let policy = json!({"decisions":{"endpoint":endpoint,"model":"typesafe/jev-latest"},
        "rules":{(id):{"options":{"language":{"glossary":"Call the app Orbit.","threshold":0.8,"batch_size":2}}}}});
    let budget = json!({"source":"mock","budget_usd":1,"models":{"typesafe/jev-latest":{
        "per_request":1,"input_per_million":0,"output_per_million":0,"bytes_per_token":4,"output_tokens":0}}});
    let suite = json!({"config":"omnicaliber.json","cases":[
        {"name":"partial","path":"a.md","text":"Use Orbits. Use Orbit.","expect":[{"rule":id,"lines":[1]}]}
    ]});
    for (file, data) in [
        ("cases.json", suite),
        ("omnicaliber.json", policy),
        ("budget.json", budget),
    ] {
        std::fs::write(root.path().join(file), data.to_string()).unwrap();
    }
    let server = tokio::spawn(async move {
        let mut stream = decision_request(&listener).await;
        let body = json!({"answers":{
            "terminology_0":{"type":"noul","noul":0.95},
            "terminology_1":{"type":"noul","noul":"bad"}
        }})
        .to_string();
        stream
            .write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            )
            .await
            .unwrap();
    });
    let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
    command
        .current_dir(root.path())
        .args([
            "test",
            "cases.json",
            "--budget",
            "budget.json",
            "--fresh-trials",
            "1",
            "--trial-json",
        ])
        .env("OPENROUTER_API_KEY", "mock")
        .kill_on_drop(true);
    let output = timeout(Duration::from_secs(20), command.output())
        .await
        .unwrap()
        .unwrap();
    timeout(Duration::from_secs(2), server)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let rows: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout).unwrap();
    let row = &rows[0];
    assert_eq!(row["fresh_decisions"], 1);
    assert_eq!(row["outcome"], "failed");
    let decision = &row["decisions"][0];
    assert!(decision["target"].is_null());
    assert_eq!(
        decision["targets"],
        json!({
            "terminology_0":{"start":0,"end":11},"terminology_1":{"start":12,"end":22}
        })
    );
    assert_eq!(decision["answers"], json!([["terminology_0", 0.95]]));
}

async fn serve_trial_scores(listener: tokio::net::TcpListener) {
    use serde_json::json;
    use tokio::io::AsyncWriteExt;
    for score in [0.1, 0.8, 0.2, 0.7, -1.0, 0.8, 0.2, 0.7, -1.0] {
        let mut stream = decision_request(&listener).await;
        let body = json!({"answers":{"terminology":{"type":"noul","noul":score}}}).to_string();
        let status = if score < 0.0 {
            "400 Bad Request"
        } else {
            "200 OK"
        };
        stream
            .write_all(
                format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            )
            .await
            .unwrap();
    }
}

fn write_filter_cases(root: &std::path::Path, id: &str) {
    use serde_json::json;
    let filtered = json!({"config":"omnicaliber.json","cases":[
        {"name":"clean","path":"a.md","text":"Open the app.","rules":[id],"expect":[{"rule":id,"lines":[]}]},
        {"name":"filter","path":"a.md","text":"Open the app.","expect":[{"rule":id,"filtered":true}]},
        {"name":"selected","path":"a.md","text":"Use Orbit.","expect":[{"rule":id,"filtered":true}]}
    ]});
    std::fs::write(root.join("cases.json"), filtered.to_string()).unwrap();
}

async fn assert_trial_json(root: &std::path::Path, id: &str) {
    use tokio::time::{Duration, timeout};
    let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
    command
        .current_dir(root)
        .args([
            "test",
            "cases.json",
            "--budget",
            "budget.json",
            "--fresh-trials",
            "3",
            "--trial-json",
            "--ledger-json",
        ])
        .env("OPENROUTER_API_KEY", "mock")
        .kill_on_drop(true);
    let output = timeout(Duration::from_secs(20), command.output())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let ledger: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(ledger["budget_skipped"], 2);
    assert_eq!(ledger["accounted_usd"], 4.0);
    assert_eq!(ledger["unknown_charges"], 4);
    assert!(ledger["reported_usd"].is_null());
    let rows = ledger["trials"].as_array().unwrap();
    assert_eq!(rows.len(), 9);
    let row = |name: &str, round: u8, rule: &str| {
        rows.iter()
            .find(|r| r["case"] == name && r["round"] == round && r["rule"] == rule)
            .unwrap()
    };
    assert_eq!(row("allowed", 1, id)["outcome"], "violation");
    assert_eq!(row("allowed", 1, id)["expected"], "clean");
    assert_eq!(
        row("allowed", 2, id)["scores"]["terminology"],
        serde_json::json!([0.7])
    );
    assert_eq!(
        row("allowed", 2, "omnicaliber/no-em-dash")["outcome"],
        "abstained"
    );
    let decision = &row("allowed", 2, id)["decisions"][0];
    assert_eq!(
        decision["target"],
        serde_json::json!({"start":0,"end":10,"words":2})
    );
    assert_eq!(
        decision["answers"],
        serde_json::json!([["terminology", 0.7]])
    );
    assert!(decision["request_id"].is_u64());
    assert_eq!(row("violation", 1, id)["outcome"], "clean");
    assert_eq!(row("violation", 2, id)["outcome"], "failed");
    assert_eq!(row("violation", 3, id)["outcome"], "budget_skipped");
    assert!(!String::from_utf8_lossy(&output.stderr).contains("accounted_usd"));
}

#[test]
fn project_policy_requires_bounded_consent() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for args in [
        vec!["test", "cases.json", "--trial-json"],
        vec!["test", "cases.json", "--fresh-trials", "3"],
        vec![
            "test",
            "cases.json",
            "--budget",
            "budget.json",
            "--fresh-trials",
            "0",
        ],
        vec![
            "test",
            "cases.json",
            "--budget",
            "budget.json",
            "--fresh-trials",
            "101",
        ],
        vec![
            "test",
            "cases.json",
            "--budget",
            "budget.json",
            "--fresh-trials",
            "1",
            "--list",
        ],
    ] {
        let result = command_output(root, &args, 2);
        assert!(
            String::from_utf8_lossy(&result.stderr).contains("--fresh-trials"),
            "{result:?}"
        );
    }
    std::fs::write(root.join("cases.json"),r#"{"config":"missing.json","cases":[{"name":"check","path":"a.md","text":"ok","expect":[{"rule":"omnicaliber/no-em-dash","lines":[]}]}]}"#).unwrap();
    std::fs::write(root.join("prices.json"),r#"{"source":"mock","models":{"model":{"per_request":1,"input_per_million":0,"output_per_million":0,"bytes_per_token":4,"output_tokens":0}}}"#).unwrap();
    let result = command_output(
        root,
        &[
            "test",
            "cases.json",
            "--fresh-trials",
            "1",
            "--budget",
            "prices.json",
        ],
        2,
    );
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("budget_usd"),
        "{result:?}"
    );
}

#[test]
fn glossary_minimum_reports_one_failure_across_files() {
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let id = "omnicaliber/ubiquitous-language-decision-model";
    let policy = json!({"decisions":{"endpoint":"http://127.0.0.1:1/decisions","model":"typesafe/jev-latest"},
        "rules":{(id):{"options":{"language":{"glossary":"Use Orbit.","threshold":0.9,"candidate_contains":["Orbit"],"require_match":true}}}}});
    std::fs::write(root.join("omnicaliber.json"), policy.to_string()).unwrap();
    for path in ["a.md", "b.md"] {
        std::fs::write(root.join(path), "Nothing here.").unwrap();
    }
    let mut cmd = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
    cmd.current_dir(root)
        .args(["check", "--no-env-file", "--rule-coverage", "a.md", "b.md"])
        .env("OPENROUTER_API_KEY", "mock");
    let empty = run_with_input(&mut cmd, b"");
    assert_eq!(empty.status.code(), Some(2), "{empty:?}");
    let log = String::from_utf8_lossy(&empty.stderr);
    assert_eq!(
        log.matches("require_match selected 0 sentences").count(),
        1,
        "{log}"
    );
    assert!(
        log.contains("Across the run") && log.contains("0 selected, 2 excluded"),
        "{log}"
    );
}

#[tokio::test]
async fn sentence_selection_counts_precede_cache_and_budget_admission() {
    use serde_json::json;
    use tokio::io::AsyncWriteExt;
    use tokio::time::{Duration, timeout};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/decisions", listener.local_addr().unwrap());
    let id = "omnicaliber/ubiquitous-language-decision-model";
    let configure = |required| {
        let policy = json!({"decisions":{"endpoint":endpoint,"model":"typesafe/jev-latest"},
            "rules":{(id):{"options":{"language":{"glossary":"Call the app Orbit.","threshold":0.8,"candidate_contains":["Orbit"],"require_match":required}}}}});
        std::fs::write(root.join("omnicaliber.json"), policy.to_string()).unwrap();
    };
    let budget = json!({"source":"mock","budget_usd":0,"models":{"typesafe/jev-latest":{
        "per_request":1,"input_per_million":0,"output_per_million":0,"bytes_per_token":4,"output_tokens":0}}});
    std::fs::write(root.join("budget.json"), budget.to_string()).unwrap();
    std::fs::write(root.join("a.md"), "Nothing here.").unwrap();
    std::fs::write(root.join("b.md"), "Use Orbit.").unwrap();
    let run = |args: &[&str], status| {
        let mut cmd = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        cmd.current_dir(root)
            .args([
                "check",
                "--no-env-file",
                "--cache-dir",
                "cache",
                "--cache-namespace",
                "test",
                "--rule",
                id,
            ])
            .args(args)
            .env("OPENROUTER_API_KEY", "mock")
            .kill_on_drop(true);
        async move {
            let out = timeout(Duration::from_secs(15), cmd.output())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(out.status.code(), Some(status), "{out:?}");
            out
        }
    };
    let json_args = ["--rule-coverage", "--output-format", "json", "a.md"];
    configure(false);
    let out = run(&json_args, 0).await;
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let row = &report["rule_coverage"][id];
    assert_eq!(row["status"], "empty", "{report}");
    assert_eq!(row["target_selections"][0]["excluded"], 1);
    configure(true);
    let out = run(&["--rule-coverage", "a.md"], 2).await;
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("0 selected, 1 excluded"),
        "{out:?}"
    );
    let plan_args = ["--plan", "--budget", "budget.json", "a.md"];
    let out = run(&plan_args, 2).await;
    let compact = run(&[&plan_args[..], &["--summary"]].concat(), 2).await;
    assert_partial_plan(&out.stdout, &compact.stdout);
    let out = run(
        &[&json_args[..], &["b.md", "--budget", "budget.json"]].concat(),
        2,
    )
    .await;
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let row = &report["rule_coverage"][id];
    assert_eq!(row["status"], "incomplete");
    assert_eq!(row["target_selections"][0]["selected"], 1);
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("budget"),
        "{out:?}"
    );
    let server = tokio::spawn(async move {
        let mut stream = decision_request(&listener).await;
        let body = json!({"answers":{"terminology":{"type":"noul","noul":0.1}}}).to_string();
        stream
            .write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            )
            .await
            .unwrap();
    });
    for _ in 0..2 {
        let out = run(&[&json_args[..], &["b.md"]].concat(), 0).await;
        let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        let row = &report["rule_coverage"][id];
        assert_eq!(row["status"], "checked");
        assert_eq!(row["target_selections"][0]["selected"], 1);
        assert_eq!(row["target_selections"][0]["excluded"], 1);
    }
    timeout(Duration::from_secs(5), server)
        .await
        .unwrap()
        .unwrap();
}

#[test]
fn required_detector_cannot_borrow_a_match_from_an_override_or_sibling() {
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let id = "omnicaliber/unslop-decision-model";
    let rule = |term| {
        json!({"options":{"require_match":true,"detectors":{
            "puffery":{"candidate_contains":[term],"require_match":true},
            "goal_as_object":{"candidate_contains":["release"]}
        }}})
    };
    let policy = json!({"rules":{(id):rule("zzz")},
        "overrides":[{"files":["b.md"],"rules":{(id):rule("release")}}]});
    std::fs::write(root.join("omnicaliber.json"), policy.to_string()).unwrap();
    for path in ["a.md", "b.md"] {
        std::fs::write(root.join(path), "A release.").unwrap();
    }
    let mut cmd = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
    cmd.current_dir(root)
        .args(["check", "--no-env-file", "--plan", "--budget"])
        .arg(workspace_root().join("examples/budget.json5"))
        .args(["a.md", "b.md"]);
    let out = run_with_input(&mut cmd, b"");
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("detectors.puffery: require_match"),
        "{out:?}"
    );
    let plan: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let counts = plan["target_selections"].as_array().unwrap();
    assert_eq!(counts.len(), 6);
    assert_eq!(counts.iter().filter(|s| s["selected"] == 0).count(), 1);
    assert_eq!(plan["entries"].as_array().unwrap().len(), 2);
    let mut cmd = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
    cmd.current_dir(root)
        .args(["check", "--no-env-file", "--rule-coverage", "a.md", "b.md"])
        .env("OPENROUTER_API_KEY", "mock");
    for path in ["a.md", "b.md"] {
        std::fs::write(root.join(path), "Nothing here.").unwrap();
    }
    let out = run_with_input(&mut cmd, b"");
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    let text = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        text.lines()
            .filter(|line| line.contains(" selected, "))
            .count(),
        6,
        "{text}"
    );
    assert_eq!(
        text.matches(r#"stop.status = "failed""#).count(),
        4,
        "{text}"
    );
    for count in counts {
        let key = &count["configuration"].as_str().unwrap()[..12];
        assert!(
            text.contains(&format!("configuration {key}, require_match=true")),
            "{text}"
        );
        assert!(
            text.contains(&format!("excluded, configuration {key})")),
            "{text}"
        );
    }
}

#[test]
fn failed_sentence_minimum_preserves_unrelated_baseline_matches() {
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let id = "omnicaliber/ubiquitous-language-decision-model";
    std::fs::write(root.join("a.md"), "One \u{2014} two.").unwrap();
    let run = |required, args: &[&str], status| {
        let policy = json!({"decisions":{"endpoint":"http://127.0.0.1:1/decisions","model":"typesafe/jev-latest"},
            "rules":{"omnicaliber/no-em-dash":{}, (id):{"options":{"language":{"glossary":"Use Orbit.","threshold":0.9,"candidate_contains":["Orbit"],"require_match":required}}}}});
        std::fs::write(root.join("omnicaliber.json"), policy.to_string()).unwrap();
        let mut cmd = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        cmd.current_dir(root)
            .args(["check", "--no-env-file", "a.md"])
            .args(args)
            .env("OPENROUTER_API_KEY", "mock");
        let out = run_with_input(&mut cmd, b"");
        assert_eq!(out.status.code(), Some(status), "{out:?}");
        out.stdout
    };
    run(false, &["--write-baseline", "base.json"], 0);
    let text = run(true, &["--baseline", "base.json"], 2);
    assert!(!String::from_utf8_lossy(&text).contains("no-em-dash"));
    let out = run(
        true,
        &["--baseline", "base.json", "--output-format", "json"],
        2,
    );
    let report: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(
        report["artifacts"][0]["comparison"]["matches"][0]["accepted"], true,
        "{report}"
    );
}

fn assert_partial_plan(full: &[u8], compact: &[u8]) {
    let plan: serde_json::Value = serde_json::from_slice(full).unwrap();
    let summary: serde_json::Value = serde_json::from_slice(compact).unwrap();
    assert_eq!(plan["target_selections"][0]["selected"], 0);
    assert_eq!(summary["summary"], plan["summary"]);
    assert!(summary["summary"]["estimated_usd"].is_null());
    assert_eq!(plan["summary"]["partial"], true);
    assert!(plan["estimated_usd"].is_null());
}

fn api_project(repo: &std::path::Path) -> std::path::PathBuf {
    let init = run_with_input(
        tokio::process::Command::new("git")
            .current_dir(repo)
            .args(["init", "-q"]),
        b"",
    );
    assert!(init.status.success(), "{init:?}");
    let root = repo.join("examples/api-policy");
    std::fs::create_dir_all(&root).unwrap();
    root
}

#[test]
fn project_policy_checks_both_sides_of_the_api_example() {
    use serde_json::Value;
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let root = &api_project(dir.path());
    let config = include_str!("../../examples/api-policy/config.json");
    let suite = include_str!("../../examples/api-policy/suite.json");
    fs::write(root.join("config.json"), config).unwrap();
    fs::write(root.join("suite.json"), suite).unwrap();
    let cases: Value = serde_json::from_str(suite).unwrap();
    let mismatch = &cases["cases"][1];
    for file in mismatch["files"].as_array().unwrap() {
        fs::write(
            root.join(file["path"].as_str().unwrap()),
            file["text"].as_str().unwrap(),
        )
        .unwrap();
    }
    let output = command_output(
        root,
        &[
            "check",
            "--config",
            "config.json",
            "--output-format",
            "json",
            "api.md",
            "app.ts",
        ],
        1,
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let findings: Vec<_> = report["artifacts"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|file| {
            file["findings"]
                .as_array()
                .unwrap()
                .iter()
                .map(move |finding| (&file["path"], finding))
        })
        .filter(|(_, finding)| finding["rule_id"] == "omnicaliber/name-sets")
        .collect();
    assert_eq!(findings.len(), 1, "{report}");
    let (path, finding) = findings[0];
    assert_eq!(path, "app.ts");
    assert_eq!(finding["fragments"][0]["line"], 2);
    assert_eq!(finding["severity"], "error");

    let full = command_output(root, &["test", "suite.json"], 0);
    fs::write(root.join("app.ts"), "changed checkout").unwrap();
    let focused = command_output(
        root,
        &["test", "suite.json", "--case", "undocumented route"],
        0,
    );
    let log = String::from_utf8(focused.stdout).unwrap();
    assert!(
        log.contains("undocumented route") && !log.contains("matching routes"),
        "{log}"
    );
    assert!(String::from_utf8(full.stdout).unwrap().contains(log.trim()));
    assert_eq!(
        fs::read_to_string(root.join("app.ts")).unwrap(),
        "changed checkout"
    );
    assert_eq!(
        fs::read_to_string(root.join("api.md")).unwrap(),
        "GET /users"
    );
}

#[test]
fn project_policy_separates_missing_context_from_bad_fixture_sources() {
    use serde_json::json;
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let root = &api_project(dir.path());
    let names = "omnicaliber/name-sets";
    let dash = "omnicaliber/no-em-dash";
    let mut config: serde_json::Value =
        serde_json::from_str(include_str!("../../examples/api-policy/config.json")).unwrap();
    config["rules"][dash] = json!({});
    fs::write(root.join("config.json"), config.to_string()).unwrap();
    fs::write(root.join("app.ts"), "app.get('/users', users);").unwrap();
    let mut case = json!({"name":"missing","check":["api.md","guide.md"],
        "files":[{"path":"api.md","text":"GET /users"},{"path":"guide.md","text":"Hello — world."}],
        "expect":[{"path":"api.md","rule":names,"lines":[8]},{"path":"guide.md","rule":dash,"lines":[3]}]});
    let run = |case: &serde_json::Value, status, args: &[&str]| {
        fs::write(
            root.join("suite.json"),
            json!({"config":"config.json","cases":[case]}).to_string(),
        )
        .unwrap();
        let output = command_output(root, &[&["test", "suite.json"][..], args].concat(), status);
        String::from_utf8(output.stderr).unwrap()
    };
    let log = run(&case, 2, &[]);
    assert!(
        log.contains("missing fixture for examples/api-policy/app.ts")
            && log.contains("UNASSESSED")
            && !log.contains("expected lines [8]"),
        "{log}"
    );
    assert!(
        log.contains("guide.md") && log.contains("actual [1]"),
        "{log}"
    );
    case["files"]
        .as_array_mut()
        .unwrap()
        .push(json!({"path":"app.ts","fixture":"missing.ts"}));
    let log = run(&case, 2, &[]);
    assert!(
        log.contains("app.ts") && log.contains("missing.ts") && !log.contains("expected lines"),
        "{log}"
    );
    case["files"][2] = json!({"path":"app.ts","text":"app.get('/users', users);"});
    case["expect"][0]["lines"] = json!([]);
    case["expect"][1]["lines"] = json!([1]);
    run(&case, 0, &[]);
    let mut invalid = case.clone();
    invalid["expect"][0]["path"] = json!("api.md/");
    assert!(run(&invalid, 2, &["--list"]).contains("project-relative file path"));
    for paths in [
        json!([]),
        json!(["api.md"]),
        json!(["guide.md", "guide.md"]),
        json!(["../escape"]),
        json!(["missing.md"]),
        json!(["app.ts"]),
    ] {
        case["check"] = paths;
        run(&case, 2, &["--list"]);
    }
}

#[test]
fn project_policy_keeps_scope_and_coverage_per_path() {
    use serde_json::json;
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let rule = "omnicaliber/no-em-dash";
    let config = json!({"rules":{(rule):{}},"overrides":[
        {"files":["private.md"],"rules":{(rule):{"enabled":false}}}
    ]});
    fs::write(root.join("config.json"), config.to_string()).unwrap();
    let mut suite = json!({"config":"config.json","cases":[{
        "name":"scope","check":["private.md","public.md"],
        "files":[{"path":"public.md","text":"Safe."},{"path":"private.md","text":"A — B."}],
        "expect":[{"path":"private.md","rule":rule,"disabled":true},
                  {"path":"public.md","rule":rule,"lines":[]}]
    }]});
    let run = |suite: &serde_json::Value, status| {
        fs::write(root.join("suite.json"), suite.to_string()).unwrap();
        command_output(root, &["test", "suite.json"], status)
    };
    run(&suite, 0);
    suite["cases"][0]["files"][0]["text"] = json!(" ");
    let output = run(&suite, 1);
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("public.md: omnicaliber/no-em-dash: expected clean, empty fixture")
    );
    suite["cases"][0]["expect"][1]
        .as_object_mut()
        .unwrap()
        .remove("path");
    run(&suite, 2);
    suite["cases"][0]["expect"][1]["path"] = json!("private.md");
    run(&suite, 2);
}
