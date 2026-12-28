//! Runs the documentation examples in `examples/docs` the way a separate
//! project would: from a copy outside the repository, with the packages
//! linked as `pip install` or `npm install` of a clone would link them. Examples
//! with project inputs leave the packages out. Each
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

fn copy_files(from: &Path, to: &Path) {
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            fs::create_dir(&target).unwrap();
            copy_files(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// A copy of one example directory in a temporary project.
struct Project(tempfile::TempDir);

impl Project {
    fn new(example: &str) -> Self {
        let project = Self::without_packages(example);
        // `npm install <clone>/javascript` links the package the same way.
        let modules = project.0.path().join("node_modules");
        fs::create_dir_all(&modules).unwrap();
        std::os::unix::fs::symlink(
            root().join("javascript"),
            modules.join("omnicaliber-javascript"),
        )
        .unwrap();
        project
    }

    /// The copy alone. The linked JavaScript package is outside the project, so
    /// with it an unknown identifier is unavailable instead of missing.
    fn without_packages(example: &str) -> Self {
        let directory = tempfile::tempdir().unwrap();
        copy_files(
            &root().join("examples/docs").join(example),
            directory.path(),
        );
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

fn workers_report_the_documented_finding(manifest: &str) {
    for example in ["python-worker", "javascript-worker"] {
        let project = Project::new(example);
        let directory = project.0.path();
        fs::rename(directory.join(manifest), directory.join("project.json")).unwrap();
        let output = project.run(
            "omnicaliber",
            &["check", "--config", "policy.json", "notes.md"],
        );
        assert_eq!(
            output.status.code(),
            Some(1),
            "{example}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        // The page leaves out the completion line that ends the output.
        let stdout = stdout(&output);
        let findings = stdout.split("completion: ").next().unwrap_or_default();
        assert_eq!(
            findings,
            expected(&format!("{example}/output.txt")),
            "{example}"
        );
    }
}

#[test]
fn python_and_javascript_workers_report_the_documented_finding() {
    workers_report_the_documented_finding("project.json");
}

#[test]
#[ignore = "needs the MessagePack packages; `just test-rust` installs them"]
fn python_and_javascript_workers_exchange_messagepack() {
    workers_report_the_documented_finding("project-msgpack.json");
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

fn check(project: &Project, file: &str) -> (Option<i32>, String) {
    let output = project.run("omnicaliber", &["check", file]);
    (output.status.code(), stdout(&output))
}

#[test]
fn project_links_report_the_documented_findings_until_corrected() {
    let project = Project::new("project-links");
    assert_eq!(
        check(&project, "README.md"),
        (Some(1), expected("project-links/output.txt"))
    );

    let directory = project.0.path();
    fs::rename(
        directory.join("corrected/install.md"),
        directory.join("install.md"),
    )
    .unwrap();
    assert_eq!(check(&project, "README.md"), (Some(0), String::new()));
}

#[test]
fn published_route_example_checks_posts_and_landing_page() {
    let project = Project::without_packages("project-links");
    let root = project.0.path();
    let path = root.join("project.json");
    let mut inputs: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    inputs["projects"][0]["site_routes"] = serde_json::json!([{"prefix":"/posts/","source":"posts","landing_page":"index.astro","extensions":["md","mdx"]}]);
    fs::write(path, inputs.to_string()).unwrap();
    fs::write(
        root.join("README.md"),
        "[Index](/posts/) [Post](/posts/first/)",
    )
    .unwrap();
    fs::create_dir(root.join("posts")).unwrap();
    fs::write(root.join("posts/first.mdx"), "# Post").unwrap();
    assert_eq!(check(&project, "README.md").0, Some(1));
    fs::write(root.join("index.astro"), "<main />").unwrap();
    assert_eq!(check(&project, "README.md"), (Some(0), String::new()));
}

#[test]
fn path_references_report_the_documented_finding_until_corrected() {
    let project = Project::without_packages("path-references");
    assert_eq!(
        check(&project, "CONTRIBUTING.md"),
        (Some(1), expected("path-references/output.txt"))
    );

    fs::write(project.0.path().join("src/start.py"), "").unwrap();
    assert_eq!(check(&project, "CONTRIBUTING.md"), (Some(0), String::new()));
}

#[test]
fn heading_links_report_the_documented_findings_until_corrected() {
    let project = Project::new("heading-links");
    assert_eq!(
        check(&project, "README.md"),
        (Some(1), expected("heading-links/output.txt"))
    );

    let install = project.0.path().join("install.md");
    let mut corrected = fs::read_to_string(&install).unwrap();
    corrected.push_str("\n## Windows\n");
    fs::write(install, corrected).unwrap();
    assert_eq!(check(&project, "README.md"), (Some(0), String::new()));
}

#[test]
fn adr_references_report_the_documented_findings_until_corrected() {
    let project = Project::without_packages("adr-references");
    assert_eq!(
        check(&project, "design.md"),
        (Some(1), expected("adr-references/output.txt"))
    );

    // The override keeps a record's reference to the one it replaces.
    assert_eq!(
        check(&project, "docs/adr/0002-database.md"),
        (Some(0), String::new())
    );

    let design = project.0.path().join("design.md");
    let corrected = fs::read_to_string(&design)
        .unwrap()
        .replace("ADR-0001", "ADR-0002")
        .replace("ADR-0003 gives the backup schedule.\n", "");
    fs::write(design, corrected).unwrap();
    assert_eq!(check(&project, "design.md"), (Some(0), String::new()));
}

/// The corrections that the spec-driven guide tells the reader to make.
fn correct_spec_driven(project: &Project) {
    for (file, from, to) in [
        ("docs/adr/0002-database.md", "approved", "accepted"),
        (
            "docs/specs/backup.md",
            "status: draft\n",
            "status: draft\nissue: 12\n",
        ),
        (
            "docs/specs/backup.md",
            "ADR-0003 gives the reason for this schedule.\n",
            "",
        ),
        ("docs/specs/storage.md", "ADR-0001", "ADR-0002"),
    ] {
        let path = project.0.path().join(file);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains(from), "{file}: {from}");
        fs::write(path, text.replace(from, to)).unwrap();
    }
}

#[test]
fn spec_driven_documents_report_the_documented_findings_until_corrected() {
    let project = Project::without_packages("spec-driven");
    assert_eq!(
        check(&project, "docs"),
        (Some(1), expected("spec-driven/output.txt"))
    );

    correct_spec_driven(&project);
    assert_eq!(check(&project, "docs"), (Some(0), String::new()));

    // An index can name a superseded record, and the status policy skips it.
    let adr = project.0.path().join("docs/adr");
    fs::write(adr.join("README.md"), "# Index\n\nADR-0001, ADR-0002\n").unwrap();
    assert_eq!(check(&project, "docs"), (Some(0), String::new()));

    // A duplicate number is an error finding from a record. From another
    // document, the superseded-record check also cannot complete.
    fs::copy(adr.join("0002-database.md"), adr.join("0002-other.md")).unwrap();
    assert_eq!(check(&project, "docs/adr/README.md").0, Some(1));
    assert_eq!(check(&project, "docs/specs/storage.md").0, Some(2));
}

#[test]
fn spec_driven_text_status_reports_the_documented_finding_until_corrected() {
    let project = Project::without_packages("spec-driven");
    correct_spec_driven(&project);
    let directory = project.0.path();
    let overlay = root().join("examples/docs/spec-driven-text-status");
    for file in [
        "adr_status.py",
        "adr-status.json",
        "omnicaliber.json",
        "docs/adr/0001-text-file.md",
    ] {
        fs::copy(overlay.join(file), directory.join(file)).unwrap();
    }
    let run = || check(&project, "docs");
    assert_eq!(run(), (Some(0), String::new()));

    let storage = directory.join("docs/specs/storage.md");
    let text = fs::read_to_string(&storage).unwrap();
    fs::write(&storage, text.replace("ADR-0002", "ADR-0001")).unwrap();
    assert_eq!(
        run(),
        (Some(1), expected("spec-driven-text-status/output.txt"))
    );

    let record = directory.join("docs/adr/0001-text-file.md");
    let status = fs::read_to_string(&record).unwrap();
    for (value, code) in [
        ("Superseded in part by ADR-0002", 0),
        ("Superseded by ADR-0002 and ADR-0004", 2),
        ("Superseded by ADR-0009", 2),
    ] {
        fs::write(&record, status.replace("Superseded by ADR-0002", value)).unwrap();
        assert_eq!(run().0, Some(code), "{value}");
    }
    fs::write(&record, "# Keep the data in a text file\n").unwrap();
    assert_eq!(run().0, Some(2), "no status line");

    // The status policy still applies to a record that has front matter.
    let front_matter = "---\nstatus: superseded\ndate: 2026-01-12\n---\n";
    fs::write(&record, front_matter).unwrap();
    assert_eq!(run().0, Some(1), "no superseded_by field");
    let complete = front_matter.replace("\ndate", "\nsuperseded_by: \"0002\"\ndate");
    fs::write(&record, complete).unwrap();
    let (code, findings) = run();
    assert_eq!(code, Some(1));
    assert!(
        findings.contains("omnicaliber/stale-adr-reference"),
        "{findings}"
    );

    fs::write(&record, status).unwrap();
    fs::copy(&record, record.with_file_name("0001-other.md")).unwrap();
    assert_eq!(run().0, Some(2), "duplicate number");
}

#[tokio::test]
async fn required_sections_exempt_only_the_moved_records() {
    let project = Project::without_packages("adr-sections");
    let records = project.0.path().join("docs/adr");
    fs::create_dir_all(&records).unwrap();
    for file in ["0003-cache.md", "0004-index.md", "template.md"] {
        fs::write(records.join(file), "# Moved\n").unwrap();
    }
    let check_records = || async {
        let output = tokio::time::timeout(
            std::time::Duration::from_secs(15),
            tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
                .current_dir(project.0.path())
                .args(["check", "docs/adr"])
                .kill_on_drop(true)
                .output(),
        )
        .await
        .expect("ADR check exceeded 15 seconds")
        .unwrap();
        (
            output.status.code(),
            stdout(&output),
            String::from_utf8(output.stderr).unwrap(),
        )
    };
    let record = records.join("0005-storage.md");
    fs::write(&record, "# Storage\n## Context\n## Consequences\n").unwrap();
    let (code, findings, errors) = check_records().await;
    assert_eq!(code, Some(1), "{errors}");
    assert!(
        findings.contains("0005-storage.md") && findings.contains("Decision"),
        "{findings}"
    );
    fs::write(
        &record,
        "# Storage\n## Context\n## Decision\n## Consequences\n",
    )
    .unwrap();
    let (code, findings, errors) = check_records().await;
    assert_eq!(code, Some(0), "{findings}{errors}");

    let config = project.0.path().join("omnicaliber.json");
    let mut policy: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&config).unwrap()).unwrap();
    let rule = "omnicaliber/required-sections";
    policy["rules"][rule]["options"]["require_body"] = true.into();
    fs::write(&config, policy.to_string()).unwrap();
    let (code, findings, errors) = check_records().await;
    assert_eq!(code, Some(1), "{errors}");
    assert_eq!(findings.matches("Empty required").count(), 3, "{findings}");
    for marker in [
        "-",
        "*",
        "+",
        "1.",
        "12)",
        "  -",
        "- <!-- instructions -->",
        "-\n-",
    ] {
        fs::write(
            &record,
            format!(
                "## Context\n\n{marker}\n\n## Decision\n- Cache.\n## Consequences\n```\n-\n```\n"
            ),
        )
        .unwrap();
        let (code, findings, errors) = check_records().await;
        assert_eq!(code, Some(1), "{marker}: {errors}");
        assert_eq!(
            findings.matches("Empty required").count(),
            1,
            "{marker}: {findings}"
        );
        assert!(findings.contains("Context"), "{findings}");
    }
    fs::write(
        &record,
        "# Storage\n## Context\nSlow reads.\n## Decision\nCache.\n## Consequences\nMore memory.\n",
    )
    .unwrap();
    let (code, findings, errors) = check_records().await;
    assert_eq!(code, Some(0), "{findings}{errors}");
    let mut settings = policy["rules"]
        .as_object_mut()
        .unwrap()
        .remove(rule)
        .unwrap();
    settings["enabled"] = true.into();
    policy["overrides"][0]["rules"][rule] = settings;
    fs::write(&config, policy.to_string()).unwrap();
    let (code, findings, errors) = check_records().await;
    assert_eq!(code, Some(0), "{findings}{errors}");

    fs::write(&record, "# Storage\n## Context\nSlow reads.\n").unwrap();
    let (code, findings, errors) = check_records().await;
    assert_eq!(code, Some(1), "{findings}{errors}");
    assert!(findings.contains("Decision"), "{findings}");

    policy["overrides"][0]["rules"][rule]["options"] = serde_json::json!({});
    fs::write(config, policy.to_string()).unwrap();
    let (code, _, errors) = check_records().await;
    assert_eq!(code, Some(2), "{errors}");
    assert!(errors.contains("names"), "{errors}");
}

async fn run_template_command(dir: &Path, program: &str, args: &[&str], status: i32) -> Output {
    let output = tokio::time::timeout(
        std::time::Duration::from_secs(180),
        tokio::process::Command::new(program)
            .current_dir(dir)
            .args(args)
            .env("PYTHONPATH", root().join("python"))
            .env_remove("CARGO_TARGET_DIR")
            .env_remove("RUSTUP_TOOLCHAIN")
            .kill_on_drop(true)
            .output(),
    )
    .await
    .unwrap_or_else(|_| panic!("{program} {args:?} timed out in {}", dir.display()))
    .unwrap();
    assert_eq!(
        output.status.code(),
        Some(status),
        "{program} {args:?} in {}: {output:?}",
        dir.display()
    );
    output
}

async fn generate_plugin(language: &str) -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    run_template_command(
        temp.path(),
        "uvx",
        &[
            "cookiecutter@2.7.1",
            "--default-config",
            "--no-input",
            "--directory",
            &format!("templates/{language}-plugin"),
            root().to_str().unwrap(),
            "name=Team Review",
        ],
        0,
    )
    .await;
    temp
}

#[tokio::test]
#[ignore = "uses uvx and the language toolchains installed by just test-rust"]
async fn cookiecutter_plugins_pass_their_generated_suites() {
    for language in ["python", "typescript", "rust"] {
        let temp = generate_plugin(language).await;
        let project = temp.path().join("omnicaliber-team-review");
        if language == "typescript" {
            let modules = project.join("node_modules");
            fs::create_dir(&modules).unwrap();
            std::os::unix::fs::symlink(
                root().join("javascript"),
                modules.join("omnicaliber-javascript"),
            )
            .unwrap();
        } else if language == "rust" {
            run_template_command(&project, "cargo", &["build", "--offline"], 0).await;
        }
        run_template_command(
            &project,
            env!("CARGO_BIN_EXE_omnicaliber"),
            &["plugin", "test-suite", "rule.cases.json"],
            0,
        )
        .await;

        let suite: serde_json::Value =
            serde_json::from_slice(&fs::read(project.join("rule.cases.json")).unwrap()).unwrap();
        for (case, path) in suite["cases"]
            .as_array()
            .unwrap()
            .iter()
            .zip(["clean.md", "violation.md"])
        {
            fs::write(project.join(path), case["text"].as_str().unwrap()).unwrap();
        }
        let output = run_template_command(
            &project,
            env!("CARGO_BIN_EXE_omnicaliber"),
            &[
                "check",
                "--config",
                "omnicaliber.json",
                "--output-format",
                "json",
                "clean.md",
                "violation.md",
            ],
            1,
        )
        .await;
        assert_marker_locations(&serde_json::from_slice(&output.stdout).unwrap());
    }
}

#[tokio::test]
#[ignore = "uses uvx and builds the wasm32-wasip2 component with rustup"]
async fn cookiecutter_component_checks_prose_in_wasmtime() {
    let temp = generate_plugin("rust-wasm").await;
    let project = temp.path().join("omnicaliber-team-review");
    run_template_command(
        &project,
        "cargo",
        &["build", "--target", "wasm32-wasip2"],
        0,
    )
    .await;
    run_template_command(&project, "python3", &["package.py"], 0).await;
    let output = run_template_command(
        &project,
        env!("CARGO_BIN_EXE_omnicaliber"),
        &[
            "plugin",
            "test-component",
            "target/dist/manifest.json",
            "--output-format",
            "json",
            "--",
            "fixtures/clean.md",
            "fixtures/violation.md",
        ],
        1,
    )
    .await;
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["component"]["runtime"], "wasmtime");
    assert_marker_locations(&report);
}

fn assert_marker_locations(report: &serde_json::Value) {
    let artifacts = report["artifacts"].as_array().unwrap();
    let rule = "omnicaliber-team-review/no-todo";
    assert_eq!(artifacts.len(), 2);
    for artifact in artifacts {
        assert!(
            artifact["completed"]
                .as_array()
                .unwrap()
                .iter()
                .any(|id| id == rule)
        );
    }
    assert_eq!(artifacts[0]["findings"], serde_json::json!([]));
    let findings = artifacts[1]["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 2);
    for (finding, start) in findings.iter().zip([7, 17]) {
        assert_eq!(finding["rule_id"], rule);
        let fragment = &finding["fragments"][0];
        assert_eq!(fragment["excerpt"], "TODO");
        assert_eq!(fragment["span"]["start"], start);
    }
}
