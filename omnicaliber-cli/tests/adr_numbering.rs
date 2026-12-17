//! ADR inventory and real uniqueness-rule integration, without a checked-in inventory.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
use std::{
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}

struct Directory(PathBuf);
impl Drop for Directory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn inventory(directory: &Path) -> Output {
    Command::new("python3")
        .current_dir(root())
        .arg("scripts/adr_inventory.py")
        .arg(directory)
        .output()
        .unwrap()
}

fn lint(source: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(root())
        .args([
            "--config",
            "examples/adr-numbering.json",
            "--no-env-file",
            "--format",
            "jsonl",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(source).unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn generated_inventory_detects_collisions_without_using_numbers_as_identity() {
    let directory =
        Directory(std::env::temp_dir().join(format!("adr-numbering-{}", std::process::id())));
    std::fs::create_dir_all(&directory.0).unwrap();
    for name in [
        "README.md",
        "adr-template.md",
        "0001-first.md",
        "0002-café.md",
    ] {
        std::fs::write(directory.0.join(name), "# ADR\n").unwrap();
    }
    let generated = inventory(&directory.0);
    assert!(generated.status.success());
    let records: Vec<serde_json::Value> = String::from_utf8(generated.stdout.clone())
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0]["number"], 1);
    assert_eq!(records[1]["number"], 2);
    assert_eq!(lint(&generated.stdout).status.code(), Some(0));

    // This file is untracked, and alternate zero padding still denotes ADR 1.
    std::fs::write(directory.0.join("1-collision.md"), "# Another ADR\n").unwrap();
    let generated = inventory(&directory.0);
    assert!(generated.status.success());
    let result = lint(&generated.stdout);
    assert_eq!(result.status.code(), Some(1));
    let diagnostics = String::from_utf8(result.stdout).unwrap();
    assert!(diagnostics.contains("omnicaliber/unique-values:"));
    assert!(diagnostics.contains("0001-first.md"));
    assert!(diagnostics.contains("1-collision.md"));
    assert!(diagnostics.contains("field \"/number\""));
    assert!(!diagnostics.contains("duplicate record ID"));
    assert_eq!(std::fs::read_dir(&directory.0).unwrap().count(), 5);
}

#[test]
fn absent_or_empty_inventory_sources_fail_without_emitting_records() {
    let directory =
        Directory(std::env::temp_dir().join(format!("adr-numbering-empty-{}", std::process::id())));
    let missing = inventory(&directory.0);
    assert_eq!(missing.status.code(), Some(2));
    assert_eq!(missing.stdout, b"");
    std::fs::create_dir_all(&directory.0).unwrap();
    std::fs::write(directory.0.join("README.md"), "# Index\n").unwrap();
    let empty = inventory(&directory.0);
    assert_eq!(empty.status.code(), Some(2));
    assert_eq!(empty.stdout, b"");
    assert!(
        String::from_utf8(empty.stderr)
            .unwrap()
            .contains("no numbered ADR")
    );
}
