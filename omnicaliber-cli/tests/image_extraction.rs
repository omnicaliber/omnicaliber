//! CLI backend selection and binary-input planning without paid requests.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "test fixtures")]
use base64::Engine as _;
use std::{
    io::Write,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::{Command, Stdio},
};

struct Fixture(PathBuf);
impl Fixture {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("lint-extraction-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn command(&self) -> Command {
        let workspace = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        command
            .current_dir(&self.0)
            .args([
                "--no-env-file",
                "--no-cache",
                "--plan",
                "--rule",
                "omnicaliber/image-visual-jev",
                "--config",
            ])
            .arg(workspace.join("examples/conceptual-type-facet.json"))
            .arg("--budget")
            .arg(workspace.join("examples/budget.json5"));
        command
    }
    fn adapter(&self, errors: &[&str]) -> PathBuf {
        let png = resvg::tiny_skia::Pixmap::new(2, 2)
            .unwrap()
            .encode_png()
            .unwrap();
        let encoded = base64::engine::general_purpose::STANDARD.encode(png);
        let errors = serde_json::to_string(errors).unwrap();
        let script = format!(
            r#"#!/bin/sh
[ "$1" = --format ] || exit 1
cat >/dev/null
if [ "$2" = pdf ]; then
  location='{{"kind":"pdf","page":1,"image":0}}'
else
  location='{{"kind":"docx","part":"word/document.xml","relationship":"image","occurrence":1}}'
fi
printf '%s\n' '{{"version":1,"method":"test extractor","coverage":"embedded_images","images":[{{"data_base64":"{encoded}","location":'"$location"'}}],"errors":{errors}}}'
"#
        );
        let path = self.0.join("extract");
        std::fs::write(&path, script).unwrap();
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
fn binary_stdin_uses_selected_backend_and_plans_classifier_and_visual_checks() {
    for format in ["pdf", "docx"] {
        let fixture = Fixture::new(format);
        let adapter = fixture.adapter(&[]);
        let mut child = fixture
            .command()
            .args(["--format", format, "--image-extraction-command"])
            .arg(adapter)
            .arg("-")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(b"captured binary container")
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let ledger: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(ledger["planning"], true);
        let rules: Vec<_> = ledger["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["context"]["rule_id"].as_str().unwrap())
            .collect();
        assert_eq!(rules, ["conceptual-type", "omnicaliber/image-visual-jev"]);
    }
}
#[test]
fn partial_extraction_failure_keeps_planning_and_exits_two() {
    let fixture = Fixture::new("partial");
    let adapter = fixture.adapter(&["image 2 is corrupt"]);
    let path = fixture.0.join("report.DOCX");
    std::fs::write(&path, b"container").unwrap();
    let output = fixture
        .command()
        .arg("--image-extraction-command")
        .arg(adapter)
        .arg(path)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("image 2 is corrupt"));
    let ledger: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(ledger["entries"].as_array().unwrap().len(), 2);
}
#[test]
fn missing_poppler_is_an_input_error() {
    let fixture = Fixture::new("missing");
    let path = fixture.0.join("report.pdf");
    std::fs::write(&path, b"pdf").unwrap();
    let output = fixture
        .command()
        .arg("--pdfimages-command")
        .arg(fixture.0.join("missing-pdfimages"))
        .arg(path)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("cannot start pdfimages"));
}
