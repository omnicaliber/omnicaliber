//! Adapter deadline and CLI result preservation contracts.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "test fixtures")]
use omnicaliber_core::{
    audio::{CommandTranscriptProvider, Ffprobe, TranscriptProvider},
    ocr::{CommandBackend, OcrBackend, Tesseract},
};
use std::{
    os::unix::fs::PermissionsExt,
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
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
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
    let timeout = Duration::from_millis(100);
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
    assert!(started.elapsed() < Duration::from_secs(5));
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
        .current_dir(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .unwrap(),
        )
        .args(["--ocr-timeout-seconds", "1", "--jobs", "2", "--ocr-command"])
        .arg(executable)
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
