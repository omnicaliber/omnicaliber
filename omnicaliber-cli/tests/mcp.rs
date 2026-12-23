//! Exercise fix proposals through the stdio MCP protocol.
#![allow(clippy::unwrap_used, reason = "test fixtures")]

#[path = "../../tests/common/mod.rs"]
mod common;

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use serde_json::{Value, json};

struct Client {
    child: Child,
    output: Receiver<Value>,
    root: PathBuf,
    id: u64,
    instructions: String,
}

impl Client {
    fn new(name: &str, config: &Value) -> Self {
        Self::launch(name, config, false)
    }

    fn launch(name: &str, config: &Value, budgeted: bool) -> Self {
        Self::launch_with_options(name, config, budgeted, &[])
    }

    fn launch_with_options(name: &str, config: &Value, budgeted: bool, options: &[&str]) -> Self {
        let root = std::env::temp_dir().join(format!("lint-mcp-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("omnicaliber.json"), config.to_string()).unwrap();
        // Launch elsewhere to exercise --root and path-scoped configuration.
        let mut command = Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        command
            .env_remove("OMNICALIBER_CACHE_DIR")
            .args(["mcp", "--root"])
            .arg(&root);
        if budgeted {
            let budget = root.join("budget.json");
            std::fs::write(
                &budget,
                json!({
                    "source": "test", "budget_usd": 0,
                    "models": {"typesafe/jev-1.14": {
                        "per_request": 1, "input_per_million": 0, "output_per_million": 0,
                        "bytes_per_token": 4, "output_tokens": 0
                    }}
                })
                .to_string(),
            )
            .unwrap();
            std::fs::write(
                root.join("credentials.env"),
                "OPENROUTER_API_KEY=test-no-spend\n",
            )
            .unwrap();
            command.args(["--budget", "budget.json", "--env-file", "credentials.env"]);
        }
        command.args(options);
        Self::connect(root, command)
    }

    /// Serve an existing workspace, which is removed when the client is dropped.
    #[cfg(unix)]
    fn start(root: PathBuf, options: &[&str]) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        command.args(["mcp", "--root"]).arg(&root).args(options);
        Self::connect(root, command)
    }

    fn connect(root: PathBuf, mut command: Command) -> Self {
        let mut child = command
            // Without a budget nothing caps spending, so use no real credential.
            .env_remove("OPENROUTER_API_KEY")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let (sender, output) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let value = serde_json::from_str(&line.unwrap()).unwrap();
                if sender.send(value).is_err() {
                    break;
                }
            }
        });
        let mut client = Self {
            child,
            output,
            root,
            id: 0,
            instructions: String::new(),
        };
        let initialized = client.request(
            "initialize",
            &json!({
                "protocolVersion": "2025-11-25", "capabilities": {},
                "clientInfo": {"name": "test", "version": "1"}
            }),
        );
        assert!(initialized.get("result").is_some(), "{initialized}");
        initialized["result"]["instructions"]
            .as_str()
            .unwrap()
            .clone_into(&mut client.instructions);
        client.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        client
    }

    #[cfg(unix)]
    fn describes_itself_as_read_only(&self) -> bool {
        self.instructions.contains("This server is read-only")
    }

    fn send(&mut self, value: &Value) {
        writeln!(self.child.stdin.as_mut().unwrap(), "{value}").unwrap();
    }

    fn request(&mut self, method: &str, params: &Value) -> Value {
        self.id += 1;
        self.send(&json!({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params}));
        loop {
            let value = self.output.recv_timeout(Duration::from_secs(30)).unwrap();
            if value["id"] == self.id {
                return value;
            }
        }
    }

    fn fix(&mut self, arguments: &Value) -> Value {
        let response = self.request(
            "tools/call",
            &json!({"name": "fix", "arguments": arguments}),
        );
        assert_ne!(response["result"]["isError"], true, "{response}");
        assert!(
            response["result"]["structuredContent"].is_object(),
            "{response}"
        );
        response["result"]["structuredContent"].clone()
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
        std::fs::remove_dir_all(&self.root).ok();
    }
}

const REPEATED: &str =
    "The quick brown fox jumps over the lazy dog. The quick brown fox jumps over the lazy dog.\n";

