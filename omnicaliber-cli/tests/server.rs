//! The language server over stdio: startup, plugin rules, and cancellation.
#![allow(clippy::unwrap_used, reason = "test fixtures")]

#[path = "../../tests/common/mod.rs"]
mod common;

use serde_json::{Value, json};
use std::{
    io::{BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{Receiver, channel},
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

struct Client {
    child: Child,
    stdin: ChildStdin,
    messages: Receiver<lsp_server::Message>,
    warnings: Vec<String>,
    refreshes: usize,
    root: PathBuf,
    id: i32,
}

impl Client {
    fn launch(root: &Path, options: &[&str], launch: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(launch)
            .arg("server")
            .args(options)
            .env_remove("OPENROUTER_API_KEY")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let (sender, messages) = channel();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            while let Ok(Some(message)) = lsp_server::Message::read(&mut reader) {
                if sender.send(message).is_err() {
                    break;
                }
            }
        });
        let mut client = Self {
            stdin: child.stdin.take().unwrap(),
            child,
            messages,
            warnings: Vec::new(),
            refreshes: 0,
            root: root.to_path_buf(),
            id: 0,
        };
        let capabilities = json!({"workspace": {"diagnostics": {"refreshSupport": true}}});
        client
            .request("initialize", &json!({"capabilities": capabilities}))
            .unwrap();
        client.notify("initialized", &json!({}));
        client
    }

    fn send(&mut self, message: &Value) {
        let body = message.to_string();
        write!(self.stdin, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    }

    fn notify(&mut self, method: &str, params: &Value) {
        self.send(&json!({"jsonrpc": "2.0", "method": method, "params": params}));
    }

    fn start(&mut self, method: &str, params: &Value) -> i32 {
        self.id += 1;
        self.send(&json!({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params}));
        self.id
    }

    /// The response to `id`. Records the warnings and refreshes before it.
    fn response(&mut self, id: i32) -> Result<Value, lsp_server::ResponseError> {
        loop {
            match self.messages.recv_timeout(Duration::from_secs(30)).unwrap() {
                lsp_server::Message::Response(response) if response.id == id.into() => {
                    return response.response_result;
                }
                lsp_server::Message::Notification(message)
                    if message.method == "window/showMessage" =>
                {
                    self.warnings
                        .push(message.params["message"].as_str().unwrap().to_owned());
                }
                lsp_server::Message::Request(request)
                    if request.method == "workspace/diagnostic/refresh" =>
                {
                    self.refreshes += 1;
                }
                message => panic!("{message:?}"),
            }
        }
    }

    fn request(
        &mut self,
        method: &str,
        params: &Value,
    ) -> Result<Value, lsp_server::ResponseError> {
        let id = self.start(method, params);
        self.response(id)
    }

    fn uri(&self, name: &str) -> String {
        format!("file://{}", self.root.join(name).display())
    }

    fn open(&mut self, name: &str, text: &str) {
        let uri = self.uri(name);
        self.notify(
            "textDocument/didOpen",
            &json!({"textDocument": {"uri": uri, "languageId": "", "version": 1, "text": text}}),
        );
    }

    fn change(&mut self, name: &str, text: &str) {
        let uri = self.uri(name);
        self.notify(
            "textDocument/didChange",
            &json!({"textDocument": {"uri": uri, "version": 2}, "contentChanges": [{"text": text}]}),
        );
    }

    fn pull(&mut self, name: &str) -> i32 {
        let uri = self.uri(name);
        self.start(
            "textDocument/diagnostic",
            &json!({"textDocument": {"uri": uri}}),
        )
    }

    fn diagnostics(&mut self, name: &str) -> Vec<Value> {
        let id = self.pull(name);
        let report = self.response(id).unwrap();
        report["items"].as_array().unwrap().clone()
    }

    fn codes(&mut self, name: &str) -> Vec<String> {
        self.diagnostics(name)
            .iter()
            .map(|item| item["code"].as_str().unwrap_or("error").to_owned())
            .collect()
    }

    /// Wait for the worker's next start.
    fn wait_for_start(&self, count: usize) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while self.starts() < count {
            assert!(Instant::now() < deadline, "the worker never started");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn starts(&self) -> usize {
        std::fs::read(self.root.join("started")).map_or(0, |log| log.len())
    }

    fn shut_down(mut self) {
        self.request("shutdown", &Value::Null).unwrap();
        self.notify("exit", &Value::Null);
        assert!(self.child.wait().unwrap().success());
    }
}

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
    std::fs::write(root.join("omnicaliber.json"), config.to_string()).unwrap();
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
fn local_server_accepts_host_options_without_credentials_or_cache_writes() {
    let launch = tempfile::tempdir().unwrap();
    let root = launch.path().join("workspace");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(
        root.join("omnicaliber.json"),
        json!({"rules": {"omnicaliber/no-em-dash": {"severity": "warning"}}}).to_string(),
    )
    .unwrap();
    let options = [
        "--cache-dir",
        "cache",
        "--root",
        "workspace",
        "--env-file",
        "missing.env",
    ];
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
    assert!(!root.join("cache").exists());
    assert!(!launch.path().join("cache").exists());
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
    configure(&json!({"omnicaliber/no-em-dash": {}, "omnicaliber/unslop-jev": {}}));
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
    assert!(client.warnings[0].contains("didn't run omnicaliber/unslop-jev,"));

    configure(&json!({"omnicaliber/url-reachability": {}}));
    client.codes("a.md");
    client.codes("b.md");
    assert_eq!(client.warnings.len(), 2, "{:?}", client.warnings);
    assert!(client.warnings[1].contains("didn't run omnicaliber/url-reachability,"));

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
    assert!(client.warnings[2].contains("didn't run team/compare,"));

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
    assert!(client.warnings[3].contains("didn't run omnicaliber/no-em-dash,"));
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
