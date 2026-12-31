//! The language server over stdio: startup, plugin rules, and cancellation.
#![allow(clippy::unwrap_used, reason = "test fixtures")]

#[path = "../../tests/common/mod.rs"]
mod common;
mod hosts;

use hosts::Client;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// Reports each `bad` and counts its starts. For `slow`, it outlives the test.
const WORKER: &str = "
here = pathlib.Path(__file__).parent
text = r['prose']['text']
with open(here / 'started', 'a') as log: log.write('x')
if 'slow' in text:
    time.sleep(60)
found = [i for i in range(len(text)) if text.startswith('bad', i)]
span = lambda i: {'start': len(text[:i].encode()), 'end': len(text[:i + 3].encode())}
result = {'findings': [{'message': 'bad word', 'location': {'kind': 'prose', 'span': span(i)}} for i in found]}
";

/// Reports how many headings the `terms` source has, at the last one.
const COUNT_TERMS: &str = "
keys = ('identity', 'capability', 'snapshot')
inputs = {name: {key: facts[key] for key in keys} for name, facts in r['inputs'].items()}
terms = r['inputs']['terms']
last = terms['headings'][-1]
at = [{'input': 'terms', 'identity': terms['identity'], 'fact': last['id']}]
found = [{'message': f\"{len(terms['headings'])} terms\", 'facts': at}]
result = {'findings': found, 'inputs': inputs}
";

/// A workspace whose one plugin rule runs `worker`.
fn workspace(worker: &str, rule: &Value, extra: &Value) -> (tempfile::TempDir, PathBuf) {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let mut config = json!({
        "plugins": [{"manifest": "team.json", "version": "1.0.0"}],
        "rules": {"team/check": {}, "omnicaliber/no-em-dash": {}},
    });
    for (key, value) in extra.as_object().unwrap() {
        config[key] = value.clone();
    }
    let mut rule = rule.clone();
    rule["options_schema"] = json!({"type": "object"});
    let manifest = json!({
        "protocol": 2, "id": "team", "version": "1.0.0",
        "command": ["python3", "./worker.py"], "rules": {"check": rule},
    });
    std::fs::write(
        root.join("omnicaliber.json"),
        common::only(config).to_string(),
    )
    .unwrap();
    std::fs::write(root.join("team.json"), manifest.to_string()).unwrap();
    std::fs::write(root.join("worker.py"), common::worker("team", worker)).unwrap();
    (directory, root)
}

fn prose_workspace() -> (tempfile::TempDir, PathBuf) {
    workspace(WORKER, &json!({"requires": ["prose"]}), &json!({}))
}

fn trusting(root: &Path) -> Client {
    let folder = root.display().to_string();
    Client::launch(root, &["--allow-config-commands", &folder], root)
}

#[test]
fn local_server_resolves_relative_workspace_without_cache_writes() {
    let launch = tempfile::tempdir().unwrap();
    let root = launch.path().join("workspace");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(
        root.join("omnicaliber.json"),
        json!({"rules": {"omnicaliber/no-em-dash": {"severity": "warning"}}}).to_string(),
    )
    .unwrap();
    let options = ["--root", "workspace"];
    let mut client = Client::launch(&root, &options, launch.path());
    client.open("draft.md", "a — b");
    let items = client.diagnostics("draft.md");
    assert!(
        items
            .iter()
            .any(|item| item["code"] == "omnicaliber/no-em-dash" && item["severity"] == 2),
        "{items:?}"
    );
    client.shut_down();
    assert!(!root.join(".omnicaliber-cache").exists());
    assert!(!launch.path().join(".omnicaliber-cache").exists());
}

#[test]
fn blocked_rules_are_named_once_and_add_no_diagnostics() {
    let (_directory, root) = prose_workspace();
    let mut client = Client::launch(&root, &[], &root);
    for name in ["a.md", "b.md"] {
        client.open(name, "bad — day");
        assert_eq!(client.codes(name), ["omnicaliber/no-em-dash"]);
    }
    client.change("a.md", "bad day");
    assert_eq!(client.codes("a.md"), [""; 0]);
    assert_eq!(client.warnings.len(), 1, "{:?}", client.warnings);
    assert!(client.warnings[0].contains("team/check"));
    assert!(client.warnings[0].contains("--allow-config-commands"));
    assert_eq!(client.starts(), 0);

    // Nothing is blocked once the rule is off, so enabling it warns again.
    let path = root.join("omnicaliber.json");
    let enabled = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, r#"{"rules": {"omnicaliber/no-em-dash": {}}}"#).unwrap();
    client.codes("a.md");
    client.codes("b.md");
    assert_eq!(client.warnings.len(), 1);
    std::fs::write(&path, enabled).unwrap();
    client.codes("a.md");
    assert_eq!(client.warnings.len(), 2);
    client.shut_down();
}

/// Each rule here needs a type that the front matter might declare.
#[test]
fn malformed_mdx_is_one_error_however_many_rules_need_a_type() {
    let (_directory, root) = prose_workspace();
    let config = json!({
        "plugins": [{"manifest": "team.json", "version": "1.0.0"}],
        "facets": {"genre": {"signals": [
            {"type": "genre/email@1", "front_matter": ["email"]},
        ]}},
        "rules": {
            "team/check": {},
            "omnicaliber/no-em-dash": {"requires": "genre/email@1"},
            "omnicaliber/repeated-sentence": {"requires": "genre/email@1"},
        },
    });
    std::fs::write(root.join("omnicaliber.json"), config.to_string()).unwrap();
    let mut client = trusting(&root);
    client.open("a.mdx", "text <Foo bar={\n");
    let items = client.diagnostics("a.mdx");
    assert_eq!(items.len(), 1, "{items:#?}");
    assert!(
        items[0]["message"]
            .as_str()
            .unwrap()
            .contains("invalid MDX"),
        "{items:?}"
    );
    client.shut_down();
}

#[test]
fn a_focused_comparison_links_to_the_unsaved_peer_in_utf16() {
    let (_directory, root) = prose_workspace();
    let side = |file: &str| json!({"file":file,"select":{"pattern":"GET (/[ab])"}});
    let config = json!({"rules": {"omnicaliber/name-sets": {"options": {"comparisons": [{
        "left": side("a.md"), "relation":"equal", "right":side("app.ts")
    }]}}}});
    std::fs::write(root.join("omnicaliber.json"), config.to_string()).unwrap();
    std::fs::write(root.join("app.ts"), "// GET /a").unwrap();
    let mut client = Client::launch(&root, &[], &root);
    client.open("app.ts", "// GET /a\n// 😀 GET /b");
    client.open("a.md", "GET /a");
    let items = client.diagnostics("a.md");
    let location = &items[0]["relatedInformation"][0]["location"];
    assert_eq!(location["uri"], client.uri("app.ts"), "{items:?}");
    assert_eq!(
        location["range"],
        json!({"start":{"line":1,"character":10},"end":{"line":1,"character":12}})
    );
    client.shut_down();
}

/// The command line reports the skips, but the editor doesn't show them.
#[test]
fn a_malformed_buffer_shows_its_error_when_every_rule_is_skipped() {
    let (_directory, root) = prose_workspace();
    std::fs::write(
        root.join("omnicaliber.json"),
        r#"{"rules": {"omnicaliber/no-em-dash": {}}}"#,
    )
    .unwrap();
    let mut client = Client::launch(&root, &[], &root);
    client.open("a.yaml", "a: !var x\n");
    let items = client.diagnostics("a.yaml");
    assert_eq!(items.len(), 1, "{items:?}");
    let message = items[0]["message"].as_str().unwrap();
    assert!(message.contains("invalid YAML at line 1"), "{message}");
    client.open("b.yaml", "a: x\n");
    assert_eq!(client.codes("b.yaml"), [""; 0]);
    client.shut_down();
}

#[test]
fn a_malformed_buffer_shows_its_error_outside_name_set_comparisons() {
    let (_directory, root) = prose_workspace();
    let config = json!({"rules": {"omnicaliber/name-sets": {"options": {"comparisons": [{
        "left": {"file": "left.md", "select": {"pattern": "(alpha)"}},
        "relation": "equal",
        "right": {"file": "right.md", "select": {"pattern": "(alpha)"}}
    }]}}}});
    std::fs::write(root.join("omnicaliber.json"), config.to_string()).unwrap();
    let mut client = Client::launch(&root, &[], &root);
    client.open("a.yaml", "a: !var x\n");
    let items = client.diagnostics("a.yaml");
    assert_eq!(items.len(), 1, "{items:?}");
    let message = items[0]["message"].as_str().unwrap();
    assert!(message.contains("invalid YAML at line 1"), "{message}");
    client.shut_down();
}

#[test]
fn a_mistake_in_a_directive_is_marked_at_the_wrong_word() {
    let (_directory, root) = prose_workspace();
    let mut client = Client::launch(&root, &[], &root);
    client.open("a.md", "Text.\n\n<!-- omnicaliber-enabel -->\n");
    let items = client.diagnostics("a.md");
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(
        items[0]["range"],
        json!({"start": {"line": 2, "character": 5}, "end": {"line": 2, "character": 23}})
    );
    client.shut_down();
}

#[test]
fn rules_that_need_a_service_are_named_once_and_add_no_diagnostics() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let configure = |rules: &Value| {
        let config = json!({"rules": rules}).to_string();
        std::fs::write(root.join("omnicaliber.json"), config).unwrap();
    };
    configure(&json!({"omnicaliber/no-em-dash": {}, "omnicaliber/unslop-decision-model": {}}));
    let mut client = Client::launch(&root, &[], &root);
    // The rule can't check this file anyway.
    client.open("data.json", "{}");
    client.diagnostics("data.json");
    assert!(client.warnings.is_empty(), "{:?}", client.warnings);

    for name in ["a.md", "b.md"] {
        client.open(name, "a — day");
        assert_eq!(client.codes(name), ["omnicaliber/no-em-dash"]);
    }
    client.change("a.md", "a day");
    assert_eq!(client.codes("a.md"), [""; 0]);
    assert_eq!(client.warnings.len(), 1, "{:?}", client.warnings);
    assert!(
        client.warnings[0]
            .contains("didn't run omnicaliber/unslop-decision-model (needs a decision model),")
    );

    configure(&json!({"omnicaliber/url-reachability": {}}));
    client.codes("a.md");
    client.codes("b.md");
    assert_eq!(client.warnings.len(), 2, "{:?}", client.warnings);
    assert!(
        client.warnings[1]
            .contains("didn't run omnicaliber/url-reachability (needs URL retrieval),")
    );

    // A rule that compares files needs a run over all of them.
    let manifest = json!({"protocol": 2, "id": "team", "version": "1.0.0",
    "command": ["missing-program"], "rules": {"compare": {
        "sets": {"all": {"requires": ["source"]}}, "options_schema": {"type": "object"},
    }}});
    std::fs::write(root.join("team.json"), manifest.to_string()).unwrap();
    let config = json!({
        "plugins": [{"manifest": "team.json", "version": "1.0.0"}],
        "rules": {"team/compare": {"sets": {"all": {"files": ["*.json"]}}}},
    });
    std::fs::write(root.join("omnicaliber.json"), config.to_string()).unwrap();
    assert_eq!(client.codes("a.md"), [""; 0]);
    assert_eq!(client.warnings.len(), 3, "{:?}", client.warnings);
    assert!(client.warnings[2].contains("didn't run team/compare (compares several files),"));

    // Signals decide the type of one buffer. Only a model could decide the other.
    let config = json!({
        "facets": {"genre": {
            "question": "What kind of document is this?",
            "signals": [{"type": "genre/email@1", "filenames": ["a.md"]}],
        }},
        "rules": {"omnicaliber/no-em-dash": {"requires": "genre/email@1"}},
    });
    std::fs::write(root.join("omnicaliber.json"), config.to_string()).unwrap();
    client.change("a.md", "a — day");
    assert_eq!(client.codes("a.md"), ["omnicaliber/no-em-dash"]);
    assert_eq!(client.warnings.len(), 3, "{:?}", client.warnings);
    assert_eq!(client.codes("b.md"), [""; 0]);
    assert_eq!(client.warnings.len(), 4, "{:?}", client.warnings);
    assert!(
        client.warnings[3].contains("didn't run omnicaliber/no-em-dash (needs a decision model),")
    );
    client.shut_down();
}

#[test]
fn trusted_worker_rules_read_the_open_buffer() {
    let (_directory, root) = prose_workspace();
    std::fs::write(root.join("draft.md"), "on disk").unwrap();
    let mut client = trusting(&root);
    client.open("draft.md", "é bad");
    let items = client.diagnostics("draft.md");
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["code"], "team/check");
    assert_eq!(
        items[0]["range"],
        json!({"start": {"line": 0, "character": 2}, "end": {"line": 0, "character": 5}})
    );
    assert!(client.warnings.is_empty(), "{:?}", client.warnings);
    client.shut_down();
}

