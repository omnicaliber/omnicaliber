//! ADR inventory and real uniqueness-rule integration, without a checked-in inventory.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
use std::{
    io,
    path::{Path, PathBuf},
    process::{Output, Stdio},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::{Child, Command},
    time::timeout,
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

const DEADLINE: Duration = Duration::from_secs(20);

fn spawn(command: &mut Command) -> Child {
    command
        .current_dir(root())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap()
}

async fn collect(
    child: &mut Child,
    name: &str,
    source: &[u8],
    limit: Duration,
) -> io::Result<Output> {
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let run = async {
        let (status, (), _, _) = tokio::try_join!(
            child.wait(),
            async move { stdin.write_all(source).await },
            stdout.read_to_end(&mut out),
            stderr.read_to_end(&mut err),
        )?;
        Ok(Output {
            status,
            stdout: out,
            stderr: err,
        })
    };
    let failure = match timeout(limit, run).await {
        Ok(Ok(output)) => return Ok(output),
        Ok(Err(error)) => error,
        Err(_) => io::Error::new(
            io::ErrorKind::TimedOut,
            format!("{name} exceeded {limit:?}"),
        ),
    };
    if child.try_wait()?.is_none() {
        timeout(Duration::from_secs(5), child.kill())
            .await
            .unwrap_or_else(|_| panic!("{failure}, could not reap {name} within 5s"))?;
    }
    Err(failure)
}

async fn inventory(directory: &Path) -> Output {
    let mut child = spawn(
        Command::new("python3")
            .arg("scripts/adr_inventory.py")
            .arg(directory),
    );
    collect(
        &mut child,
        "python3 scripts/adr_inventory.py",
        &[],
        DEADLINE,
    )
    .await
    .unwrap()
}

async fn lint(source: &[u8]) -> Output {
    let mut child = spawn(Command::new(env!("CARGO_BIN_EXE_omnicaliber")).args([
        "check",
        "--config",
        "examples/adr-numbering.json",
        "--no-env-file",
        "--format",
        "jsonl",
        "-",
    ]));
    collect(&mut child, "omnicaliber check", source, DEADLINE)
        .await
        .unwrap()
}

#[tokio::test]
async fn deadline_kills_and_reaps_a_child_that_never_reads_stdin() {
    let mut child = spawn(Command::new("python3").args(["-c", "import time; time.sleep(30)"]));
    let input = vec![0; 4 * 1024 * 1024];
    let error = timeout(
        Duration::from_secs(8),
        collect(
            &mut child,
            "sleeping python3",
            &input,
            Duration::from_millis(250),
        ),
    )
    .await
    .unwrap()
    .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    assert!(
        error
            .to_string()
            .contains("sleeping python3 exceeded 250ms")
    );
    assert_eq!(child.id(), None);
    assert!(!child.try_wait().unwrap().unwrap().success());
}

#[tokio::test]
async fn generated_inventory_detects_collisions_without_using_numbers_as_identity() {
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
    let generated = inventory(&directory.0).await;
    assert!(generated.status.success());
    let records: Vec<serde_json::Value> = String::from_utf8(generated.stdout.clone())
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0]["number"], 1);
    assert_eq!(records[1]["number"], 2);
    assert_eq!(lint(&generated.stdout).await.status.code(), Some(0));

    // This file is untracked, and alternate zero padding still denotes ADR 1.
    std::fs::write(directory.0.join("1-collision.md"), "# Another ADR\n").unwrap();
    let generated = inventory(&directory.0).await;
    assert!(generated.status.success());
    let result = lint(&generated.stdout).await;
    assert_eq!(result.status.code(), Some(1));
    let diagnostics = String::from_utf8(result.stdout).unwrap();
    assert!(diagnostics.contains("omnicaliber/unique-values:"));
    assert!(diagnostics.contains("0001-first.md"));
    assert!(diagnostics.contains("1-collision.md"));
    assert!(diagnostics.contains("field \"/number\""));
    assert!(!diagnostics.contains("duplicate record ID"));
    assert_eq!(std::fs::read_dir(&directory.0).unwrap().count(), 5);
}

#[tokio::test]
async fn absent_or_empty_inventory_sources_fail_without_emitting_records() {
    let directory =
        Directory(std::env::temp_dir().join(format!("adr-numbering-empty-{}", std::process::id())));
    let missing = inventory(&directory.0).await;
    assert_eq!(missing.status.code(), Some(2));
    assert_eq!(missing.stdout, b"");
    std::fs::create_dir_all(&directory.0).unwrap();
    std::fs::write(directory.0.join("README.md"), "# Index\n").unwrap();
    let empty = inventory(&directory.0).await;
    assert_eq!(empty.status.code(), Some(2));
    assert_eq!(empty.stdout, b"");
    assert!(
        String::from_utf8(empty.stderr)
            .unwrap()
            .contains("no numbered ADR")
    );
}
