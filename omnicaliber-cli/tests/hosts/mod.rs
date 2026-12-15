//! The hosts that keep running: watch mode, MCP, and the language server.
#![allow(
    dead_code,
    reason = "each integration binary uses a subset of these helpers"
)]

use serde_json::{Value, json};
use std::{
    io::{BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{Receiver, channel},
    time::{Duration, Instant},
};

/// A process that ends with the test.
pub(crate) struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Start a command and collect the JSON documents that it prints.
pub(crate) fn stream(mut command: Command) -> (Running, Receiver<Value>) {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    let output = BufReader::new(child.stdout.take().unwrap());
    let (sender, receiver) = channel();
    std::thread::spawn(move || {
        for value in serde_json::Deserializer::from_reader(output).into_iter::<Value>() {
            if sender.send(value.unwrap()).is_err() {
                break;
            }
        }
    });
    (Running(child), receiver)
}

/// `omnicaliber mcp` over stdio.
pub(crate) struct Server {
    running: Running,
    output: Receiver<Value>,
    id: u64,
}

impl Server {
    pub(crate) fn start(root: &Path) -> Self {
        let root = root.to_str().unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        command.args(["mcp", "--root", root, "--allow-config-commands", root]);
        // The server must not depend on where it starts.
        command.current_dir(std::env::temp_dir());
        let (running, output) = stream(command);
        let mut server = Self {
            running,
            output,
            id: 0,
        };
        server.request(
            "initialize",
            &json!({"protocolVersion": "2025-11-25", "capabilities": {},
                "clientInfo": {"name": "test", "version": "1"}}),
        );
        server.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        server
    }

    fn send(&mut self, value: &Value) {
        writeln!(self.running.0.stdin.as_mut().unwrap(), "{value}").unwrap();
    }

    fn request(&mut self, method: &str, params: &Value) -> Value {
        self.id += 1;
        self.send(&json!({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params}));
        loop {
            let value = self.output.recv_timeout(Duration::from_secs(60)).unwrap();
            if value["id"] == self.id {
                return value["result"].clone();
            }
        }
    }

    pub(crate) fn call(&mut self, tool: &str, arguments: &Value) -> Value {
        let result = self.request("tools/call", &json!({"name": tool, "arguments": arguments}));
        assert_ne!(result["isError"], true, "{result}");
        result["structuredContent"].clone()
    }
}

/// `omnicaliber server` over stdio.
pub(crate) struct Client {
    pub(crate) child: Child,
    stdin: ChildStdin,
    messages: Receiver<lsp_server::Message>,
    pub(crate) warnings: Vec<String>,
    pub(crate) refreshes: usize,
    root: PathBuf,
    id: i32,
}

impl Client {
    pub(crate) fn launch(root: &Path, options: &[&str], launch: &Path) -> Self {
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

    pub(crate) fn notify(&mut self, method: &str, params: &Value) {
        self.send(&json!({"jsonrpc": "2.0", "method": method, "params": params}));
    }

    pub(crate) fn start(&mut self, method: &str, params: &Value) -> i32 {
        self.id += 1;
        self.send(&json!({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params}));
        self.id
    }

    /// The response to `id`. Records the warnings and refreshes before it.
    pub(crate) fn response(&mut self, id: i32) -> Result<Value, lsp_server::ResponseError> {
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

    pub(crate) fn request(
        &mut self,
        method: &str,
        params: &Value,
    ) -> Result<Value, lsp_server::ResponseError> {
        let id = self.start(method, params);
        self.response(id)
    }

    pub(crate) fn uri(&self, name: &str) -> String {
        format!("file://{}", self.root.join(name).display())
    }

    pub(crate) fn open(&mut self, name: &str, text: &str) {
        let uri = self.uri(name);
        self.notify(
            "textDocument/didOpen",
            &json!({"textDocument": {"uri": uri, "languageId": "", "version": 1, "text": text}}),
        );
    }

    pub(crate) fn change(&mut self, name: &str, text: &str) {
        let uri = self.uri(name);
        self.notify(
            "textDocument/didChange",
            &json!({"textDocument": {"uri": uri, "version": 2}, "contentChanges": [{"text": text}]}),
        );
    }

    pub(crate) fn pull(&mut self, name: &str) -> i32 {
        let uri = self.uri(name);
        self.start(
            "textDocument/diagnostic",
            &json!({"textDocument": {"uri": uri}}),
        )
    }

    pub(crate) fn diagnostics(&mut self, name: &str) -> Vec<Value> {
        let id = self.pull(name);
        let report = self.response(id).unwrap();
        report["items"].as_array().unwrap().clone()
    }

    pub(crate) fn codes(&mut self, name: &str) -> Vec<String> {
        self.diagnostics(name)
            .iter()
            .map(|item| item["code"].as_str().unwrap_or("error").to_owned())
            .collect()
    }

    /// Wait for the worker's next start.
    pub(crate) fn wait_for_start(&self, count: usize) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while self.starts() < count {
            assert!(Instant::now() < deadline, "the worker never started");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    pub(crate) fn starts(&self) -> usize {
        std::fs::read(self.root.join("started")).map_or(0, |log| log.len())
    }

    pub(crate) fn shut_down(mut self) {
        self.request("shutdown", &Value::Null).unwrap();
        self.notify("exit", &Value::Null);
        assert!(self.child.wait().unwrap().success());
    }
}

/// Unknown extensions can supply source only. These fixtures have one action per file.
pub(crate) fn source_actions() -> Value {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/file-sets");
    let script = r#"import sys
sys.path.insert(0, sys.argv[1])
from rules import FileSetRule, Incomplete, Worker, compare_actions

def collect(member, options):
    prefix, marker, rest = member.source.partition("uses: ")
    if marker:
        ref = rest.strip()
        action, separator, version = ref.partition("@")
        if not separator:
            yield Incomplete(f"{ref!r} has no version")
            return
        start = len(prefix + marker)
        yield member.source_fact(start, start + len(ref), [action, version])

Worker("project", "1.0.0", {"one-action-version": FileSetRule(collect, compare_actions)}).serve()
"#;
    json!({
        "protocol": 2, "id": "project", "version": "1.0.0",
        "command": ["python3", "-c", script, example],
        "rules": {"one-action-version": {
            "sets": {"workflows": {"requires": ["source"]}},
            "options_schema": {"type": "object"}
        }}
    })
}