#[test]
fn edits_and_cancellations_stop_running_workers() {
    let (_directory, root) = prose_workspace();
    let mut client = trusting(&root);
    let began = Instant::now();
    client.open("draft.md", "slow");

    let stale = client.pull("draft.md");
    client.wait_for_start(1);
    // Other documents don't wait for the slow one.
    client.open("other.md", "bad");
    assert_eq!(client.codes("other.md"), ["team/check"]);
    client.change("draft.md", "slow bad");
    let error = client.response(stale).unwrap_err();
    assert_eq!(error.code, lsp_server::ErrorCode::ServerCancelled as i32);
    assert_eq!(error.data, Some(json!({"retriggerRequest": true})));

    let cancelled = client.pull("draft.md");
    client.wait_for_start(3);
    client.notify("$/cancelRequest", &json!({"id": cancelled}));
    let error = client.response(cancelled).unwrap_err();
    assert_eq!(error.code, lsp_server::ErrorCode::RequestCanceled as i32);

    client.change("draft.md", "bad");
    assert_eq!(client.codes("draft.md"), ["team/check"]);

    // Shutting down doesn't wait for a slow worker either.
    client.change("draft.md", "slow");
    let running = client.pull("draft.md");
    client.wait_for_start(5);
    let shutdown = client.start("shutdown", &Value::Null);
    assert!(client.response(running).is_err());
    client.response(shutdown).unwrap();
    client.notify("exit", &Value::Null);
    assert!(client.child.wait().unwrap().success());
    assert!(began.elapsed() < Duration::from_secs(60));
}

