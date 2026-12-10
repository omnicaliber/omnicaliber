//! Runs the documentation examples in `examples/docs` the way a separate
//! project would: from a copy outside the repository, with the packages
//! linked as `pip install` or `npm install` of a clone would link them. Each
//! output is compared with the output file that the page shows.
//! `scripts/check-doc-examples.py` keeps the documentation's code blocks equal
//! to these files.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn expected(path: &str) -> String {
    fs::read_to_string(root().join("examples/docs").join(path)).unwrap()
}

/// A copy of one example directory in a temporary project.
struct Project(tempfile::TempDir);

impl Project {
    fn new(example: &str) -> Self {
        let directory = tempfile::tempdir().unwrap();
        for entry in fs::read_dir(root().join("examples/docs").join(example)).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_file() {
                fs::copy(entry.path(), directory.path().join(entry.file_name())).unwrap();
            }
        }
        // `npm install <clone>/javascript` links the package the same way.
        let modules = directory.path().join("node_modules");
        fs::create_dir_all(&modules).unwrap();
        std::os::unix::fs::symlink(
            root().join("javascript"),
            modules.join("omnicaliber-javascript"),
        )
        .unwrap();
        Self(directory)
    }

    /// Runs a command with the CLI on `PATH` and the pure-Python worker
    /// package importable, as `pip install` of the clone would make it.
    fn run(&self, program: &str, args: &[&str]) -> Output {
        let binary = PathBuf::from(env!("CARGO_BIN_EXE_omnicaliber"));
        let mut path = OsString::from(binary.parent().unwrap());
        path.push(":");
        path.push(std::env::var_os("PATH").unwrap_or_default());
        Command::new(program)
            .args(args)
            .current_dir(self.0.path())
            .env("PATH", path)
            .env("PYTHONPATH", root().join("python"))
            .output()
            .unwrap()
    }
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

#[test]
fn python_and_javascript_workers_report_the_documented_finding() {
    for example in ["python-worker", "javascript-worker"] {
        let project = Project::new(example);
        let output = project.run(
            "omnicaliber",
            &["plugins", "--config", "policy.json", "notes.md"],
        );
        assert_eq!(
            output.status.code(),
            Some(1),
            "{example}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        // The page shows the finding line; the evidence lines follow it.
        let stdout = stdout(&output);
        let first = stdout.split_inclusive('\n').next().unwrap_or_default();
        assert_eq!(
            first,
            expected(&format!("{example}/output.txt")),
            "{example}"
        );
    }
}

#[test]
fn python_and_javascript_programs_read_the_cli_json_result() {
    let project = Project::new("run");
    for (program, script) in [("python3", "run_cli.py"), ("node", "run-cli.mjs")] {
        let output = project.run(program, &[script]);
        assert!(
            output.status.success(),
            "{script}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(stdout(&output), expected("run/cli-output.txt"), "{script}");
    }
}
