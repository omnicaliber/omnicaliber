//! Adapter deadline and CLI result preservation contracts.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "test fixtures")]
#[path = "../../tests/common/mod.rs"]
mod common;

use omnicaliber_core::{
    audio::{CommandTranscriptProvider, Ffprobe, TranscriptProvider},
    ocr::{CommandBackend, OcrBackend, Tesseract},
};
use std::{
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

struct Fixture(PathBuf);
impl Fixture {
    fn new(name: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("adapter-deadline-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        Self(root)
    }
    fn script(&self, name: &str, body: &str) -> PathBuf {
        let path = self.0.join(name);
        common::write_executable(&path, &format!("#!/bin/sh\n{body}\n"));
        path
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn all_adapters_report_stalled_processes() {
    let fixture = Fixture::new("adapters");
    let executable = fixture.script("stall", "echo stalled >&2; while :; do :; done");
    // macOS checks a new executable on first launch, which can exceed 100 ms
    // before the script writes its diagnostic.
    let timeout = Duration::from_secs(1);
    let bytes = b"\x89PNG\r\n\x1a\n";
    let started = Instant::now();
    let errors = [
        Tesseract::new(&executable)
            .with_timeout(timeout)
            .recognize(bytes, "eng")
            .unwrap_err(),
        CommandBackend::new(&executable)
            .with_timeout(timeout)
            .recognize(bytes, "eng")
            .unwrap_err(),
        Ffprobe::new(&executable)
            .with_timeout(timeout)
            .inspect(&executable)
            .unwrap_err(),
        CommandTranscriptProvider::new(&executable)
            .with_timeout(timeout)
            .transcribe(&executable, None)
            .unwrap_err(),
    ];
    for error in errors {
        assert!(
            error.contains("timed out") && error.contains("stalled"),
            "{error}"
        );
    }
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[test]
fn cli_timeout_preserves_completed_findings_from_later_files() {
    let fixture = Fixture::new("cli");
    let executable = fixture.script("stall", "echo stalled >&2; while :; do :; done");
    let image = fixture.0.join("image.png");
    let markdown = fixture.0.join("text.md");
    std::fs::write(&image, b"\x89PNG\r\n\x1a\n").unwrap();
    std::fs::write(&markdown, "hello—world").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .unwrap(),
        )
        .arg("--config")
        .arg(common::config_file(
            &fixture.0,
            None,
            &serde_json::json!({"extractors": {"image-ocr": {
                "backend": "command", "command": executable, "timeout_seconds": 1,
            }}}),
        ))
        .args(["--jobs", "2"])
        .arg(image)
        .arg(markdown)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let started = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if started.elapsed() > Duration::from_secs(10) {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("CLI did not finish after its adapter deadline");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("timed out")
    );
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .contains("omnicaliber/no-em-dash")
    );
}