#[test]
fn named_sources_use_open_buffers_and_refresh_other_documents() {
    let rule = json!({
        "requires": ["omnicaliber/fact-inputs@1"],
        "inputs": {
            "primary": {"capability": "omnicaliber/headings@1"},
            "terms": {"capability": "omnicaliber/headings@1", "source": "terms"},
        },
    });
    let (_directory, root) = workspace(
        COUNT_TERMS,
        &rule,
        &json!({"rules": {"team/check": {}}, "sources": {"terms": "terms.md"}}),
    );
    std::fs::write(root.join("terms.md"), "# One\n").unwrap();
    let mut client = trusting(&root);
    // The finding is in another file, which its message names.
    let terms = root.join("terms.md").display().to_string();
    let message = |items: Vec<Value>| {
        assert_eq!(items[0]["range"]["end"], json!({"line": 0, "character": 0}));
        let message = items[0]["message"].as_str().unwrap();
        message.strip_prefix(&terms).unwrap().to_owned()
    };
    client.open("draft.md", "# Draft\n");
    assert_eq!(message(client.diagnostics("draft.md")), ":1:1: 1 terms");
    let before = client.refreshes;
    client.open("terms.md", "# One\n\n## Two\n");
    assert_eq!(message(client.diagnostics("draft.md")), ":3:1: 2 terms");
    assert!(client.refreshes > before);
    client.shut_down();
}

#[test]
fn protected_rule_reports_the_comment_and_the_violation() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("omnicaliber.json"),
        common::only(json!({"rules":{
            "omnicaliber/no-em-dash":{"allow_inline_suppression":false}
        }}))
        .to_string(),
    )
    .unwrap();
    let mut client = Client::launch(root.path(), &[], root.path());
    client.open("draft.md", "<!-- omnicaliber-disable: fixture -->\na — b");
    let items = client.diagnostics("draft.md");
    for id in [
        "omnicaliber/forbidden-suppression",
        "omnicaliber/no-em-dash",
    ] {
        assert!(items.iter().any(|item| item["code"] == id), "{items:?}");
    }
    client.shut_down();
}