#[test]
fn fix_proposes_validated_content_without_writing() {
    let mut client = Client::new(
        "proposal",
        &json!({"rules": {"omnicaliber/repeated-sentence": {"severity": "error"}}}),
    );
    std::fs::write(client.root.join("a.md"), REPEATED).unwrap();
    let tools = client.request("tools/list", &json!({}));
    let tools = tools["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 4);
    let fix = tools.iter().find(|tool| tool["name"] == "fix").unwrap();
    assert!(fix["inputSchema"]["properties"]["unsafe_fixes"].is_object());
    assert!(fix["outputSchema"].is_object());

    let safe = client.fix(&json!({"paths": ["a.md"]}));
    assert_eq!(safe["files"][0]["proposal"]["proposed_content"], REPEATED);
    assert_eq!(safe["blocking"], true);
    assert_eq!(safe["incomplete"], false);
    assert_eq!(safe["findings"][0]["rule"], "omnicaliber/repeated-sentence");

    let unsafe_result = client.fix(&json!({"paths": ["a.md"], "unsafe_fixes": true}));
    let proposal = &unsafe_result["files"][0]["proposal"];
    assert_eq!(proposal["original_content"], REPEATED);
    assert_eq!(
        proposal["proposed_content"],
        "The quick brown fox jumps over the lazy dog. \n"
    );
    assert_eq!(proposal["passes"], 1);
    assert_eq!(proposal["stop"], "converged");
    assert_eq!(unsafe_result["findings"], json!([]));
    assert_eq!(unsafe_result["errors"], json!([]));
    assert_eq!(unsafe_result["blocking"], false);
    assert_eq!(unsafe_result["incomplete"], false);
    assert!(unsafe_result["budget"].is_null());
    assert_eq!(
        std::fs::read_to_string(client.root.join("a.md")).unwrap(),
        REPEATED
    );
}

#[test]
fn fix_preserves_successes_and_reports_failed_targets() {
    let mut client = Client::new(
        "errors",
        &json!({"rules": {"omnicaliber/repeated-sentence": {}}}),
    );
    std::fs::write(client.root.join("a.md"), REPEATED).unwrap();
    std::fs::write(client.root.join("bad.md"), [0xff]).unwrap();
    let result = client.fix(&json!({"paths": ["absent.md", "a.md", "bad.md", "a.pdf", "a.docx", "a.png"], "unsafe_fixes": true}));
    assert_eq!(result["files"].as_array().unwrap().len(), 6);
    assert!(result["files"][0]["proposal"].is_null());
    assert_eq!(result["files"][1]["proposal"]["passes"], 1);
    let errors = result["errors"].as_array().unwrap();
    for failed in ["absent.md", "bad.md", "a.pdf", "a.docx", "a.png"] {
        assert!(
            errors
                .iter()
                .any(|error| error.as_str().unwrap().contains(failed)),
            "missing failure for {failed}: {errors:?}"
        );
    }
    // Errors name files as the request did.
    let root = client.root.display().to_string();
    assert!(!result["errors"].to_string().contains(&root), "{errors:?}");
    assert_eq!(result["incomplete"], true);
    assert_eq!(
        std::fs::read_to_string(client.root.join("a.md")).unwrap(),
        REPEATED
    );

    for paths in [
        json!([]),
        json!(["../a.md"]),
        json!(["/tmp/a.md"]),
        json!(["-"]),
        json!(["a.md", "../a.md"]),
    ] {
        let response = client.request(
            "tools/call",
            &json!({"name": "fix", "arguments": {"paths": paths}}),
        );
        assert_eq!(response["result"]["isError"], true, "{response}");
    }
}

#[test]
fn fix_honors_suppressions_selection_and_configuration_reload() {
    let mut client = Client::new(
        "config",
        &common::only(
            json!({"rules": {"omnicaliber/repeated-sentence": {}, "omnicaliber/no-em-dash": {}}}),
        ),
    );
    let suppressed = "The quick brown fox jumps over the lazy dog.\n<!-- omnicaliber-disable-next-line omnicaliber/repeated-sentence -->\nThe quick brown fox jumps over the lazy dog.\n";
    std::fs::write(client.root.join("a.md"), suppressed).unwrap();
    let result = client.fix(&json!({"paths": ["a.md"], "unsafe_fixes": true}));
    assert_eq!(
        result["files"][0]["proposal"]["proposed_content"],
        suppressed
    );
    assert_eq!(result["findings"], json!([]));

    std::fs::write(client.root.join("a.md"), REPEATED).unwrap();
    let selected = client.fix(
        &json!({"paths": ["a.md"], "rules": ["omnicaliber/no-em-dash"], "unsafe_fixes": true}),
    );
    assert_eq!(
        selected["files"][0]["proposal"]["proposed_content"],
        REPEATED
    );
    std::fs::write(
        client.root.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/no-em-dash":{}}}"#,
    )
    .unwrap();
    let reloaded = client.fix(&json!({"paths": ["a.md"], "unsafe_fixes": true}));
    assert_eq!(
        reloaded["files"][0]["proposal"]["proposed_content"],
        REPEATED
    );
    assert_eq!(reloaded["findings"], json!([]));
}

/// A decision provider that needs no credential and refuses every connection, so
/// a failed request shows that a rule called its model.
fn unreachable_provider() -> Value {
    json!({
        "provider": "system-one", "endpoint": "http://127.0.0.1:1/v1/systemone",
        "model": "typesafe/jev-1.14", "max_retries": 0
    })
}

#[test]
fn fix_checks_proposals_with_model_rules_whatever_the_budget() {
    let config = json!({
        "rules": {"omnicaliber/repeated-sentence": {}, "omnicaliber/unslop-decision-model": {}},
        "decisions": unreachable_provider()
    });
    for budgeted in [false, true] {
        let mut client = Client::launch(if budgeted { "paid" } else { "local" }, &config, budgeted);
        std::fs::write(client.root.join("a.md"), REPEATED).unwrap();
        let result = client.fix(&json!({"paths": ["a.md"], "unsafe_fixes": true}));
        assert_eq!(result["files"][0]["proposal"]["passes"], 1);
        assert_eq!(result["incomplete"], true);
        assert_eq!(result["skipped"], json!([]));
        let errors = result["errors"].to_string();
        assert!(
            errors.contains("omnicaliber/unslop-decision-model"),
            "{errors}"
        );
        if budgeted {
            assert!(result["budget"]["skipped_requests"].as_u64().unwrap() > 0);
            assert_eq!(result["budget"]["spent_usd"], 0.0);
        } else {
            assert!(result["budget"].is_null());
            assert!(errors.contains("transport failure"), "{errors}");
        }
    }
}

#[test]
fn fix_retains_findings_when_deterministic_evaluation_fails() {
    let mut client = Client::new(
        "evaluation",
        &json!({"rules": {
            "omnicaliber/unique-values": {"options": {"unique": {"key": "$.sku"}}}
        }}),
    );
    let source = "{\"sku\":\"a\"}\n{\"sku\":\"a\"}\n{}\n";
    std::fs::write(client.root.join("a.jsonl"), source).unwrap();
    let result = client.fix(&json!({"paths": ["a.jsonl"]}));
    assert!(result["files"][0]["proposal"].is_null(), "{result}");
    assert_eq!(result["incomplete"], true);
    assert_eq!(result["blocking"], true);
    assert_eq!(result["findings"][0]["rule"], "omnicaliber/unique-values");
    assert_ne!(result["errors"].as_array().unwrap().len(), 0);
    assert_eq!(
        std::fs::read_to_string(client.root.join("a.jsonl")).unwrap(),
        source
    );
}

#[test]
fn fix_applies_path_overrides_and_keeps_unfixable_findings() {
    let mut client = Client::new(
        "overrides",
        &json!({
            "rules": {"omnicaliber/repeated-sentence": {}, "omnicaliber/no-em-dash": {"severity": "error"}},
            "overrides": [{"files": ["skip.md"], "rules": {"omnicaliber/repeated-sentence": {"enabled": false}}}]
        }),
    );
    let text = format!("{REPEATED}one—two\n");
    for path in ["a.md", "skip.md"] {
        std::fs::write(client.root.join(path), &text).unwrap();
    }
    let result = client.fix(&json!({"paths": ["a.md", "skip.md"], "unsafe_fixes": true}));
    assert_eq!(result["files"][0]["proposal"]["passes"], 1);
    assert_eq!(result["files"][1]["proposal"]["proposed_content"], text);
    assert_eq!(result["findings"].as_array().unwrap().len(), 2);
    assert_eq!(result["blocking"], true);
    assert_eq!(result["incomplete"], false);
    let unknown = client.fix(&json!({"paths": ["a.md"], "rules": ["missing-rule"]}));
    assert!(unknown["files"][0]["proposal"].is_null());
    assert_eq!(unknown["incomplete"], true);
}

#[test]
fn budgeted_server_uses_workspace_credentials_and_selected_cache() {
    let client = Client::launch_with_options(
        "cache-options",
        &json!({"rules": {}}),
        true,
        &["--cache-dir", "custom-cache"],
    );
    assert!(!client.root.join("custom-cache/.gitignore").exists());
    assert!(client.root.join("custom-cache/decisions.sqlite3").is_file());
    assert!(!client.root.join(".omnicaliber-cache").exists());
}

#[test]
fn default_cache_uses_the_workspace_for_git_exclusions() {
    let client = Client::launch("workspace-cache", &json!({"rules": {}}), true);
    let cache = client.root.join(".omnicaliber-cache");
    assert!(cache.join("decisions.sqlite3").is_file());
    assert!(cache.join(".gitignore").is_file());
}

#[test]
fn cache_bypass_keeps_budgeted_server_storage_free() {
    let client =
        Client::launch_with_options("cache-bypass", &json!({"rules": {}}), true, &["--no-cache"]);
    assert!(!client.root.join("custom-cache").exists());
    assert!(!client.root.join(".omnicaliber-cache").exists());
}

#[test]
fn no_env_file_prevents_budgeted_startup_from_using_workspace_credentials() {
    let client = Client::launch("no-env", &json!({"rules": {}}), true);
    std::fs::write(
        client.root.join(".env"),
        "OPENROUTER_API_KEY=test-no-spend\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .args(["mcp", "--no-env-file", "--root"])
        .arg(&client.root)
        .args(["--budget", "budget.json", "--no-cache"])
        .env_remove("OPENROUTER_API_KEY")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("OPENROUTER_API_KEY"));
}

#[test]
fn sync_links_resolve_against_the_workspace_root() {
    // The server runs from this crate's directory, a different checkout.
    let mut client = Client::new(
        "sync-root",
        &json!({"rules": {"omnicaliber/sync": {"enabled": true}}}),
    );
    std::fs::write(
        client.root.join("limits.rs"),
        "// omnicaliber-sync: /limits.json#max\npub const MAX: u32 = 2;\n",
    )
    .unwrap();
    std::fs::write(client.root.join("limits.json"), r#"{"max": 3}"#).unwrap();
    let response = client.request(
        "tools/call",
        &json!({"name": "lint", "arguments": {"paths": ["limits.rs"]}}),
    );
    let result = &response["result"]["structuredContent"];
    assert_eq!(result["incomplete"], false, "{response}");
    assert!(
        result["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|finding| finding["rule"] == "omnicaliber/sync"
                && finding["message"].as_str().unwrap().contains('3')),
        "{response}"
    );
}

#[test]
fn lint_reads_workspace_files_and_retains_relative_identity() {
    let mut client = Client::new(
        "lint-root",
        &json!({
            "rules": {"omnicaliber/no-em-dash": {"severity": "warning"}}
        }),
    );
    std::fs::write(client.root.join("draft.md"), "a — b").unwrap();
    let response = client.request(
        "tools/call",
        &json!({
            "name": "lint", "arguments": {"paths": ["draft.md"]}
        }),
    );
    let result = &response["result"]["structuredContent"];
    assert_eq!(result["incomplete"], false, "{response}");
    assert!(
        result["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|finding| finding["path"] == "draft.md"
                && finding["rule"] == "omnicaliber/no-em-dash"),
        "{response}"
    );
}

#[test]
fn tools_report_rules_that_cannot_check_a_file() {
    let mut client = Client::new(
        "skipped-rules",
        &common::only(
            json!({"rules": {"omnicaliber/no-em-dash": {}, "omnicaliber/repeated-sentence": {}}}),
        ),
    );
    std::fs::write(client.root.join("draft.md"), "clean").unwrap();
    // No rule reads the records, so it doesn't matter that they're malformed.
    std::fs::write(client.root.join("data.json"), b"{\xff").unwrap();
    for tool in ["lint", "fix"] {
        let response = client.request(
            "tools/call",
            &json!({"name": tool, "arguments": {"paths": ["draft.md", "data.json"]}}),
        );
        let result = &response["result"]["structuredContent"];
        assert_eq!(result["errors"], json!([]), "{response}");
        assert_eq!(result["incomplete"], false, "{response}");
        let skipped = result["skipped"].as_array().unwrap();
        assert_eq!(skipped.len(), 1, "{response}");
        assert_eq!(skipped[0]["paths"], json!(["data.json"]));
        assert_eq!(skipped[0]["rules"].as_array().unwrap().len(), 2);

        // A requested rule that no file can use is an error, not a clean result.
        for rule in ["omnicaliber/no-em-dash", "omnicaliber/repeated-sentence"] {
            let response = client.request(
                "tools/call",
                &json!({"name": tool, "arguments": {"paths": ["data.json"], "rules": [rule]}}),
            );
            assert!(
                response.to_string().contains("can't check any input"),
                "{response}"
            );
        }
    }
    let response = client.request(
        "tools/call",
        &json!({"name": "describe", "arguments": {"paths": ["data.json"]}}),
    );
    let result = &response["result"]["structuredContent"];
    assert_eq!(result["files"][0]["rules"], json!([]), "{response}");
}

/// Run the CLI on files in the client's workspace.
fn command_line(client: &Client, files: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(&client.root)
        .args(["--output-format", "json"])
        .args(files)
        .env_remove("OPENROUTER_API_KEY")
        .output()
        .unwrap()
}

/// Without a budget, rules that need a model, the network, or other project
/// files run in the server as they do on the command line (ADR 0060).
#[test]
fn a_server_without_a_budget_matches_the_command_line() {
    let rules = [
        "omnicaliber/no-em-dash",
        "omnicaliber/references-exist",
        "omnicaliber/todo-date",
        "omnicaliber/unslop-decision-model",
        "omnicaliber/url-reachability",
    ];
    let enabled: serde_json::Map<_, _> = rules.iter().map(|id| ((*id).into(), json!({}))).collect();
    let mut client = Client::new(
        "parity",
        &common::only(json!({
            "rules": enabled, "project": "project.json", "decisions": unreachable_provider()
        })),
    );
    let write = |name: &str, text: &str| std::fs::write(client.root.join(name), text).unwrap();
    write(
        "project.json",
        &json!({
            "projects": [{"name": "local", "root": ".", "revision": "worktree"}],
            "reference_types": [{
                "name": "adr", "references": "\\bADR-(?P<id>[0-9]{4})\\b",
                "definitions": "^adr/(?P<id>[0-9]{4})\\.md$"
            }]
        })
        .to_string(),
    );
    write(
        "draft.md",
        "a \u{2014} b, as ADR-9999 and [this page](http://127.0.0.1:1/) say.\n\n\
         <!-- TODO(2020-01-01): x -->\n",
    );
    let output = command_line(&client, &["draft.md"]);
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let artifact = &report["artifacts"][0];
    let named = |entries: &Value, key: &str| {
        let entries = entries.as_array().unwrap().iter();
        let mut names: Vec<_> = entries
            .map(|entry| entry[key].as_str().unwrap().to_owned())
            .collect();
        names.sort();
        names
    };
    let expected = named(&artifact["findings"], "rule_id");
    let failures = named(&artifact["failures"], "extension");
    assert!(expected.contains(&rules[0].into()), "{report}");
    assert!(expected.contains(&rules[1].into()), "{report}");
    assert!(expected.contains(&rules[2].into()), "{report}");
    assert!(failures.contains(&rules[3].into()), "{report}");
    // This rule checks no loopback address, so it completes without a finding.
    let completed = artifact["completed"].as_array().unwrap();
    assert!(completed.contains(&json!(rules[4])), "{report}");

    for tool in ["lint", "fix"] {
        let response = client.request(
            "tools/call",
            &json!({"name": tool, "arguments": {"paths": ["draft.md"]}}),
        );
        let result = &response["result"]["structuredContent"];
        assert_eq!(named(&result["findings"], "rule"), expected, "{response}");
        let errors = result["errors"].as_array().unwrap();
        assert_eq!(errors.len(), failures.len(), "{response}");
        for rule in &failures {
            assert!(result["errors"].to_string().contains(rule), "{response}");
        }
        assert_eq!(result["skipped"], json!([]), "{response}");
        assert_eq!(result["incomplete"], true, "{response}");
    }
    let response = client.request(
        "tools/call",
        &json!({"name": "describe", "arguments": {"paths": ["draft.md"]}}),
    );
    let described = &response["result"]["structuredContent"]["files"][0]["rules"];
    assert_eq!(named(described, "id"), rules);
    for rule in described.as_array().unwrap() {
        assert!(rule["unavailable"].is_null(), "{rule}");
    }
}

/// An inventory that can't be built fails its rules, not the whole call.
#[cfg(unix)]
#[test]
fn an_inventory_gap_keeps_unrelated_findings() {
    let mut client = Client::new(
        "inventory-gap",
        &json!({
            "rules": {"omnicaliber/no-em-dash": {}, "omnicaliber/references-exist": {}},
            "project": "project.json"
        }),
    );
    let project = json!({"projects": [{"name": "local", "root": ".", "revision": "worktree"}]});
    std::fs::write(client.root.join("project.json"), project.to_string()).unwrap();
    std::fs::write(client.root.join("draft.md"), "a \u{2014} b").unwrap();
    let made = Command::new("mkfifo")
        .arg(client.root.join("pipe"))
        .status();
    assert!(made.unwrap().success());
    let response = client.request(
        "tools/call",
        &json!({"name": "lint", "arguments": {"paths": ["draft.md"]}}),
    );
    let result = &response["result"]["structuredContent"];
    assert_eq!(
        result["findings"][0]["rule"], "omnicaliber/no-em-dash",
        "{response}"
    );
    assert_eq!(result["incomplete"], true, "{response}");
    assert!(
        result["errors"].to_string().contains("local:pipe: "),
        "{response}"
    );
}

#[test]
fn a_missing_credential_stops_a_call_as_it_stops_the_command() {
    let mut client = Client::new(
        "credential",
        &json!({"rules": {"omnicaliber/no-em-dash": {}, "omnicaliber/unslop-decision-model": {}}}),
    );
    std::fs::write(client.root.join("draft.md"), "a \u{2014} b").unwrap();
    std::fs::write(client.root.join("data.json"), "{}").unwrap();
    let output = command_line(&client, &["draft.md"]);
    assert_eq!(output.status.code(), Some(2));
    let expected = String::from_utf8(output.stderr).unwrap();
    assert!(expected.contains("OPENROUTER_API_KEY"), "{expected}");
    for tool in ["lint", "fix"] {
        let mut call = |arguments: Value| {
            client.request("tools/call", &json!({"name": tool, "arguments": arguments}))["result"]
                .clone()
        };
        let result = call(json!({"paths": ["draft.md"]}));
        assert_eq!(result["isError"], true, "{result}");
        let message = result["content"][0]["text"].as_str().unwrap();
        assert!(message.contains(expected.trim()), "{message}");
        // Work that calls no model needs no credential.
        for arguments in [
            json!({"paths": ["draft.md"], "rules": ["omnicaliber/no-em-dash"]}),
            json!({"paths": ["data.json"]}),
        ] {
            let result = call(arguments);
            let result = &result["structuredContent"];
            assert_eq!(result["incomplete"], false, "{result}");
        }
    }
}

/// A decision server that answers "yes" slowly, and records how many requests
/// it got and how many it served at once.
struct Decisions {
    endpoint: String,
    /// Open now, the most open at once, and the total.
    load: std::sync::Arc<std::sync::Mutex<(usize, usize, usize)>>,
}

impl Decisions {
    fn start() -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = format!("http://{}/v1/systemone", listener.local_addr().unwrap());
        let load = std::sync::Arc::new(std::sync::Mutex::new((0, 0, 0)));
        let served = load.clone();
        // Detached: the server lives until the test process exits.
        std::thread::spawn(move || {
            for socket in listener.incoming() {
                let (socket, served) = (socket.unwrap(), served.clone());
                std::thread::spawn(move || Self::answer(socket, &served));
            }
        });
        Self { endpoint, load }
    }

    fn answer(mut socket: std::net::TcpStream, load: &std::sync::Mutex<(usize, usize, usize)>) {
        use std::io::Read;
        let mut reader = BufReader::new(socket.try_clone().unwrap());
        let mut length = 0;
        loop {
            let mut line = String::new();
            // A client may open a connection that it never uses.
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                return;
            }
            if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
                length = value.trim().parse().unwrap();
            }
            if line == "\r\n" {
                break;
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        {
            let mut load = load.lock().unwrap();
            load.0 += 1;
            load.1 = load.1.max(load.0);
            load.2 += 1;
        }
        std::thread::sleep(Duration::from_millis(200));
        let request: Value = serde_json::from_slice(&body).unwrap();
        let answers: serde_json::Map<_, _> = request["questions"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(id, question)| (id.clone(), Self::judge(question)))
            .collect();
        let body = json!({"answers": answers}).to_string();
        load.lock().unwrap().0 -= 1;
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    }

    /// Agree with every question, and call every document an email.
    fn judge(question: &Value) -> Value {
        if question["type"] != "choice" {
            return json!({"type": "noul", "noul": 1.0});
        }
        let scores: serde_json::Map<_, _> = question["criteria"]
            .as_object()
            .unwrap()
            .keys()
            .map(|option| {
                let score = if option == "email" { 1.0 } else { 0.0 };
                (option.clone(), json!(score))
            })
            .collect();
        json!({"type": "choice", "probabilities": scores})
    }

    fn provider(&self) -> Value {
        json!({
            "provider": "system-one", "endpoint": self.endpoint,
            "model": "typesafe/jev-1.14", "max_retries": 0, "concurrency": 1
        })
    }
}

/// Write a budget that has room for any number of free requests.
fn free_budget(directory: &std::path::Path) -> String {
    let path = directory.join("free.json");
    std::fs::write(
        &path,
        json!({
            "source": "test", "budget_usd": 1,
            "models": {"typesafe/jev-1.14": {
                "per_request": 0, "input_per_million": 0, "output_per_million": 0,
                "bytes_per_token": 4, "output_tokens": 0
            }}
        })
        .to_string(),
    )
    .unwrap();
    path.display().to_string()
}

#[test]
fn simultaneous_calls_share_the_concurrency_limit() {
    for budgeted in [false, true] {
        let decisions = Decisions::start();
        let outside = tempfile::tempdir().unwrap();
        let budget = free_budget(outside.path());
        let options = ["--no-cache", "--budget", budget.as_str()];
        let mut client = Client::launch_with_options(
            &format!("concurrency-{budgeted}"),
            &json!({
                "rules": {"omnicaliber/unslop-decision-model": {}}, "decisions": decisions.provider()
            }),
            false,
            if budgeted { &options } else { &options[..1] },
        );
        for id in 100..103 {
            let name = format!("{id}.md");
            std::fs::write(client.root.join(&name), format!("Plain text {id}.\n")).unwrap();
            client.send(&json!({
                "jsonrpc": "2.0", "id": id, "method": "tools/call",
                "params": {"name": "lint", "arguments": {"paths": [name]}}
            }));
        }
        for _ in 0..3 {
            let response = client.output.recv_timeout(Duration::from_secs(60)).unwrap();
            let result = &response["result"]["structuredContent"];
            assert_eq!(result["budget"].is_null(), !budgeted, "{response}");
        }
        let (_, most, total) = *decisions.load.lock().unwrap();
        assert!(total >= 3, "{total} requests");
        assert_eq!(most, 1, "requests at once");
    }
}

/// `team/check` applies to one type of file, which `genre` decides.
#[cfg(unix)]
fn typed_workspace(name: &str, genre: &Value, decisions: &Value, options: &[&str]) -> Client {
    let mut client = worker_workspace(name, true, false);
    let root = client.root.display().to_string();
    let config = json!({
        "plugins": [{"manifest": "team.json", "version": "1.0.0"}],
        "rules": {"team/check": {"requires": "genre/email@1"}},
        "facets": {"genre": genre}, "decisions": decisions
    });
    let config = common::only(config).to_string();
    std::fs::write(client.root.join("omnicaliber.json"), config).unwrap();
    // Dropping a client removes its workspace, so take the workspace first.
    let workspace = std::mem::take(&mut client.root);
    let options = [&["--allow-config-commands", root.as_str()], options].concat();
    Client::start(workspace, &options)
}

#[cfg(unix)]
#[test]
fn files_are_classified_for_rules_that_call_no_model() {
    let outside = tempfile::tempdir().unwrap();
    let budget = free_budget(outside.path());
    for options in [
        vec!["--no-cache"],
        vec!["--no-cache", "--budget", budget.as_str()],
    ] {
        let decisions = Decisions::start();
        let mut client = typed_workspace(
            "classified",
            &json!({
                "question": "Is this an email?", "version": 1, "threshold": 0.6,
                "signals": [{"type": "genre/guide@1", "filenames": ["guide.md"]}],
            }),
            &decisions.provider(),
            &options,
        );
        std::fs::write(client.root.join("guide.md"), "bad day").unwrap();
        for (path, requests, completed) in [("guide.md", 0, false), ("draft.md", 1, true)] {
            let output = command_line(&client, &["--no-cache", path]);
            let printed: Value = serde_json::from_slice(&output.stdout).unwrap();
            let response = client.request(
                "tools/call",
                &json!({"name": "lint", "arguments": {"paths": [path]}}),
            );
            let result = &response["result"]["structuredContent"];
            assert_eq!(result["errors"], json!([]), "{options:?}: {response}");
            assert_eq!(
                printed["artifacts"][0]["completed"] == json!(["team/check"]),
                completed,
                "{printed}"
            );
            assert_eq!(result["skipped"] == json!([]), completed, "{response}");
            // One for the command line and one for the server.
            let sent = std::mem::take(&mut decisions.load.lock().unwrap().2);
            assert_eq!(sent, 2 * requests, "{options:?}: {path}");
        }
    }
}

/// A rule skipped for the file's type reports that, as the command line does.
#[cfg(unix)]
#[test]
fn tools_report_rules_skipped_for_the_type_of_a_file() {
    let mut client = typed_workspace(
        "typed",
        &json!({"signals": [
            {"type": "genre/email@1", "paths": ["mail/**"]},
            {"type": "genre/guide@1", "paths": ["*.md"]}
        ]}),
        &unreachable_provider(),
        &[],
    );
    let output = command_line(&client, &["--verbose", "draft.md"]);
    let expected = String::from_utf8(output.stderr).unwrap();
    for tool in ["lint", "fix"] {
        let response = client.request(
            "tools/call",
            &json!({"name": tool, "arguments": {
                "paths": ["draft.md"], "rules": ["team/check"]
            }}),
        );
        let result = &response["result"]["structuredContent"];
        let skipped = &result["skipped"][0];
        assert_eq!(skipped["paths"], json!(["draft.md"]), "{response}");
        assert_eq!(skipped["rules"], json!(["team/check"]), "{response}");
        let reason = skipped["reason"].as_str().unwrap();
        assert!(expected.contains(reason), "{expected}");
        assert_eq!(result["incomplete"], false, "{response}");
    }
}

#[test]
fn skips_give_each_reason_once_for_many_files() {
    let mut client = Client::new(
        "grouped-skips",
        &common::only(json!({"rules": {
            "omnicaliber/no-em-dash": {}, "omnicaliber/repeated-sentence": {},
            "omnicaliber/todo-date": {}
        }})),
    );
    for name in ["a.json", "b.json", "c.yaml"] {
        std::fs::write(
            client.root.join(name),
            "{\"note\": \"TODO(2020-01-01): x\"}",
        )
        .unwrap();
    }
    for tool in ["lint", "fix"] {
        let response = client.request(
            "tools/call",
            &json!({"name": tool, "arguments": {"paths": ["a.json", "b.json", "c.yaml"]}}),
        );
        let result = &response["result"]["structuredContent"];
        assert_eq!(result["incomplete"], false, "{response}");
        let skipped = result["skipped"].as_array().unwrap();
        assert_eq!(skipped.len(), 2, "{response}");
        for group in skipped {
            // YAML has comments and JSON doesn't, so a comment rule skips only JSON.
            let comments = group["reason"].as_str().unwrap().contains("comments");
            let (rules, paths) = if comments {
                (
                    json!(["omnicaliber/todo-date"]),
                    json!(["a.json", "b.json"]),
                )
            } else {
                (
                    json!(["omnicaliber/no-em-dash", "omnicaliber/repeated-sentence"]),
                    json!(["a.json", "b.json", "c.yaml"]),
                )
            };
            assert_eq!(group["paths"], paths, "{response}");
            assert_eq!(group["rules"], rules, "{response}");
        }
    }
}

/// A workspace with one worker rule, which replaces `bad`, and one that calls a
/// model. Each start of the worker leaves a `ran` file.
fn worker_workspace(name: &str, trusted: bool, budgeted: bool) -> Client {
    let root = std::env::temp_dir().join(format!("lint-mcp-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let options = json!({"type": "object"});
    std::fs::write(
        root.join("team.json"),
        json!({
            "protocol": 2, "id": "team", "version": "1.0.0",
            "command": ["python3", "./worker.py"],
            "rules": {
                "check": {"requires": ["prose"], "options_schema": options},
                "model": {
                    "requires": ["omnicaliber/plan-inputs@1"],
                    "services": ["omnicaliber/decisions@1"],
                    "options_schema": options,
                },
            },
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        root.join("worker.py"),
        common::worker("team", "pathlib.Path(__file__).with_name('ran').touch()\n\
         at = r['prose']['text'].encode().find(b'bad')\n\
         span = {'start': at, 'end': at + 3}\n\
         fix = {'safety': 'safe', 'edits': [{'span': span, 'replacement': 'good'}]}\n\
         found = [{'message': 'bad word', 'location': {'kind': 'prose', 'span': span}, 'fix': fix}] if at >= 0 else []\n\
         result = {'findings': found}"),
    )
    .unwrap();
    let folder = root.display().to_string();
    let options = if trusted {
        vec!["--allow-config-commands", folder.as_str()]
    } else {
        Vec::new()
    };
    let config = json!({
        "plugins": [{"manifest": "team.json", "version": "1.0.0"}],
        "rules": {
            "omnicaliber/no-em-dash": {},
            "team/check": {"severity": "warning"},
            "team/model": {}
        }
    });
    let client = Client::launch_with_options(name, &config, budgeted, &options);
    std::fs::write(client.root.join("draft.md"), "a bad \u{2014} day").unwrap();
    client
}

#[test]
fn a_budget_enables_worker_rules_that_call_models() {
    let mut client = worker_workspace("worker-models", true, true);
    let response = client.request(
        "tools/call",
        &json!({"name": "lint", "arguments": {"paths": ["draft.md"], "rules": ["team/model"]}}),
    );
    // This worker can't plan model calls, so its failure shows that it started.
    assert!(client.root.join("ran").exists(), "{response}");
    let result = &response["result"]["structuredContent"];
    assert!(
        result["errors"].to_string().contains("team/model"),
        "{response}"
    );
    assert_eq!(result["budget"]["spent_usd"], 0.0, "{response}");
}

#[test]
fn worker_rules_need_a_trusted_folder() {
    for trusted in [false, true] {
        let mut client = worker_workspace(&format!("workers-{trusted}"), trusted, false);
        let response = client.request(
            "tools/call",
            &json!({"name": "describe", "arguments": {"paths": ["draft.md"]}}),
        );
        let rules = response["result"]["structuredContent"]["files"][0]["rules"].clone();
        let rule = |id: &str| {
            let rules = rules.as_array().unwrap();
            rules.iter().find(|rule| rule["id"] == id).unwrap().clone()
        };
        assert_eq!(rule("team/check")["origin"], "rules");
        assert_eq!(rule("team/check")["configured_by"], json!(["rules"]));
        assert_eq!(rule("omnicaliber/no-em-dash")["origin"], "rules");
        assert_eq!(rule("team/check")["plugin"], "team 1.0.0", "{response}");
        assert_eq!(rule("team/check")["severity"], "warning", "{response}");
        assert_eq!(rule("team/check")["blocks"], false, "{response}");
        assert_eq!(rule("team/model")["services"], json!(["decision-model"]));
        let unavailable = rule("team/model")["unavailable"].to_string();
        assert!(unavailable.contains("--budget"), "{unavailable}");
        assert_eq!(unavailable.contains("--allow-config-commands"), !trusted);
        assert_eq!(rule("team/check")["locality"], "project");
        assert_eq!(rule("team/check")["unavailable"].is_null(), trusted);
        assert!(rule("omnicaliber/no-em-dash")["unavailable"].is_null());
        assert!(!client.root.join("ran").exists(), "describe starts nothing");

        // A trusted worker that calls models needs a budget, as it does on the
        // command line. A blocked one can't start, so its error says that instead.
        if trusted {
            for tool in ["lint", "fix"] {
                let response = client.request(
                    "tools/call",
                    &json!({"name": tool, "arguments": {"paths": ["draft.md"]}}),
                );
                assert_eq!(response["result"]["isError"], true, "{response}");
                let message = response.to_string();
                assert!(message.contains("team/model calls models"), "{message}");
                assert!(message.contains("--budget"), "{message}");
            }
            assert!(!client.root.join("ran").exists());
        }
        let mut rules = json!(["omnicaliber/no-em-dash", "team/check"]);
        if !trusted {
            rules = json!([]);
        }
        let response = client.request(
            "tools/call",
            &json!({"name": "lint", "arguments": {"paths": ["draft.md"], "rules": rules}}),
        );
        let result = &response["result"]["structuredContent"];
        assert_eq!(client.root.join("ran").exists(), trusted, "{response}");
        assert_eq!(result["incomplete"], !trusted, "{response}");
        let findings = result["findings"].as_array().unwrap();
        assert_eq!(findings.len(), if trusted { 2 } else { 1 }, "{response}");
        let errors = result["errors"].to_string();
        for rule in ["team/check", "team/model"] {
            assert_eq!(errors.contains(rule), !trusted, "{response}");
        }
        assert_eq!(errors.contains("--allow-config-commands"), !trusted);
        assert_eq!(result["skipped"], json!([]), "{response}");

        let fixed = client.fix(&json!({"paths": ["draft.md"], "rules": rules}));
        assert_eq!(client.root.join("ran").exists(), trusted);
        assert_eq!(fixed["incomplete"], !trusted, "{fixed}");
        assert_eq!(fixed["errors"] == json!([]), trusted, "{fixed}");
        let proposal = &fixed["files"][0]["proposal"];
        let expected = if trusted {
            "a good \u{2014} day"
        } else {
            "a bad \u{2014} day"
        };
        assert_eq!(proposal["proposed_content"], expected, "{fixed}");
    }
}

/// A rule that didn't run might be the one that a bare directive hides.
#[test]
fn bare_directives_stay_when_a_rule_is_left_out() {
    // Without trust `team/check` is blocked. With it, the fix passes leave out
    // `team/model`, and this worker fails when the finished text is checked.
    for trusted in [false, true] {
        let mut client = worker_workspace(&format!("bare-{trusted}"), trusted, trusted);
        let rule = if trusted { "team/model" } else { "team/check" };
        let config = json!({
            "plugins": [{"manifest": "team.json", "version": "1.0.0"}],
            "rules": {"omnicaliber/no-em-dash": {}, "omnicaliber/unused-suppression": {}, rule: {}}
        });
        let config = common::only(config).to_string();
        std::fs::write(client.root.join("omnicaliber.json"), config).unwrap();
        let text = "<!-- omnicaliber-disable-next-line -->\nA fine day.\n";
        std::fs::write(client.root.join("draft.md"), text).unwrap();
        let response = client.request(
            "tools/call",
            &json!({"name": "lint", "arguments": {"paths": ["draft.md"]}}),
        );
        let findings = &response["result"]["structuredContent"]["findings"];
        assert_eq!(*findings, json!([]), "{response}");
        let fixed = client.fix(&json!({"paths": ["draft.md"]}));
        let proposal = &fixed["files"][0]["proposal"];
        assert_eq!(proposal["proposed_content"], text, "{fixed}");
    }
}

#[test]
fn a_bare_directive_that_hides_a_linked_source_finding_stays() {
    let mut client = Client::new(
        "bare-linked",
        &common::only(json!({"rules": {
            "omnicaliber/no-em-dash": {},
            "omnicaliber/todo-date": {"options": {"today": "2026-12-10"}},
            "omnicaliber/unused-suppression": {}
        }})),
    );
    let text = "<!-- omnicaliber-disable-next-line -->\n<!-- TODO(2020-01-01): remove this -->\n";
    std::fs::write(client.root.join("a.md"), text).unwrap();
    let response = client.request(
        "tools/call",
        &json!({"name": "lint", "arguments": {"paths": ["a.md"]}}),
    );
    let result = &response["result"]["structuredContent"];
    assert_eq!(result["findings"], json!([]), "{response}");
    assert_eq!(result["incomplete"], false, "{response}");
    let fixed = client.fix(&json!({"paths": ["a.md"]}));
    let proposal = &fixed["files"][0]["proposal"];
    assert_eq!(proposal["proposed_content"], text, "{fixed}");
}

#[test]
fn a_cancelled_request_starts_no_more_workers() {
    // More files than `lint` checks at once, so cancelling it leaves some to start.
    let files: Vec<_> = (0..12).map(|index| format!("{index}.md")).collect();
    for (tool, at_once) in [("lint", 4), ("fix", 1)] {
        let mut client = worker_workspace(&format!("cancel-{tool}"), true, false);
        std::fs::write(
            client.root.join("worker.py"),
            "import pathlib, time\n\
             with pathlib.Path(__file__).with_name('ran').open('a') as log: log.write('x')\n\
             time.sleep(60)\n",
        )
        .unwrap();
        for name in &files {
            std::fs::write(client.root.join(name), "Text.\n").unwrap();
        }
        client.id += 1;
        let id = client.id;
        client.send(&json!({
            "jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": {"name": tool, "arguments": {
                "paths": files, "rules": ["team/check"]
            }}
        }));
        let ran = client.root.join("ran");
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while !ran.exists() {
            assert!(std::time::Instant::now() < deadline, "no worker started");
            std::thread::sleep(Duration::from_millis(20));
        }
        client.send(&json!({
            "jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": id}
        }));
        std::thread::sleep(Duration::from_secs(1));
        let started = std::fs::read_to_string(&ran).unwrap().len();
        assert!(
            started <= at_once,
            "{tool}: {started} workers for {at_once} files at once"
        );
    }
}

#[test]
fn docx_failures_retain_workspace_relative_identity() {
    let mut client = Client::launch(
        "docx-root",
        &json!({"rules": {"omnicaliber/image-visual-decision-model": {}}}),
        true,
    );
    std::fs::write(client.root.join("broken.docx"), b"invalid archive").unwrap();
    let response = client.request(
        "tools/call",
        &json!({
            "name": "lint", "arguments": {"paths": ["broken.docx"]}
        }),
    );
    let result = &response["result"]["structuredContent"];
    assert_eq!(result["incomplete"], true, "{response}");
    assert!(
        result["errors"]
            .as_array()
            .unwrap()
            .iter()
            .any(|error| error.as_str().unwrap().starts_with("broken.docx:")),
        "{response}"
    );
}

/// A workspace whose configuration names an OCR script that records each run.
#[cfg(unix)]
fn scripted_workspace(name: &str, trust: Option<&str>) -> Client {
    use std::os::unix::fs::PermissionsExt as _;
    let config = json!({
        "rules": {"omnicaliber/no-em-dash": {}},
        "extractors": {"image-ocr": {"backend": "command", "command": "./ocr.sh"}}
    });
    let root = std::env::temp_dir().join(format!("lint-mcp-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let folder = trust.map(|relative| root.join(relative).display().to_string());
    let options: Vec<&str> = folder
        .iter()
        .flat_map(|folder| ["--allow-config-commands", folder.as_str()])
        .collect();
    let client = Client::launch_with_options(name, &config, false, &options);
    let script = client.root.join("ocr.sh");
    std::fs::write(&script, "#!/bin/sh\n: >\"$(dirname \"$0\")/ran\"\nexit 1\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::write(
        client.root.join("scan.png"),
        include_bytes!("../../examples/embedded-images/pie-chart.png"),
    )
    .unwrap();
    std::fs::write(client.root.join("draft.md"), "a \u{2014} b").unwrap();
    client
}

#[cfg(unix)]
#[test]
fn configured_programs_need_a_trusted_folder() {
    let mut client = scripted_workspace("programs-blocked", None);
    let response = client.request(
        "tools/call",
        &json!({"name": "lint", "arguments": {"paths": ["scan.png", "draft.md"]}}),
    );
    let result = &response["result"]["structuredContent"];
    assert!(!client.root.join("ran").exists(), "{response}");
    assert_eq!(result["incomplete"], true, "{response}");
    let errors = result["errors"].as_array().unwrap();
    assert!(
        errors.iter().any(|error| {
            let error = error.as_str().unwrap();
            error.starts_with("scan.png: omnicaliber/no-em-dash")
                && error.contains("--allow-config-commands")
        }),
        "{response}"
    );
    // Rules that need no program still report.
    assert_eq!(result["findings"][0]["path"], "draft.md", "{response}");

    let fixed = client.fix(&json!({"paths": ["draft.md"]}));
    assert_eq!(fixed["incomplete"], false, "{fixed}");
    // `fix` takes only text today; keep it from starting the program if that changes.
    let refused = client.fix(&json!({"paths": ["scan.png"]}));
    assert_eq!(refused["incomplete"], true, "{refused}");
    assert!(!client.root.join("ran").exists());
    assert!(client.describes_itself_as_read_only());
}

/// A workspace whose `notes` files need an adapter that records each run.
fn adapted_workspace(name: &str, trusted: bool) -> Client {
    let root = std::env::temp_dir().join(format!("lint-mcp-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("notes.json"),
        json!({
            "protocol": 2, "id": "notes", "version": "1.0.0",
            "command": ["python3", "./adapter.py"],
            "adapters": {"text": {"provides": ["prose"], "options_schema": {"type": "object"}}}
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        root.join("adapter.py"),
        common::worker(
            "notes",
            "pathlib.Path(__file__).with_name('ran').touch()\n\
         s = r['source']\n\
         f = [{'text': s, 'span': {'start': 0, 'end': len(s.encode())}}]\n\
         result = {'snapshot': r['snapshot'], 'fragments': f}",
        ),
    )
    .unwrap();
    let folder = root.display().to_string();
    let options = if trusted {
        vec!["--allow-config-commands", folder.as_str()]
    } else {
        Vec::new()
    };
    let config = json!({
        "plugins": [{"manifest": "notes.json", "version": "1.0.0"}],
        "formats": {"notes": {"id": "notes/text", "options": {}}},
        "rules": {"omnicaliber/no-em-dash": {}, "omnicaliber/heading-increment": {}}
    });
    let client = Client::launch_with_options(name, &config, false, &options);
    std::fs::write(client.root.join("draft.notes"), "a \u{2014} b").unwrap();
    std::fs::write(client.root.join("draft.md"), "a \u{2014} b").unwrap();
    client
}

#[test]
fn adapters_need_a_trusted_folder() {
    for trusted in [false, true] {
        let mut client = adapted_workspace(&format!("adapter-{trusted}"), trusted);
        let paths = json!(["draft.notes", "draft.md"]);
        let response = client.request(
            "tools/call",
            &json!({"name": "lint", "arguments": {"paths": paths}}),
        );
        let result = &response["result"]["structuredContent"];
        assert_eq!(client.root.join("ran").exists(), trusted, "{response}");
        assert_eq!(result["incomplete"], !trusted, "{response}");
        let findings = result["findings"].as_array().unwrap();
        assert_eq!(findings.len(), if trusted { 2 } else { 1 }, "{response}");
        let errors = result["errors"].to_string();
        assert_eq!(
            errors.contains("omnicaliber/no-em-dash") && errors.contains("--allow-config-commands"),
            !trusted,
            "{response}"
        );
        // A rule that can't check the file is skipped whether or not the
        // adapter may run.
        assert!(
            result["skipped"].to_string().contains("heading-increment"),
            "{response}"
        );
        client.fix(&json!({"paths": ["draft.notes"]}));
        assert_eq!(client.root.join("ran").exists(), trusted);
    }
}

#[cfg(unix)]
#[test]
fn configured_programs_run_in_a_trusted_folder() {
    let mut client = scripted_workspace("programs-trusted", Some(""));
    let response = client.request(
        "tools/call",
        &json!({"name": "lint", "arguments": {"paths": ["scan.png"]}}),
    );
    assert!(client.root.join("ran").exists(), "{response}");
    assert!(!client.describes_itself_as_read_only());
    let tools = client.request("tools/list", &json!({}));
    for tool in tools["result"]["tools"].as_array().unwrap() {
        let name = tool["name"].as_str().unwrap();
        assert_eq!(
            tool["description"]
                .as_str()
                .unwrap()
                .contains("can modify files"),
            ["lint", "fix"].contains(&name),
            "{tool}"
        );
    }
}

#[test]
fn servers_say_at_launch_that_the_default_rules_apply() {
    let workspace = tempfile::tempdir().unwrap();
    for command in ["mcp", "server"] {
        let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .args([command, "--root"])
            .arg(workspace.path())
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("using the default rules"),
            "{command}: {stderr}"
        );
        assert!(output.stdout.is_empty(), "{command}: {output:?}");
    }
}

/// The trust decision must use the parent directory that supplied the configuration.
#[cfg(unix)]
#[test]
fn a_parent_configuration_applies_and_needs_its_own_trust() {
    for (name, trust, runs) in [
        ("parent-blocked", "app", false),
        ("parent-trusted", "", true),
    ] {
        let project = scripted_workspace(name, None);
        let app = project.root.join("app");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::create_dir_all(project.root.join(".git")).unwrap();
        for file in ["scan.png", "draft.md"] {
            std::fs::copy(project.root.join(file), app.join(file)).unwrap();
        }
        let folder = project.root.join(trust);
        let options = ["--allow-config-commands", folder.to_str().unwrap()];
        let mut client = Client::start(app, &options);
        let response = client.request(
            "tools/call",
            &json!({"name": "lint", "arguments": {"paths": ["scan.png", "draft.md"]}}),
        );
        assert_eq!(project.root.join("ran").exists(), runs, "{response}");
        let result = &response["result"]["structuredContent"];
        assert_eq!(
            result["errors"]
                .to_string()
                .contains("--allow-config-commands"),
            !runs,
            "{response}"
        );
        assert_eq!(result["findings"][0]["path"], "draft.md", "{response}");
    }
}

#[test]
fn relative_trusted_folders_fail_at_launch() {
    for folder in [".", "~/work"] {
        let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .args(["mcp", "--allow-config-commands", folder])
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&output.stderr).contains("use an absolute path"));
    }
}

#[test]
fn unknown_extensions_fail_and_other_files_still_report() {
    let mut client = Client::new(
        "unknown-extension",
        &json!({"rules": {"omnicaliber/no-em-dash": {}}}),
    );
    std::fs::write(client.root.join("a.tex"), "a — b").unwrap();
    std::fs::write(client.root.join("b.md"), "a — b").unwrap();
    for tool in ["lint", "fix"] {
        let response = client.request(
            "tools/call",
            &json!({"name": tool, "arguments": {"paths": ["a.tex", "b.md"]}}),
        );
        let result = &response["result"]["structuredContent"];
        assert_eq!(result["incomplete"], true, "{response}");
        let errors = result["errors"].as_array().unwrap();
        assert_eq!(errors.len(), 1, "{response}");
        assert!(errors[0].to_string().contains("a.tex: "), "{response}");
        assert!(errors[0].to_string().contains("`.tex`"), "{response}");
        let findings = result["findings"].as_array().unwrap();
        assert_eq!(findings.len(), 1, "{response}");
        assert_eq!(findings[0]["path"], "b.md");

        let response = client.request(
            "tools/call",
            &json!({"name": tool, "arguments": {"paths": ["missing.tex"]}}),
        );
        let errors = response["result"]["structuredContent"]["errors"].to_string();
        assert!(
            errors.contains("missing.tex") && !errors.contains("extension"),
            "{response}"
        );
    }
}

#[test]
fn tools_report_text_that_prose_rules_did_not_read() {
    let mut client = Client::new(
        "unread-text",
        &json!({"rules": {"omnicaliber/no-em-dash": {}}}),
    );
    std::fs::write(client.root.join("a.md"), "!!! note\n\n    Body text\n").unwrap();
    for tool in ["lint", "fix"] {
        let response = client.request(
            "tools/call",
            &json!({"name": tool, "arguments": {"paths": ["a.md"]}}),
        );
        let result = &response["result"]["structuredContent"];
        assert_eq!(result["incomplete"], false, "{response}");
        assert_eq!(result["unread"].as_array().unwrap().len(), 1, "{response}");
        assert_eq!(result["unread"][0]["path"], "a.md");
        assert_eq!(result["unread"][0]["line"], 3);
    }
}

#[test]
fn fix_checks_links_to_a_heading_that_another_proposal_renames() {
    let mut client = Client::new(
        "renamed-heading",
        &json!({
            "project": "references.json",
            "rules": {
                "omnicaliber/preferred-terms": {"options": {"terms": {"utilize": "use"}}},
                "omnicaliber/references-exist": {},
            }
        }),
    );
    let docs = client.root.join("docs");
    std::fs::create_dir_all(&docs).unwrap();
    std::fs::write(
        client.root.join("references.json"),
        json!({"projects": [
            {"name": "docs", "root": "docs", "revision": "test", "heading_anchors": "gfm"}
        ]})
        .to_string(),
    )
    .unwrap();
    std::fs::write(docs.join("guide.md"), "# How to utilize it\n").unwrap();
    std::fs::write(
        docs.join("index.md"),
        "[old](guide.md#how-to-utilize-it) and [new](guide.md#how-to-use-it)\n",
    )
    .unwrap();
    for paths in [
        ["docs/guide.md", "docs/index.md"],
        ["docs/index.md", "docs/guide.md"],
    ] {
        let result = client.fix(&json!({"paths": paths, "unsafe_fixes": true}));
        assert_eq!(result["incomplete"], false, "{result}");
        let files = result["files"].as_array().unwrap();
        let listed: Vec<_> = files.iter().map(|file| &file["path"]).collect();
        assert_eq!(listed, paths, "{result}");
        let findings = result["findings"].as_array().unwrap();
        assert_eq!(findings.len(), 1, "{result}");
        assert_eq!(findings[0]["path"], "docs/index.md");
        let message = findings[0]["message"].as_str().unwrap();
        assert!(message.contains("how-to-utilize-it"), "{result}");
    }
}

#[test]
fn protected_rule_reports_the_comment_and_the_violation() {
    let mut client = Client::new(
        "protected",
        &common::only(json!({"rules":{
            "omnicaliber/no-em-dash":{"allow_inline_suppression":false}
        }})),
    );
    std::fs::write(
        client.root.join("draft.md"),
        "<!-- omnicaliber-disable: fixture -->\na — b",
    )
    .unwrap();
    let response = client.request(
        "tools/call",
        &json!({"name":"lint","arguments":{"paths":["draft.md"]}}),
    );
    let result = &response["result"]["structuredContent"];
    assert_eq!(result["incomplete"], false, "{response}");
    assert_eq!(
        result["findings"][0]["rule"], "omnicaliber/forbidden-suppression",
        "{response}"
    );
    assert_eq!(result["findings"][1]["rule"], "omnicaliber/no-em-dash");
}
