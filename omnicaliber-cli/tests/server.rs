//! Server startup and workspace configuration over stdio.
#![allow(clippy::unwrap_used, reason = "test fixtures")]

use serde_json::json;
use std::io::{Cursor, Write};
use std::process::{Command, Stdio};

#[test]
fn local_server_accepts_host_options_without_credentials_or_cache_writes() {
    let launch = tempfile::tempdir().unwrap();
    let root = launch.path().join("workspace");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(
        root.join("omnicaliber.json"),
        json!({
            "rules": {"omnicaliber/no-em-dash": {"severity": "warning"}}
        })
        .to_string(),
    )
    .unwrap();
    let uri = format!("file://{}", root.join("draft.md").display());
    let mut child = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .current_dir(launch.path())
        .args([
            "server",
            "--cache-dir",
            "cache",
            "--root",
            "workspace",
            "--env-file",
            "missing.env",
        ])
        .env_remove("OPENROUTER_API_KEY")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let messages = [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{}}}),
        json!({"jsonrpc":"2.0","method":"initialized","params":{}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"languageId":"markdown","version":1,"text":"a — b"}}}),
        json!({"jsonrpc":"2.0","id":2,"method":"textDocument/diagnostic","params":{"textDocument":{"uri":uri}}}),
        json!({"jsonrpc":"2.0","id":3,"method":"shutdown","params":null}),
        json!({"jsonrpc":"2.0","method":"exit","params":null}),
    ];
    let mut stdin = child.stdin.take().unwrap();
    for message in messages {
        let body = message.to_string();
        write!(stdin, "Content-Length: {}\r\n\r\n{}", body.len(), body).unwrap();
    }
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut reader = Cursor::new(output.stdout);
    let mut diagnostic = None;
    while let Some(message) = lsp_server::Message::read(&mut reader).unwrap() {
        if let lsp_server::Message::Response(response) = message
            && response.id == lsp_server::RequestId::from(2)
        {
            diagnostic = Some(response.response_result.unwrap());
        }
    }
    let diagnostic = diagnostic.unwrap();
    assert!(
        diagnostic["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["code"] == "omnicaliber/no-em-dash" && item["severity"] == 2),
        "{diagnostic}"
    );
    assert!(!root.join("cache").exists());
    assert!(!launch.path().join("cache").exists());
}
