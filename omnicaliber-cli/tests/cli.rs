//! Exercise the compiled CLI, including stdin and exit status.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
#[path = "../../tests/common/mod.rs"]
mod common;

use std::{
    io::{ErrorKind, Write},
    process::{Command, Output, Stdio},
};

/// The repository root. The binary now lives in the `omnicaliber-cli` crate,
/// so a test's working directory is that crate, not the repo. Running the CLI
/// from the repo root keeps config discovery (and relative fixture paths like
/// `examples/...`) resolving as they did before the crate split.
fn workspace_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn run(args: &[&str], input: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .current_dir(workspace_root())
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Err(error) = child.stdin.take().unwrap().write_all(input) {
        // Argument and configuration errors can exit before reading stdin.
        assert_eq!(error.kind(), ErrorKind::BrokenPipe, "{error}");
    }
    child.wait_with_output().unwrap()
}

#[test]
fn argument_errors_preserve_diagnostics_when_stdin_is_closed_early() {
    // Exceed pipe capacity so the write cannot finish before the CLI exits.
    let result = run(&["--bogus", "-"], &vec![b'x'; 1024 * 1024]);
    assert_eq!(result.status.code(), Some(2));
    assert!(
        String::from_utf8(result.stderr)
            .unwrap()
            .contains("--bogus")
    );
}

#[test]
fn stdin_and_exit_codes() {
    assert_eq!(run(&["-"], b"clean prose").status.code(), Some(0));
    // Run from the crate root, so the CLI discovers this repo's own
    // omnicaliber.json, which overrides omnicaliber/no-em-dash to `error`; the catalog
    // default (`warning`) would instead report the finding and exit 0.
    let result = run(&["-"], "café&mdash;tea".as_bytes());
    assert_eq!(result.status.code(), Some(1));
    let output = String::from_utf8(result.stdout).unwrap();
    assert!(output.contains("-:1:6: error: omnicaliber/no-em-dash:"));
    assert!(output.contains("[5, 12): \"&mdash;\""));
    for args in [
        vec!["--rule", "typo", "-"],
        vec!["--config", "missing.json", "-"],
        vec!["--rule"],
        vec!["--bogus"],
        vec!["-", "-"],
        vec![],
    ] {
        assert_eq!(run(&args, b"").status.code(), Some(2), "{args:?}");
    }
    assert_eq!(run(&["-"], &[0xff]).status.code(), Some(2));
}

#[test]
fn collection_uniqueness_exit_codes_and_related_records() {
    let args = [
        "--config",
        "examples/structured-unique.json",
        "--format",
        "jsonl",
        "-",
    ];
    for (source, status) in [
        ("", 0),
        ("{\"sku\":\"a\"}\n{\"sku\":\"b\"}", 0),
        ("{\"sku\":\"a\"}\n{\"sku\":\"a\"}", 1),
        ("{\"sku\":\"a\"}\nbroken\n{\"sku\":\"a\"}", 2),
        ("{}", 2),
    ] {
        let output = run(&args, source.as_bytes());
        assert_eq!(
            output.status.code(),
            Some(status),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        if source.contains("broken") || status == 1 {
            let stdout = String::from_utf8(output.stdout).unwrap();
            assert!(stdout.contains("omnicaliber/unique-values:"));
            assert!(stdout.contains("related structured:"));
            assert!(stdout.contains("\"field_pointer\":\"/sku\""));
        }
    }
    let output = run(
        &[
            "--config",
            "examples/structured-unique.json",
            "examples/structured/products.jsonl",
        ],
        b"",
    );
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn structured_bounds_distinguish_clean_violations_and_incomplete_evaluation() {
    let args = [
        "--config",
        "examples/structured-bounds.json",
        "--rule",
        "omnicaliber/numeric-bound",
        "--format",
        "jsonl",
        "-",
    ];
    for (source, status) in [
        (r#"{"lower":0,"upper":1}"#, 0),
        (r#"{"lower":2,"upper":1}"#, 1),
        (r#"{"lower":"bad","upper":1}"#, 2),
        (r#"{"upper":1}"#, 2),
    ] {
        let output = run(&args, source.as_bytes());
        assert_eq!(
            output.status.code(),
            Some(status),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        if status == 1 {
            let stdout = String::from_utf8(output.stdout).unwrap();
            assert!(stdout.contains("related structured:"));
            assert!(stdout.contains("\"field_pointer\":\"/lower\""));
            assert!(stdout.contains("\"field_pointer\":\"/upper\""));
        }
    }
    let mixed = run(
        &args,
        b"{\"lower\":2,\"upper\":1}\n{\"lower\":\"bad\",\"upper\":1}\n{\"lower\":3,\"upper\":1}\n",
    );
    assert_eq!(mixed.status.code(), Some(2));
    let stdout = String::from_utf8(mixed.stdout).unwrap();
    assert_eq!(stdout.matches("omnicaliber/numeric-bound:").count(), 2);
    let stderr = String::from_utf8(mixed.stderr).unwrap();
    assert!(stderr.contains("omnicaliber/numeric-bound"));
    assert!(stderr.contains("record_line: Some(2)"));
    let output = run(
        &[
            "--config",
            "examples/structured-bounds.json",
            "examples/structured/bounds.jsonl",
        ],
        b"",
    );
    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("omnicaliber/numeric-bound:"));
    assert!(stdout.contains("omnicaliber/date-interval:"));
}

#[test]
fn selection_and_multiple_files() {
    let result = run(
        &[
            "--config",
            "examples/omnicaliber.json",
            "--rule",
            "omnicaliber/em-dash-frequency",
            "--rule",
            "omnicaliber/em-dash-frequency",
            "-",
        ],
        "one—two".as_bytes(),
    );
    assert_eq!(result.status.code(), Some(0));
    let output = String::from_utf8(result.stdout).unwrap();
    assert!(!output.contains("omnicaliber/no-em-dash"));
    assert_eq!(output.matches("omnicaliber/em-dash-frequency:").count(), 1);
    let result = run(
        &[
            "--config",
            "examples/omnicaliber.json",
            "--rule",
            "omnicaliber/no-em-dash,omnicaliber/em-dash-frequency",
            "-",
            "examples/em-dashes.md",
        ],
        "one—two".as_bytes(),
    );
    assert_eq!(result.status.code(), Some(0));
    assert!(
        String::from_utf8(result.stdout)
            .unwrap()
            .contains("examples/em-dashes.md:")
    );
    assert_eq!(
        run(&["missing.md", "examples/em-dashes.md"], b"")
            .status
            .code(),
        Some(2)
    );
    assert_eq!(run(&["--help"], b"").status.code(), Some(0));
    assert!(
        String::from_utf8(run(&["--list-rules"], b"").stdout)
            .unwrap()
            .contains("omnicaliber/em-dash-frequency")
    );
}

#[test]
fn discovers_configuration_in_working_directory() {
    let directory = std::env::temp_dir().join(format!("omnicaliber-config-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("omnicaliber.json"), r#"{"rules":{}}"#).unwrap();
    std::fs::write(directory.join("input.md"), "one—two").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .current_dir(&directory)
        .arg("input.md")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    std::fs::write(directory.join("omnicaliber.json"), "invalid json").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .current_dir(&directory)
        .arg("input.md")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn clap_help_version_and_option_validation() {
    let help = run(&["--help"], b"");
    assert_eq!(help.status.code(), Some(0));
    let help = String::from_utf8(help.stdout).unwrap();
    for option in ["--config", "--rule", "--list-rules", "--version"] {
        assert!(help.contains(option));
    }
    let version = run(&["--version"], b"");
    assert_eq!(version.status.code(), Some(0));
    assert!(
        String::from_utf8(version.stdout)
            .unwrap()
            .contains(env!("CARGO_PKG_VERSION"))
    );
    for args in [
        vec!["--rule=", "-"],
        vec!["--rule=omnicaliber/no-em-dash,", "-"],
        vec!["--config", "--rule", "omnicaliber/no-em-dash", "-"],
        vec!["--config=a.json", "--config=b.json", "-"],
    ] {
        let result = run(&args, b"");
        assert_eq!(result.status.code(), Some(2), "{args:?}");
        assert!(String::from_utf8(result.stderr).unwrap().contains("error:"));
    }
    let result = run(
        &[
            "--config=examples/omnicaliber.json",
            "--rule=omnicaliber/em-dash-frequency",
            "--",
            "-",
        ],
        "one—two".as_bytes(),
    );
    assert_eq!(result.status.code(), Some(0));
    assert!(
        !String::from_utf8(result.stdout)
            .unwrap()
            .contains("omnicaliber/no-em-dash:")
    );
}

#[test]
fn dotenv_is_local_explicit_and_overridden_by_shell() {
    let directory = std::env::temp_dir().join(format!("omnicaliber-env-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/unslop-jev":{}}}"#,
    )
    .unwrap();
    std::fs::write(directory.join("input.md"), "A sentence.").unwrap();
    std::fs::write(directory.join(".env"), "OPENROUTER_API_KEY=\n").unwrap();
    std::fs::write(
        directory.join("custom.env"),
        "OPENROUTER_API_KEY=\"bad\\nkey\"\n",
    )
    .unwrap();
    let invoke = |args: &[&str], shell_key: Option<&str>| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        cmd.current_dir(&directory)
            .env_remove("OPENROUTER_API_KEY")
            .args(args)
            .arg("input.md");
        if let Some(key) = shell_key {
            cmd.env("OPENROUTER_API_KEY", key);
        }
        let output = cmd.output().unwrap();
        assert_eq!(output.status.code(), Some(2));
        String::from_utf8(output.stderr).unwrap()
    };
    assert!(invoke(&[], None).contains("OPENROUTER_API_KEY is required"));
    assert!(invoke(&["--env-file", "custom.env"], None).contains("invalid OPENROUTER_API_KEY"));
    assert!(
        invoke(&["--env-file", "custom.env"], Some("")).contains("OPENROUTER_API_KEY is required")
    );
    assert!(invoke(&["--env-file", "missing.env"], None).contains("cannot read dotenv file"));
    std::fs::write(directory.join(".env"), "invalid dotenv syntax!").unwrap();
    assert!(invoke(&[], None).contains("invalid dotenv syntax"));
    assert!(invoke(&["--no-env-file"], None).contains("OPENROUTER_API_KEY is required"));
    std::fs::write(
        directory.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/no-em-dash":{}}}"#,
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .current_dir(&directory)
        .arg("input.md")
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(0),
        "local rules do not load credentials"
    );
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn baseline_matches_evidence_and_preserves_previous_file_on_errors() {
    let directory =
        std::env::temp_dir().join(format!("omnicaliber-baseline-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let invoke = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(&directory)
            .args(args)
            .output()
            .unwrap()
    };
    let write = |text: &str| std::fs::write(directory.join("input.md"), text).unwrap();
    write("café&mdash;tea\nold—prose\n");
    assert_eq!(
        invoke(&["--write-baseline", "baseline.json", "input.md"])
            .status
            .code(),
        Some(0)
    );
    let original = std::fs::read(directory.join("baseline.json")).unwrap();
    let check = || invoke(&["--baseline", "baseline.json", "./input.md"]);
    assert_eq!(check().status.code(), Some(0));
    write("# Added heading\r\n\r\ncafé&mdash;tea\r\nold—prose\r\n");
    assert_eq!(check().status.code(), Some(0));
    write("café&mdash;tea\nnew—prose\n");
    let result = check();
    assert_eq!(result.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(result.stdout)
            .unwrap()
            .matches("omnicaliber/no-em-dash:")
            .count(),
        1
    );
    write("old—prose\nold—prose\n");
    assert_eq!(
        check().status.code(),
        Some(0),
        "warning findings report without failing the run"
    );
    write("old—prose\n");
    assert_eq!(
        check().status.code(),
        Some(0),
        "fixed findings need not remain"
    );
    assert_eq!(
        invoke(&[
            "--write-baseline",
            "baseline.json",
            "input.md",
            "missing.md"
        ])
        .status
        .code(),
        Some(2)
    );
    assert_eq!(
        std::fs::read(directory.join("baseline.json")).unwrap(),
        original
    );
    assert_eq!(
        invoke(&["--write-baseline", "input.md", "input.md"])
            .status
            .code(),
        Some(2)
    );
    assert_eq!(
        invoke(&["--baseline", "baseline.json", "-"]).status.code(),
        Some(2)
    );
    std::fs::write(
        directory.join("baseline.json"),
        r#"{"version":99,"entries":{}}"#,
    )
    .unwrap();
    assert_eq!(check().status.code(), Some(2));
    std::fs::write(
        directory.join("baseline.json"),
        r#"{"version":1,"entries":{}}"#,
    )
    .unwrap();
    assert_eq!(check().status.code(), Some(2));
    std::fs::write(directory.join("baseline.json"), "garbage").unwrap();
    assert_eq!(check().status.code(), Some(2));
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn baseline_generation_respects_suppressions_and_aggregate_evidence() {
    let directory =
        std::env::temp_dir().join(format!("omnicaliber-aggregate-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/em-dash-frequency":{"options": {"max_per_1000_words":0}}}}"#,
    )
    .unwrap();
    let invoke = |option: &str| {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(&directory)
            .args([option, "baseline.json", "input.md"])
            .output()
            .unwrap()
    };
    std::fs::write(directory.join("input.md"), "old—prose\nmore—prose").unwrap();
    assert_eq!(invoke("--write-baseline").status.code(), Some(0));
    assert_eq!(invoke("--baseline").status.code(), Some(0));
    let baseline_path = directory.join("baseline.json");
    let mut saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&baseline_path).unwrap()).unwrap();
    assert_eq!(saved["version"], 4);
    saved["entries"]["input.md"]["revision"]["occurrences"][0]["message"] =
        "A different explanation".into();
    std::fs::write(&baseline_path, serde_json::to_vec(&saved).unwrap()).unwrap();
    assert_eq!(invoke("--baseline").status.code(), Some(0));
    std::fs::write(
        directory.join("input.md"),
        "More clean words.\n\nold—prose\nmore—prose",
    )
    .unwrap();
    assert_eq!(
        invoke("--baseline").status.code(),
        Some(0),
        "rate changes preserve identity when evidence is unchanged"
    );
    std::fs::write(directory.join("input.md"), "old—prose\nnew—prose").unwrap();
    assert_eq!(invoke("--baseline").status.code(), Some(0));
    std::fs::write(
        directory.join("input.md"),
        "<!-- omnicaliber-disable -->\nold—prose",
    )
    .unwrap();
    assert_eq!(invoke("--write-baseline").status.code(), Some(0));
    std::fs::write(directory.join("input.md"), "old—prose").unwrap();
    assert_eq!(invoke("--baseline").status.code(), Some(0));
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn schema_rule_reports_yaml_locations_and_input_failures() {
    let args = ["--config", "examples/front-matter-schema.json", "-"];
    assert_eq!(
        run(&args, b"---\nTitle: Short\nSummary: Fine\n---\nBody\n")
            .status
            .code(),
        Some(0)
    );
    let result = run(&args, b"---\nTitle: 42\nSummary: Fine\n---\n");
    assert_eq!(result.status.code(), Some(1));
    let output = String::from_utf8(result.stdout).unwrap();
    assert!(output.contains("-:2:8: error: omnicaliber/front-matter-schema: /Title:"));
    assert!(output.contains("[11, 13): \"42\""));
    assert_eq!(run(&args, b"No metadata").status.code(), Some(1));
    assert_eq!(
        run(&args, b"---\nTitle: [broken\n---\n").status.code(),
        Some(2)
    );
    assert_eq!(
        run(&args, b"---\nTitle: .inf\n---\n").status.code(),
        Some(2)
    );
    assert!(
        String::from_utf8(run(&["--list-rules"], b"").stdout)
            .unwrap()
            .contains("omnicaliber/front-matter-schema")
    );
}

#[test]
fn schema_selection_excludes_metadata_from_prose_and_continues_after_parse_errors() {
    let directory = std::env::temp_dir().join(format!("omnicaliber-schema-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/front-matter-schema":{"options": {"schema":{}}},"omnicaliber/no-em-dash":{}}}"#,
    )
    .unwrap();
    std::fs::write(directory.join("broken.md"), "---\nTitle: [broken\n---\n").unwrap();
    std::fs::write(
        directory.join("valid.md"),
        "---\nTitle: Hidden—dash\n---\nBody—dash\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .current_dir(&directory)
        .args(["broken.md", "valid.md"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(stdout.matches("omnicaliber/no-em-dash:").count(), 1);
    assert!(stdout.contains("valid.md:4:"));
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("broken.md:")
    );
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .current_dir(&directory)
        .args(["--rule", "omnicaliber/no-em-dash", "valid.md"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(output.stdout)
            .unwrap()
            .matches("omnicaliber/no-em-dash:")
            .count(),
        2
    );
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn json5_discovery_and_scoped_rules_from_another_working_directory() {
    let directory = std::env::temp_dir().join(format!("omnicaliber-scoped-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let directory = directory.canonicalize().unwrap();
    let project = directory.join("project");
    std::fs::create_dir_all(project.join("docs")).unwrap();
    let config = project.join("omnicaliber.json5");
    std::fs::write(
        &config,
        r"{
        // Defaults remain active outside docs.
        rules: {'omnicaliber/no-em-dash': {}},
        overrides: [{files: ['docs/**/*.md'], rules: {
            'omnicaliber/no-em-dash': {enabled: false},
            'omnicaliber/front-matter-schema': {options: {schema: {required: ['Title']}}},
        }}],
    }",
    )
    .unwrap();
    std::fs::write(
        project.join("docs/post.md"),
        "---\nTitle: example\n---\none—two",
    )
    .unwrap();
    std::fs::write(project.join("other.md"), "one—two").unwrap();
    let execute = |cwd: &std::path::Path, args: &[&std::path::Path]| {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(cwd)
            .args(args)
            .output()
            .unwrap()
    };
    let output = execute(&project, &[std::path::Path::new("docs/post.md")]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let output = execute(
        &directory,
        &[
            std::path::Path::new("--config"),
            &config,
            std::path::Path::new("project/docs/post.md"),
            std::path::Path::new("project/other.md"),
        ],
    );
    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(!stdout.contains("post.md"));
    assert!(stdout.contains("other.md:1:4: warning: omnicaliber/no-em-dash"));
    std::fs::write(project.join("docs/post.md"), "one—two").unwrap();
    let output = execute(&project, &[std::path::Path::new("docs/post.md")]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .contains("omnicaliber/front-matter-schema")
    );

    // Ambiguous discovery fails, but an explicit config still works.
    let strict = project.join("omnicaliber.json");
    std::fs::write(&strict, "{\"rules\":{}}").unwrap();
    assert_eq!(
        execute(&project, &[std::path::Path::new("other.md")])
            .status
            .code(),
        Some(2)
    );
    assert_eq!(
        execute(
            &project,
            &[
                std::path::Path::new("--config"),
                &strict,
                std::path::Path::new("other.md")
            ]
        )
        .status
        .code(),
        Some(0)
    );
    std::fs::write(&strict, "{rules: {}, /* JSON5 only */}").unwrap();
    assert_eq!(
        execute(
            &project,
            &[
                std::path::Path::new("--config"),
                &strict,
                std::path::Path::new("other.md")
            ]
        )
        .status
        .code(),
        Some(2)
    );
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn unmatched_remote_override_does_not_load_credentials() {
    let directory = std::env::temp_dir().join(format!(
        "omnicaliber-scoped-provider-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("omnicaliber.json5"),
        r"{
        rules: {},
        overrides: [{files: ['remote/**/*.md'], rules: {'omnicaliber/unslop-jev': {}}}],
    }",
    )
    .unwrap();
    std::fs::write(directory.join("local.md"), "clean").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .current_dir(&directory)
        .args(["--env-file", "missing.env", "local.md"])
        .env_remove("OPENROUTER_API_KEY")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn html_stdin_and_explicit_format() {
    let result = run(
        &["--format", "html", "-"],
        "<p>café&mdash;aside</p>".as_bytes(),
    );
    assert_eq!(result.status.code(), Some(1));
    let output = String::from_utf8(result.stdout).unwrap();
    assert!(
        output.contains("-:1:9: error: omnicaliber/no-em-dash:"),
        "{output}"
    );
    assert!(output.contains("[8, 15): \"&mdash;\""), "{output}");
    assert_eq!(
        run(&["--format", "html", "-"], b"<script>\"&mdash;\"</script>")
            .status
            .code(),
        Some(0)
    );
    assert_eq!(run(&["--format", "bogus", "-"], b"").status.code(), Some(2));
    let unsupported = run(
        &[
            "--format",
            "html",
            "--config",
            "examples/unslop-jev.json",
            "--env-file",
            "missing.env",
            "-",
        ],
        b"<p>Text</p>",
    );
    assert_eq!(unsupported.status.code(), Some(2));
    assert!(
        String::from_utf8(unsupported.stderr)
            .unwrap()
            .contains("omnicaliber/unslop-jev does not support HTML")
    );
}

#[test]
fn html_extension_mixed_inputs_and_baselines() {
    let directory = std::env::temp_dir().join(format!("omnicaliber-html-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("page.HTML"), "<p>html&mdash;aside</p>").unwrap();
    std::fs::write(directory.join("note.md"), "markdown—aside").unwrap();
    let invoke = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(&directory)
            .args(args)
            .output()
            .unwrap()
    };
    let output = invoke(&["page.HTML", "note.md"]);
    assert_eq!(output.status.code(), Some(0));
    let diagnostics = String::from_utf8(output.stdout).unwrap();
    assert!(diagnostics.contains("page.HTML:1:8: warning: omnicaliber/no-em-dash:"));
    assert!(diagnostics.contains("note.md:1:9: warning: omnicaliber/no-em-dash:"));
    assert_eq!(
        invoke(&["--write-baseline", "accepted.json", "page.HTML", "note.md"])
            .status
            .code(),
        Some(0)
    );
    assert_eq!(
        invoke(&["--baseline", "accepted.json", "page.HTML", "note.md"])
            .status
            .code(),
        Some(0)
    );
    std::fs::write(
        directory.join("page.HTML"),
        "<p>html&mdash;aside</p><p>new—aside</p>",
    )
    .unwrap();
    assert_eq!(
        invoke(&["--baseline", "accepted.json", "page.HTML"])
            .status
            .code(),
        Some(0)
    );
    assert_eq!(
        invoke(&["--format", "markdown", "page.HTML"]).status.code(),
        Some(0)
    );
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn svg_stdin_markup_and_invalid_format_combinations() {
    let source = b"<svg xmlns='http://www.w3.org/2000/svg'><text>a&#8212;b</text></svg>";
    let result = run(&["--format", "svg", "-"], source);
    assert_eq!(result.status.code(), Some(1));
    assert!(
        String::from_utf8(result.stdout)
            .unwrap()
            .contains("&#8212;")
    );
    let result = run(
        &["--format", "svg", "--config", "examples/svg.json", "-"],
        source,
    );
    // Only omnicaliber/svg-viewbox (warning) and omnicaliber/no-em-dash (warning) fire on this markup;
    // the error-severity svg rules do not, so the run does not gate.
    assert_eq!(result.status.code(), Some(0));
    assert!(
        String::from_utf8(result.stdout)
            .unwrap()
            .contains("omnicaliber/svg-viewbox")
    );
    assert_eq!(
        run(&["--format", "svg", "-"], b"<svg/>").status.code(),
        Some(2)
    );
    assert_eq!(
        run(
            &["--config", "examples/svg.json", "--format", "markdown", "-"],
            source
        )
        .status
        .code(),
        Some(2)
    );
}

#[test]
fn svg_extension_and_baseline() {
    let directory = std::env::temp_dir().join(format!("omnicaliber-svg-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("image.SVG"),
        "<svg xmlns='http://www.w3.org/2000/svg'><text>a—b</text></svg>",
    )
    .unwrap();
    let invoke = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(&directory)
            .args(args)
            .output()
            .unwrap()
    };
    assert_eq!(invoke(&["image.SVG"]).status.code(), Some(0));
    assert_eq!(
        invoke(&["--write-baseline", "accepted.json", "image.SVG"])
            .status
            .code(),
        Some(0)
    );
    assert_eq!(
        invoke(&["--baseline", "accepted.json", "image.SVG"])
            .status
            .code(),
        Some(0)
    );
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn image_format_rejects_invalid_bytes_and_unsupported_rules() {
    let output = run(&["--format", "image", "-"], b"not an image");
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("PNG or JPEG")
    );
    let output = run(
        &["--format", "image", "--config", "examples/svg.json", "-"],
        b"",
    );
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("does not support images")
    );
}

#[cfg(unix)]
#[test]
fn image_cli_runs_ocr_and_reports_pixels() {
    use std::os::unix::fs::PermissionsExt;
    let root = std::env::temp_dir().join(format!("lint-image-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let engine = root.join("tesseract");
    std::fs::write(&engine, "#!/bin/sh\n/bin/cat >/dev/null\n[ \"$1 $2 $3 $4 $5\" = 'stdin stdout -l eng tsv' ] || exit 7\n/bin/cat <<'TSV'\nlevel\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n1\t1\t0\t0\t0\t0\t0\t0\t200\t100\t-1\t\n5\t1\t1\t1\t1\t1\t10\t20\t80\t15\t91\tHello—world\nTSV\n").unwrap();
    std::fs::set_permissions(&engine, std::fs::Permissions::from_mode(0o700)).unwrap();
    for (extension, signature) in [
        ("PNG", b"\x89PNG\r\n\x1a\n".as_slice()),
        ("jpg", &[0xff, 0xd8, 0xff]),
        ("jpeg", &[0xff, 0xd8, 0xff]),
    ] {
        let path = root.join(format!("sample.{extension}"));
        std::fs::write(&path, signature).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(workspace_root())
            .arg(&path)
            .env("PATH", &root)
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(1), "{result:?}");
        let output = String::from_utf8(result.stdout).unwrap();
        assert!(output.contains("omnicaliber/no-em-dash"));
        assert!(output.contains("pixels x=10 y=20 width=80 height=15"));
        assert!(output.contains("OCR confidence=91.00"));
        let result = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg(&path)
            .env("PATH", root.join("missing"))
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(2));
        assert!(
            String::from_utf8(result.stderr)
                .unwrap()
                .contains("cannot start Tesseract")
        );
    }
    std::fs::write(
        &engine,
        "#!/bin/sh\n/bin/cat >/dev/null\necho 'bad image' >&2\nexit 1\n",
    )
    .unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg(root.join("sample.PNG"))
        .env("PATH", &root)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2));
    let stderr = String::from_utf8(result.stderr).unwrap();
    assert!(stderr.contains("Tesseract failed"), "{stderr}");
    assert!(stderr.contains("bad image"), "{stderr}");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn html_seo_configuration_findings_and_unsupported_formats() {
    let directory = std::env::temp_dir().join(format!("omnicaliber-seo-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let config = directory.join("seo.json");
    std::fs::write(&config, r#"{"rules":{"omnicaliber/html-title-required":{},"omnicaliber/html-title-length":{"options": {"max_chars":5}},"omnicaliber/html-description-required":{},"omnicaliber/html-img-alt":{}}}"#).unwrap();
    let args = [
        "--config",
        config.to_str().unwrap(),
        "--format",
        "html",
        "-",
    ];
    assert_eq!(
        run(
            &args,
            b"<title>Short</title><meta name=description content=Summary><img alt=''>"
        )
        .status
        .code(),
        Some(0)
    );
    let output = run(&args, b"<title>Too long</title><img>");
    assert_eq!(output.status.code(), Some(0));
    let output = String::from_utf8(output.stdout).unwrap();
    assert!(output.contains("omnicaliber/html-title-length"));
    assert!(output.contains("omnicaliber/html-description-required"));
    assert!(output.contains("omnicaliber/html-img-alt"));
    for format in ["markdown", "svg"] {
        let output = run(
            &[
                "--config",
                config.to_str().unwrap(),
                "--format",
                format,
                "-",
            ],
            b"<svg/>",
        );
        assert_eq!(output.status.code(), Some(2));
        assert!(
            String::from_utf8(output.stderr)
                .unwrap()
                .contains("HTML rules require HTML input")
        );
    }
    assert!(
        String::from_utf8(run(&["--list-rules"], b"").stdout)
            .unwrap()
            .contains("omnicaliber/html-title-length")
    );
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn parallel_files_preserve_serial_output_and_errors() {
    let files = [
        "examples/em-dashes.md",
        "missing-concurrency.md",
        "examples/em-dashes.md",
        "-",
    ];
    let serial = run(
        &[&["--jobs", "1"][..], &files].concat(),
        "one—two".as_bytes(),
    );
    let parallel = run(
        &[&["--jobs", "4"][..], &files].concat(),
        "one—two".as_bytes(),
    );
    assert_eq!(serial.status.code(), Some(2));
    assert_eq!(parallel.status.code(), serial.status.code());
    assert_eq!(parallel.stdout, serial.stdout);
    assert_eq!(parallel.stderr, serial.stderr);
    for jobs in ["0", "257", "invalid"] {
        assert_eq!(run(&["--jobs", jobs, "-"], b"").status.code(), Some(2));
    }
}

#[cfg(unix)]
#[test]
fn file_workers_overlap_ocr_and_preserve_argument_order() {
    use std::os::unix::fs::PermissionsExt;
    let root = std::env::temp_dir().join(format!("lint-parallel-ocr-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/no-em-dash":{}}}"#,
    )
    .unwrap();
    for id in ["first", "second", "third"] {
        std::fs::write(
            root.join(format!("{id}.png")),
            [b"\x89PNG\r\n\x1a\n".as_slice(), id.as_bytes()].concat(),
        )
        .unwrap();
    }
    let engine = root.join("ocr");
    // The first worker cannot finish until the second starts. The third must
    // stay queued while these two occupy the bounded window.
    std::fs::write(&engine, r#"#!/bin/sh
input=$(/bin/cat)
case "$input" in
  *first) id=first; peer=second ;;
  *second) id=second; peer=first ;;
  *third) id=third ;;
esac
: > "$id.started"
if [ "$id" != third ]; then
  count=0
  while [ ! -f "$peer.started" ]; do
    count=$((count + 1))
    [ "$count" -lt 600 ] || { echo "peer OCR worker did not start" >&2; exit 8; }
    /bin/sleep 0.05
  done
  [ ! -f third.started ] || { echo "third OCR worker started too soon" >&2; exit 9; }
fi
if [ "$id" = first ]; then
  count=0
  while [ ! -f second.finished ]; do
    count=$((count + 1))
    [ "$count" -lt 600 ] || { echo "second OCR worker did not finish" >&2; exit 10; }
    /bin/sleep 0.05
  done
fi
: > "$id.finished"
echo '{"width":100,"height":100,"words":[{"text":"one—two","bounds":{"x":0,"y":0,"width":50,"height":10},"line":0}]}'
"#).unwrap();
    std::fs::set_permissions(&engine, std::fs::Permissions::from_mode(0o700)).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .current_dir(&root)
        .args([
            "--jobs",
            "2",
            "--ocr-command",
            "./ocr",
            "first.png",
            "second.png",
            "third.png",
        ])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    let output = String::from_utf8(result.stdout).unwrap();
    assert!(output.find("first.png:").unwrap() < output.find("second.png:").unwrap());
    assert!(output.find("second.png:").unwrap() < output.find("third.png:").unwrap());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn parallel_baselines_match_serial_and_fail_atomically() {
    let root = std::env::temp_dir().join(format!("lint-parallel-baseline-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/no-em-dash":{}}}"#,
    )
    .unwrap();
    for path in ["one.md", "two.html"] {
        std::fs::write(root.join(path), "one—two\r\nthree—four").unwrap();
    }
    for jobs in ["1", "4"] {
        let result = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(&root)
            .args([
                "--jobs",
                jobs,
                "--write-baseline",
                &format!("{jobs}.json"),
                "one.md",
                "two.html",
                "./one.md",
            ])
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(0), "{result:?}");
    }
    let serial = std::fs::read(root.join("1.json")).unwrap();
    assert_eq!(serial, std::fs::read(root.join("4.json")).unwrap());
    let matched = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .current_dir(&root)
        .args(["--jobs", "4", "--baseline", "1.json", "one.md", "two.html"])
        .output()
        .unwrap();
    assert_eq!(matched.status.code(), Some(0), "{matched:?}");
    assert!(matched.stdout.is_empty());
    let failed = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .current_dir(&root)
        .args([
            "--jobs",
            "4",
            "--write-baseline",
            "4.json",
            "one.md",
            "missing.md",
            "two.html",
        ])
        .output()
        .unwrap();
    assert_eq!(failed.status.code(), Some(2));
    assert_eq!(serial, std::fs::read(root.join("4.json")).unwrap());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn broken_stdout_exits_while_another_worker_waits_for_stdin() {
    use std::time::{Duration, Instant};
    let root = std::env::temp_dir().join(format!("lint-broken-output-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    // More output than a pipe can buffer guarantees a write after the reader closes.
    std::fs::write(root.join("input.md"), "one—two\n".repeat(2000)).unwrap();
    std::fs::write(
        root.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/no-em-dash":{}}}"#,
    )
    .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .current_dir(&root)
        .args(["--jobs", "2", "input.md", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let stdin = child.stdin.take().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let exited = loop {
        if child.try_wait().unwrap().is_some() {
            break true;
        }
        if Instant::now() >= deadline {
            child.kill().unwrap();
            break false;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let output = child.wait_with_output().unwrap();
    drop(stdin);
    std::fs::remove_dir_all(root).unwrap();
    assert!(
        exited,
        "CLI waited for stdin after stdout failed: {output:?}"
    );
    assert_eq!(output.status.code(), Some(2));
    assert!(!output.stderr.is_empty());
}

#[test]
fn standalone_schema_formats_locations_and_failures() {
    for (format, input, expected) in [
        (
            "json",
            "{\r\n  \"title\": 42\r\n}",
            "-:2:12: error: omnicaliber/json-schema:",
        ),
        (
            "yaml",
            "title: 42\n",
            "-:1:8: error: omnicaliber/json-schema:",
        ),
    ] {
        let args = [
            "--config",
            "examples/json-schema.json",
            "--format",
            format,
            "-",
        ];
        let result = run(&args, input.as_bytes());
        assert_eq!(result.status.code(), Some(1));
        assert!(String::from_utf8(result.stdout).unwrap().contains(expected));
        assert_eq!(run(&args, b"{").status.code(), Some(2));
    }
    assert_eq!(
        run(
            &[
                "--config",
                "examples/json-schema.json",
                "--format",
                "json",
                "-"
            ],
            br#"{"title": "valid"}"#
        )
        .status
        .code(),
        Some(0)
    );
    assert_eq!(
        run(
            &[
                "--config",
                "examples/json-schema.json",
                "--format",
                "markdown",
                "-"
            ],
            b"text"
        )
        .status
        .code(),
        Some(2)
    );
    assert_eq!(
        run(&["--format", "json", "-"], b"{}").status.code(),
        Some(2)
    );
    let directory = std::env::temp_dir().join(format!("omnicaliber-schema-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    for (name, content) in [
        ("input.JSON", "{\"title\": 42}"),
        ("input.yml", "title: 42"),
        ("input.yaml", "title: 42"),
    ] {
        let path = directory.join(name);
        std::fs::write(&path, content).unwrap();
        assert_eq!(
            run(
                &[
                    "--config",
                    "examples/json-schema.json",
                    path.to_str().unwrap()
                ],
                b""
            )
            .status
            .code(),
            Some(1)
        );
    }
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn ubiquitous_language_is_listed_and_empty_input_needs_no_remote_request() {
    let listed = run(&["--list-rules"], b"");
    assert!(
        String::from_utf8(listed.stdout)
            .unwrap()
            .contains("omnicaliber/ubiquitous-language-jev")
    );
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .current_dir(workspace_root())
        .args(["--config", "examples/ubiquitous-language.json", "-"])
        .env("OPENROUTER_API_KEY", "unused-test-key")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let unsupported = run(
        &[
            "--config",
            "examples/ubiquitous-language.json",
            "--format",
            "html",
            "-",
        ],
        b"<p>Text.</p>",
    );
    assert_eq!(unsupported.status.code(), Some(2));
    assert!(
        String::from_utf8(unsupported.stderr)
            .unwrap()
            .contains("does not support HTML")
    );
}

#[test]
fn budget_planning_counts_selected_candidates_without_credentials() {
    let output = run(
        &[
            "--config",
            "examples/ubiquitous-language.json",
            "--budget",
            "examples/budget.json5",
            "--plan",
            "--env-file",
            "does-not-exist.env",
            "-",
        ],
        b"First sentence. Second sentence.",
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["planning"], true);
    assert_eq!(report["entries"].as_array().unwrap().len(), 2);
    for entry in report["entries"].as_array().unwrap() {
        assert_eq!(entry["context"]["artifact"], "-");
        assert_eq!(
            entry["context"]["rule_id"],
            "omnicaliber/ubiquitous-language-jev"
        );
        assert!(entry["context"]["request_id"].as_u64().is_some());
    }
    assert_ne!(
        report["entries"][0]["context"]["request_id"],
        report["entries"][1]["context"]["request_id"]
    );

    assert!(report["estimated_usd"].as_f64().unwrap() > 0.0);
    assert_eq!(report["reported_usd"], 0.0);
    let output = run(
        &["--budget", "examples/budget.json5", "--plan", "-"],
        "local—finding".as_bytes(),
    );
    assert_eq!(output.status.code(), Some(0));
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(report["entries"].as_array().unwrap().is_empty());
    assert_eq!(report["optimization"]["savings_percent"], 0.0);
    assert_eq!(report["optimization"]["avoided_requests"], 0);
}

#[test]
fn git_plan_reports_hypothetical_savings_for_unchanged_files() {
    let root = std::env::temp_dir().join(format!("lint-git-plan-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .current_dir(&root)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    git(&["init"]);
    git(&["config", "user.name", "Test"]);
    git(&["config", "user.email", "test@example.com"]);
    git(&["config", "commit.gpgsign", "false"]);
    for name in ["same file.md", "changed.md"] {
        std::fs::write(root.join(name), "One sentence.").unwrap();
    }
    git(&["add", "."]);
    git(&["commit", "-m", "baseline"]);
    std::fs::write(
        root.join("changed.md"),
        "Changed sentence. Another sentence.",
    )
    .unwrap();
    git(&["add", "changed.md"]);
    std::fs::write(
        root.join("changed.md"),
        "Working sentence. Another sentence. Third sentence.",
    )
    .unwrap();
    std::fs::write(root.join("new.md"), "New sentence.").unwrap();
    let project = workspace_root();
    let plan = |reference: &str, jobs: &str| {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(&root)
            .args([
                "--plan",
                "--git-baseline",
                reference,
                "--jobs",
                jobs,
                "--config",
            ])
            .arg(project.join("examples/unslop-jev.json"))
            .arg("--budget")
            .arg(project.join("examples/budget.json5"))
            .args(["same file.md", "changed.md", "new.md", "same file.md"])
            .env_remove("OPENROUTER_API_KEY")
            .arg("--no-env-file")
            .output()
            .unwrap()
    };
    for jobs in ["1", "3"] {
        let result = plan("HEAD", jobs);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        let optimization = &report["optimization"];
        assert_eq!(optimization["full_requests"], 5);
        assert_eq!(optimization["optimized_requests"], 4);
        assert_eq!(optimization["avoided_requests"], 1);
        let full = optimization["full_estimated_usd"].as_f64().unwrap();
        let optimized = optimization["optimized_estimated_usd"].as_f64().unwrap();
        let savings = optimization["estimated_savings_usd"].as_f64().unwrap();
        assert!(savings > 0.0 && optimized < full);
        assert!((full - optimized - savings).abs() < 1e-12);
        assert!(
            report["git_baseline"]["assumption"]
                .as_str()
                .unwrap()
                .contains("hypothetical")
        );
        assert_eq!(report["git_baseline"]["commit"].as_str().unwrap().len(), 40);
    }
    assert_eq!(plan("nonexistent-ref", "1").status.code(), Some(2));
    git(&["add", "."]);
    git(&["commit", "-m", "all checked"]);
    let report: serde_json::Value = serde_json::from_slice(&plan("HEAD", "3").stdout).unwrap();
    assert_eq!(report["optimization"]["optimized_requests"], 0);
    assert_eq!(report["optimization"]["optimized_estimated_usd"], 0.0);
    assert_eq!(report["optimization"]["savings_percent"], 100.0);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn decision_cache_controls_do_not_create_storage_for_local_or_planning_runs() {
    let root = std::env::temp_dir().join(format!("lint-cache-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let cache = root.join("cache");
    let cache_arg = cache.to_str().unwrap();
    assert_eq!(
        run(&["--cache-dir", cache_arg, "-"], b"Clean.")
            .status
            .code(),
        Some(0)
    );
    assert!(!cache.exists());
    let plan = run(
        &[
            "--config",
            "examples/unslop-jev.json",
            "--budget",
            "examples/budget.json5",
            "--plan",
            "--cache-dir",
            cache_arg,
            "-",
        ],
        b"Clean.",
    );
    assert_eq!(
        plan.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&plan.stderr)
    );
    assert!(!cache.exists());
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&plan.stdout).unwrap()["cached_decisions"],
        0
    );
    for value in ["0", "31536001"] {
        assert_eq!(
            run(&["--cache-ttl-seconds", value, "-"], b"").status.code(),
            Some(2)
        );
    }
}

#[test]
fn decision_cache_bypass_avoids_storage_even_for_remote_rules() {
    let root = std::env::temp_dir().join(format!("lint-cache-bypass-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let budget = root.join("budget.json");
    std::fs::write(
        &budget,
        r#"{
        "source":"test", "budget_usd":0,
        "models":{"typesafe/jev-1.14":{"per_request":1,"input_per_million":0,
        "output_per_million":0,"bytes_per_token":4,"output_tokens":0}}
    }"#,
    )
    .unwrap();
    let document = root.join("input.md");
    std::fs::write(&document, "Clean.").unwrap();
    let cache = root.join("cache");
    let command = |bypass: bool| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        cmd.current_dir(workspace_root());
        cmd.args([
            "--config",
            "examples/unslop-jev.json",
            "--no-env-file",
            "--budget",
        ])
        .arg(&budget)
        .arg("--cache-dir")
        .arg(&cache)
        .arg(&document)
        .env("OPENROUTER_API_KEY", "test-key");
        if bypass {
            cmd.arg("--no-cache");
        }
        cmd.output().unwrap()
    };
    let bypass = command(true);
    assert_eq!(bypass.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&bypass.stderr).contains("budget exhausted"));
    assert!(!cache.exists());
    let cached = command(false);
    assert_eq!(cached.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&cached.stderr).contains("budget exhausted"));
    assert!(cache.join("decisions.sqlite3").exists());
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn slop_prose_and_html_are_local_and_keep_evidence() {
    let args = [
        "--config",
        "examples/slop-quality.json5",
        "--rule",
        "omnicaliber/repeated-sentence",
        "-",
    ];
    let sentence = "These eight ordinary words make this sentence long enough.";
    let result = run(&args, format!("{sentence}\n\n{sentence}").as_bytes());
    assert_eq!(result.status.code(), Some(0));
    let output = String::from_utf8(result.stdout).unwrap();
    assert!(output.contains("omnicaliber/repeated-sentence"));
    assert!(output.contains("-:1:1: UTF-8 bytes"));
    assert!(output.contains("-:3:1: UTF-8 bytes"));
    let root = std::env::temp_dir().join(format!("lint-slop-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let config = root.join("config.json");
    std::fs::write(
        &config,
        r#"{"rules":{"omnicaliber/html-placeholder-link":{}}}"#,
    )
    .unwrap();
    let args = [
        "--config",
        config.to_str().unwrap(),
        "--format",
        "html",
        "-",
    ];
    assert_eq!(run(&args, b"<a href='#'>Buy</a>").status.code(), Some(0));
    assert_eq!(run(&args, b"<a href='/buy'>Buy</a>").status.code(), Some(0));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn visual_png_planning_skips_ocr_and_rejects_unsupported_formats() {
    let root = std::env::temp_dir().join(format!("lint-visual-plan-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let config = root.join("config.json");
    let image = root.join("image.png");
    std::fs::write(&config, r#"{"rules":{"omnicaliber/image-visual-jev":{}}}"#).unwrap();
    std::fs::write(
        &image,
        resvg::tiny_skia::Pixmap::new(8, 4)
            .unwrap()
            .encode_png()
            .unwrap(),
    )
    .unwrap();
    let invoke = |format: &str| {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(workspace_root())
            .args([
                "--config",
                config.to_str().unwrap(),
                "--format",
                format,
                "--budget",
                "examples/budget.json5",
                "--plan",
                "--no-env-file",
                "--ocr-command",
                "/nonexistent-ocr",
                image.to_str().unwrap(),
            ])
            .env_remove("OPENROUTER_API_KEY")
            .output()
            .unwrap()
    };
    let output = invoke("image");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["entries"].as_array().unwrap().len(), 1);
    assert_eq!(invoke("html").status.code(), Some(2));
    std::fs::write(&image, b"not a PNG").unwrap();
    let output = invoke("image");
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("decodable PNG")
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn structured_examples_report_source_and_record_identity() {
    // omnicaliber/json-schema is error-severity and gates the run; omnicaliber/no-em-dash and
    // omnicaliber/em-dash-frequency are advisory, so a record with only those exits 0.
    for (config, path, count, exit) in [
        (
            "examples/structured-api.json",
            "examples/structured/api.yaml",
            3,
            1,
        ),
        (
            "examples/structured-dataset.json",
            "examples/structured/conversations.jsonl",
            2,
            0,
        ),
    ] {
        let output = run(&["--config", config, path], b"");
        assert_eq!(output.status.code(), Some(exit), "{output:?}");
        let text = String::from_utf8(output.stdout).unwrap();
        assert_eq!(text.matches("  structured: ").count(), count, "{text}");
        assert!(text.contains("record_id"));
    }
    let result = run(&["--config", "examples/structured-dataset.json", "--format", "jsonl", "-"], b"bad\n{\"id\":\"a\",\"messages\":[{\"role\":\"assistant\",\"content\":\"one\\u2014two\"}]}\n");
    assert_eq!(result.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&result.stderr).contains("JSONL line 1"));
    let text = String::from_utf8(result.stdout).unwrap();
    assert!(text.contains("-:2:"));
    assert!(text.contains("\"record_line\":2"));
    assert!(text.contains("\"field_pointer\":\"/messages/0/content\""));
}

#[test]
fn ndjson_detection_and_failed_jsonl_do_not_overwrite_baselines() {
    let root = std::env::temp_dir().join(format!("structured-cli-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let config = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/json-schema.json");
    std::fs::write(root.join("input.NDJSON"), "{\"title\":3}\nbroken\n").unwrap();
    std::fs::write(root.join("baseline.json"), "keep this file").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .current_dir(&root)
        .args([
            "--config",
            config.to_str().unwrap(),
            "--write-baseline",
            "baseline.json",
            "input.NDJSON",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert_eq!(
        std::fs::read_to_string(root.join("baseline.json")).unwrap(),
        "keep this file"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn email_stdin_selection_and_unsupported_formats() {
    let args = [
        "--config",
        "examples/email.json",
        "--format",
        "email",
        "--rule",
        "omnicaliber/email-unresolved-template",
        "-",
    ];
    let result = run(&args, b"Subject: Hi {{name}}\n\nHello");
    assert_eq!(result.status.code(), Some(1));
    let output = String::from_utf8(result.stdout).unwrap();
    assert!(
        output.contains("-:1:13: error: omnicaliber/email-unresolved-template:"),
        "{output}"
    );
    assert!(output.contains("{{name}}"));
    assert_eq!(
        run(&args, b"Subject: Hi Ada\n\nHello").status.code(),
        Some(0)
    );
    assert_eq!(
        run(&args, b"Content-Transfer-Encoding: base64\n\n%%%")
            .status
            .code(),
        Some(2)
    );
    let wrong = run(
        &[
            "--config",
            "examples/email.json",
            "--format",
            "markdown",
            "-",
        ],
        b"text",
    );
    assert_eq!(wrong.status.code(), Some(2));
    assert!(
        String::from_utf8(wrong.stderr)
            .unwrap()
            .contains("email rules require email input")
    );
    let wrong = run(
        &[
            "--config",
            "examples/html-seo.json",
            "--format",
            "email",
            "-",
        ],
        b"Subject: hello\n\nbody",
    );
    assert_eq!(wrong.status.code(), Some(2));
    assert!(
        String::from_utf8(wrong.stderr)
            .unwrap()
            .contains("does not support email")
    );
}

#[test]
fn email_extensions_overrides_mixed_inputs_and_baselines() {
    let directory = std::env::temp_dir().join(format!("omnicaliber-email-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("mail.EML"), "Subject: Hi {{name}}\n\nHello").unwrap();
    std::fs::write(directory.join("note.md"), "clean prose").unwrap();
    std::fs::write(
        directory.join("omnicaliber.json"),
        r#"{
        "rules": {},
        "overrides": [{"files": ["*.EML"], "rules": {"omnicaliber/email-unresolved-template": {}}}]
    }"#,
    )
    .unwrap();
    let invoke = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(&directory)
            .args(args)
            .output()
            .unwrap()
    };
    let result = invoke(&["mail.EML", "note.md"]);
    assert_eq!(
        result.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(
        String::from_utf8(result.stdout)
            .unwrap()
            .contains("mail.EML:1:13: error: omnicaliber/email-unresolved-template:")
    );
    assert_eq!(
        invoke(&["--write-baseline", "accepted.json", "mail.EML", "note.md"])
            .status
            .code(),
        Some(0)
    );
    assert_eq!(
        invoke(&["--baseline", "accepted.json", "mail.EML", "note.md"])
            .status
            .code(),
        Some(0)
    );
    std::fs::write(
        directory.join("mail.EML"),
        "Subject: Hi {{name}}\n\nHello {{company}}",
    )
    .unwrap();
    assert_eq!(
        invoke(&["--baseline", "accepted.json", "mail.EML"])
            .status
            .code(),
        Some(1)
    );
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn csv_detection_stdin_and_incomplete_runs() {
    let result = run(
        &[
            "--config",
            "examples/csv.json",
            "examples/structured/catalog.csv",
        ],
        b"",
    );
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    let text = String::from_utf8_lossy(&result.stdout);
    assert!(text.contains("\"record_id\":\"002\""));
    assert!(text.contains("\"field_pointer\":\"/description\""));
    assert!(text.contains("\"coarse\":true"));
    for (source, code) in [
        ("id,description\n001,clean\n", 0),
        ("id,description\n001,bad—text\n", 0),
        ("id,description\nbroken\n002,bad—text\n", 2),
        ("id,id\n001,002", 2),
    ] {
        let result = run(
            &["--config", "examples/csv.json", "--format", "csv", "-"],
            source.as_bytes(),
        );
        assert_eq!(result.status.code(), Some(code), "{result:?}");
    }
    let result = run(
        &["--config", "examples/csv.json", "--format", "csv", "-"],
        &[0xff],
    );
    assert_eq!(result.status.code(), Some(2));
}

#[tokio::test]
async fn structured_cli_agrees_with_library_for_partial_input_and_empty_plan() {
    use omnicaliber_core::{
        artifacts::structured::Input, config::Config, execution::lint_structured,
    };
    // The in-process comparison evaluates omnicaliber/no-em-dash, which lives in the
    // rules-unslop crate (ADR 0025); install its providers. The spawned CLI
    // installs them itself. Fixtures resolve from the repo root.

    let root = workspace_root();
    let config = serde_json::from_str::<Config>(
        &std::fs::read_to_string(root.join("examples/structured-dataset.json")).unwrap(),
    )
    .unwrap()
    .compile(common::registry(), &root)
    .unwrap();
    let source = b"bad\n{\"id\":\"a\",\"messages\":[{\"role\":\"assistant\",\"content\":\"one\\u2014two\"}]}\n";
    let input = Input::parse_jsonl(std::str::from_utf8(source).unwrap());
    let rules = [common::rule(
        "omnicaliber/no-em-dash",
        serde_json::json!({}),
    )];
    let report = lint_structured(&input, &config.structured(None).unwrap(), &rules, None).await;
    assert!(!report.planned());
    let report = report.into_artifacts().remove(0);
    let output = run(
        &[
            "--config",
            "examples/structured-dataset.json",
            "--rule",
            "omnicaliber/no-em-dash",
            "--format",
            "jsonl",
            "-",
        ],
        source,
    );
    assert_eq!(output.status.code(), Some(2));
    let text = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        text.matches("  structured: ").count(),
        report.findings().len()
    );
    assert!(
        text.contains(
            &serde_json::to_string(
                report.findings()[0].fragments[0]
                    .structured
                    .as_ref()
                    .unwrap()
            )
            .unwrap()
        )
    );
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains(&report.execution_errors()[0].message)
    );
    let output = run(
        &[
            "--config",
            "examples/json-schema.json",
            "--format",
            "jsonl",
            "--budget",
            "examples/budget.json5",
            "--plan",
            "-",
        ],
        b"",
    );
    assert_eq!(output.status.code(), Some(0));
    let plan: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(plan["planning"], true);
    assert!(plan["entries"].as_array().unwrap().is_empty());
}

#[test]
fn watch_rejects_stdin_and_requires_the_flag() {
    // stdin has no inode to watch.
    assert_eq!(run(&["--watch", "-"], b"").status.code(), Some(2));
    // Watch re-runs continuously; a one-shot cost estimate is incompatible.
    assert_eq!(
        run(&["--watch", "--plan", "doc.md"], b"").status.code(),
        Some(2)
    );
    // The tuning options only make sense alongside --watch.
    assert_eq!(
        run(&["--watch-debounce-ms", "100", "doc.md"], b"")
            .status
            .code(),
        Some(2)
    );
    assert_eq!(run(&["--watch-poll", "doc.md"], b"").status.code(), Some(2));
}

#[test]
fn watch_reruns_the_pipeline_on_edits() {
    use std::io::Read;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    let dir = std::env::temp_dir().join(format!("lint-watch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let doc = dir.join("doc.md");
    std::fs::write(&doc, "clean prose here\n").unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .current_dir(&dir)
        .args(["--watch", "--watch-debounce-ms", "50", "doc.md"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let collected = Arc::new(Mutex::new(Vec::new()));
    let reader = {
        let collected = Arc::clone(&collected);
        std::thread::spawn(move || {
            let mut buffer = [0u8; 4096];
            while let Ok(read) = stdout.read(&mut buffer) {
                if read == 0 {
                    break;
                }
                collected.lock().unwrap().extend_from_slice(&buffer[..read]);
            }
        })
    };

    // Let the initial clean run settle, then introduce a finding with an atomic
    // save: write a temp file and rename it over the original, replacing the
    // inode the way editors do. The directory watch must still see the change.
    std::thread::sleep(Duration::from_millis(500));
    let temp = dir.join(".doc.md.swap");
    std::fs::write(&temp, "bad\u{2014}prose here\n").unwrap();
    std::fs::rename(&temp, &doc).unwrap();

    // Native file events are not instantaneous; poll generously before giving up.
    let found = (0..100).any(|_| {
        std::thread::sleep(Duration::from_millis(100));
        String::from_utf8_lossy(&collected.lock().unwrap()).contains("omnicaliber/no-em-dash")
    });

    child.kill().unwrap();
    child.wait().unwrap();
    reader.join().unwrap();
    std::fs::remove_dir_all(&dir).ok();
    assert!(found, "watch did not re-run and report the edit's finding");
}

#[test]
#[cfg(unix)]
fn watch_kills_in_flight_ocr_on_a_superseding_edit() {
    use std::io::Read;
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};

    let dir = std::env::temp_dir().join(format!("lint-watch-cancel-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let image = dir.join("img.png");
    // Eight PNG magic bytes suffice; the stub OCR command never inspects them.
    std::fs::write(&image, b"\x89PNG\r\n\x1a\n").unwrap();

    // A stub OCR command that records its PID and then blocks. If the watcher
    // cancels the superseded cycle, this is killed here, before it reads its input,
    // sleeps out the block, or writes its completion marker.
    let started = dir.join("started.pid");
    let completed = dir.join("completed");
    let ocr = dir.join("slow-ocr");
    std::fs::write(
        &ocr,
        format!(
            "#!/bin/sh\necho $$ > {started}\n/bin/cat >/dev/null\nsleep 10\ntouch {completed}\n\
             echo '{{\"width\":1,\"height\":1,\"words\":[]}}'\n",
            started = started.display(),
            completed = completed.display(),
        ),
    )
    .unwrap();
    std::fs::set_permissions(&ocr, std::fs::Permissions::from_mode(0o700)).unwrap();

    // Native backends can omit events for identical-byte atomic replacements.
    // Polling isolates the cancellation contract from that event-delivery behavior.
    let mut child = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .current_dir(&dir)
        .args([
            "--watch",
            "--watch-poll",
            "--watch-debounce-ms",
            "50",
            "--format",
            "image",
            "--ocr-command",
        ])
        .arg(&ocr)
        .arg("img.png")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();

    // The first cycle starts on launch; wait for its extraction to be mid-flight.
    let deadline = Instant::now() + Duration::from_secs(10);
    while !started.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(started.exists(), "OCR extraction never started");
    let mut pid = String::new();
    std::fs::File::open(&started)
        .unwrap()
        .read_to_string(&mut pid)
        .unwrap();
    let pid = pid.trim().to_owned();

    // Supersede the in-flight extraction with an atomic rename, as an editor saves.
    let temp = dir.join(".img.png.swap");
    std::fs::write(&temp, b"\x89PNG\r\n\x1a\n").unwrap();
    std::fs::rename(&temp, &image).unwrap();

    // The superseded extraction must die well before its 10s block would elapse;
    // were it not cancelled, this PID would stay alive until then.
    let alive = |pid: &str| {
        std::process::Command::new("/bin/kill")
            .args(["-0", pid])
            .output()
            .unwrap()
            .status
            .success()
    };
    let killed = (0..80).any(|_| {
        std::thread::sleep(Duration::from_millis(100));
        !alive(&pid)
    });

    child.kill().unwrap();
    child.wait().unwrap();
    let saw_completion = completed.exists();
    std::fs::remove_dir_all(&dir).ok();
    assert!(killed, "superseded OCR extraction was not killed");
    assert!(
        !saw_completion,
        "superseded OCR extraction ran to completion"
    );
}

#[test]
fn min_severity_and_quiet_filter_display_without_changing_the_gate() {
    let directory =
        std::env::temp_dir().join(format!("omnicaliber-min-severity-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let invoke = |config: &str, args: &[&str]| {
        std::fs::write(directory.join("omnicaliber.json"), config).unwrap();
        std::fs::write(directory.join("input.md"), "one—two—three\n").unwrap();
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(&directory)
            .args(args)
            .arg("input.md")
            .output()
            .unwrap()
    };

    // omnicaliber/no-em-dash defaults to `warning`; omnicaliber/em-dash-frequency to `info`.
    let advisory = r#"{"rules":{"omnicaliber/no-em-dash":{},"omnicaliber/em-dash-frequency":{"options": {"max_per_1000_words":0}}}}"#;

    // Unfiltered: both severities print, and advisory findings do not fail the run.
    let shown = invoke(advisory, &[]);
    let out = String::from_utf8(shown.stdout).unwrap();
    assert_eq!(shown.status.code(), Some(0));
    assert!(out.contains("warning: omnicaliber/no-em-dash:"), "{out}");
    assert!(
        out.contains("info: omnicaliber/em-dash-frequency:"),
        "{out}"
    );

    // Floor at `warning` hides the `info` finding but keeps the `warning` one;
    // the exit code is unchanged.
    let warned = invoke(advisory, &["--min-severity", "warning"]);
    let out = String::from_utf8(warned.stdout).unwrap();
    assert_eq!(warned.status.code(), Some(0));
    assert!(out.contains("warning: omnicaliber/no-em-dash:"), "{out}");
    assert!(!out.contains("omnicaliber/em-dash-frequency:"), "{out}");

    // `--quiet` (sugar for `--min-severity error`) hides every advisory finding,
    // and the run still exits 0 because nothing gated.
    for quiet in [vec!["--quiet"], vec!["--min-severity", "error"]] {
        let hushed = invoke(advisory, &quiet);
        let out = String::from_utf8(hushed.stdout).unwrap();
        assert_eq!(hushed.status.code(), Some(0), "{quiet:?}");
        assert!(out.is_empty(), "{out}");
    }

    // An `error`-severity finding is never hidden by a display filter, and the
    // gate still fails: filtering is a view, gating is policy.
    let blocking = r#"{"rules":{"omnicaliber/no-em-dash":{"severity":"error"}}}"#;
    let gated = invoke(blocking, &["--quiet"]);
    let out = String::from_utf8(gated.stdout).unwrap();
    assert_eq!(gated.status.code(), Some(1));
    assert!(out.contains("error: omnicaliber/no-em-dash:"), "{out}");

    // The view filter and the quiet alias are one concern, so they conflict.
    assert_eq!(
        invoke(advisory, &["--quiet", "--min-severity", "warning"])
            .status
            .code(),
        Some(2)
    );

    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn output_format_json_is_a_versioned_document() {
    // Run from the crate root so the repo config overrides omnicaliber/no-em-dash to `error`.
    let result = run(&["--output-format", "json", "-"], "a — b".as_bytes());
    assert_eq!(result.status.code(), Some(1));
    let document: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(document["version"], 2);
    assert_eq!(document["completion"], "complete");
    assert_eq!(document["gate"], "findings");
    let artifact = &document["artifacts"][0];
    assert_eq!(artifact["path"], "-");
    let finding = &artifact["findings"][0];
    assert_eq!(finding["rule_id"], "omnicaliber/no-em-dash");
    assert_eq!(finding["producer"]["runner"], "builtin");
    assert_eq!(finding["severity"], "error");
    let fragment = &finding["fragments"][0];
    assert_eq!(fragment["line"], 1);
    assert!(fragment["column"].is_number());
    assert!(fragment["span"]["start"].is_number());
    assert!(fragment["span"]["end"].is_number());
    assert!(artifact["snapshot"].is_object());
}

#[test]
fn output_format_sarif_is_a_2_1_0_log() {
    let result = run(&["--output-format", "sarif", "-"], "a — b".as_bytes());
    assert_eq!(result.status.code(), Some(1));
    let log: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(log["version"], "2.1.0");
    let run0 = &log["runs"][0];
    assert_eq!(run0["tool"]["driver"]["name"], "omnicaliber");
    // Rule metadata is present and referenced by index, as GitHub expects.
    assert_eq!(
        run0["tool"]["driver"]["rules"][0]["id"],
        "omnicaliber/no-em-dash"
    );
    let result0 = &run0["results"][0];
    assert_eq!(result0["ruleId"], "omnicaliber/no-em-dash");
    assert_eq!(result0["properties"]["runner"], "builtin");
    assert_eq!(result0["ruleIndex"], 0);
    assert_eq!(result0["level"], "error");
    assert_eq!(result0["kind"], "fail");
    let region = &result0["locations"][0]["physicalLocation"]["region"];
    assert!(region["startLine"].is_number());
    assert!(region["byteOffset"].is_number());
    assert!(region["byteLength"].is_number());

    let native = omnicaliber_core::execution::lint_document_sync(
        &omnicaliber_core::Document::parse("a — b"),
        &[common::rule(
            "omnicaliber/no-em-dash",
            serde_json::json!({}),
        )],
    );
    let expected = omnicaliber_core::finding_management::baseline::diagnostic_digest(
        &native.artifacts()[0].findings()[0],
    )
    .unwrap();
    assert_eq!(
        result0["partialFingerprints"]["omnicaliberEvidence/v1"],
        expected
    );
}

#[test]
fn output_format_is_a_view_and_never_changes_the_exit_code() {
    // A finding exits 1 and a clean run exits 0 under every format, because format
    // selection is a pure view over the already-gated findings.
    for (input, expected) in [("a — b", Some(1)), ("clean prose", Some(0))] {
        let bytes = input.as_bytes();
        let text = run(&["-"], bytes).status.code();
        assert_eq!(text, expected, "text {input:?}");
        assert_eq!(
            run(&["--output-format", "json", "-"], bytes).status.code(),
            expected,
            "json {input:?}"
        );
        assert_eq!(
            run(&["--output-format", "sarif", "-"], bytes).status.code(),
            expected,
            "sarif {input:?}"
        );
    }
    // A clean run still emits a valid, empty document.
    let clean = run(&["--output-format", "sarif", "-"], b"clean prose");
    let log: serde_json::Value = serde_json::from_slice(&clean.stdout).unwrap();
    assert_eq!(log["runs"][0]["results"].as_array().unwrap().len(), 0);
}

#[test]
fn aggregate_output_formats_are_rejected_in_watch_mode() {
    // A named input isolates the aggregate-format rejection from the separate
    // stdin-in-watch rejection; validation runs before any file is read.
    let result = run(
        &["--watch", "--output-format", "sarif", "nonexistent.md"],
        b"",
    );
    assert_eq!(result.status.code(), Some(2));
    assert!(
        String::from_utf8(result.stderr)
            .unwrap()
            .contains("--output-format json and sarif are not supported with --watch")
    );
}

#[test]
fn explain_prints_rule_documentation() {
    let output = run(&["--explain", "omnicaliber/no-em-dash"], b"");
    assert_eq!(output.status.code(), Some(0));
    let text = String::from_utf8(output.stdout).unwrap();
    // The three sections a rule doc always carries.
    assert!(text.contains("What it does:"));
    assert!(text.contains("Why it matters:"));
    assert!(text.contains("How to fix:"));
    // The facts line and a fragment of the rationale.
    assert!(text.contains("warning severity, prose"));
    assert!(text.contains("AI-writing tell"));
}

#[test]
fn explain_rejects_unknown_rule() {
    let output = run(&["--explain", "not-a-rule"], b"");
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("unknown rule: not-a-rule")
    );
}

#[test]
fn aggregate_output_is_deterministically_ordered_across_files() {
    // Workers complete out of input order, so the document must be sorted to stay
    // stable across runs. Two files, passed reverse-sorted, each with a finding.
    let directory = std::env::temp_dir().join(format!("omnicaliber-order-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("b.md"), "beta — two").unwrap();
    std::fs::write(directory.join("a.md"), "alpha — one").unwrap();
    let invoke = || {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .args([
                "--rule",
                "omnicaliber/no-em-dash",
                "--output-format",
                "json",
                "b.md",
                "a.md",
            ])
            .current_dir(&directory)
            .output()
            .unwrap()
            .stdout
    };
    let first = invoke();
    let document: serde_json::Value = serde_json::from_slice(&first).unwrap();
    let paths: Vec<&str> = document["artifacts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|finding| finding["path"].as_str().unwrap())
        .collect();
    assert_eq!(
        paths,
        ["a.md", "b.md"],
        "sorted by path, not argument order"
    );
    for _ in 0..3 {
        assert_eq!(invoke(), first, "stable across runs");
    }
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn explain_needs_no_input_files_and_conflicts_with_list_rules() {
    // No file arguments are required alongside --explain.
    assert_eq!(
        run(&["--explain", "omnicaliber/svg-visual-jev"], b"")
            .status
            .code(),
        Some(0)
    );
    // --explain and --list-rules are mutually exclusive.
    assert_eq!(
        run(
            &["--explain", "omnicaliber/no-em-dash", "--list-rules"],
            b""
        )
        .status
        .code(),
        Some(2)
    );
}

#[test]
fn discovers_directories_globs_and_ignores() {
    // A tree with a nested lintable file, a non-lintable extension, a hidden
    // file, a gitignored file, and a gitignored directory.
    let directory =
        std::env::temp_dir().join(format!("omnicaliber-discovery-{}", std::process::id()));
    let docs = directory.join("docs");
    std::fs::create_dir_all(docs.join("sub")).unwrap();
    std::fs::create_dir_all(directory.join("node_modules")).unwrap();
    for (path, body) in [
        ("docs/a.md", "a—one"),
        ("docs/sub/b.md", "b—two"),
        ("docs/c.txt", "c—txt"),
        ("docs/skip.md", "s—kip"),
        ("docs/.hidden.md", "h—idden"),
        ("node_modules/d.md", "n—m"),
    ] {
        std::fs::write(directory.join(path), body).unwrap();
    }
    std::fs::write(
        directory.join(".gitignore"),
        "docs/skip.md\nnode_modules/\n",
    )
    .unwrap();

    let invoke = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(&directory)
            .args(args)
            .output()
            .unwrap()
    };
    let paths = |output: &Output| String::from_utf8(output.stdout.clone()).unwrap();

    // A glob recurses, respects .gitignore, skips hidden files and non-lintable
    // extensions, and reports in sorted order. omnicaliber/no-em-dash is a warning here, so
    // the run still exits 0; the diagnostics name which files were checked.
    let globbed = invoke(&["docs/**/*.md"]);
    assert_eq!(globbed.status.code(), Some(0));
    let out = paths(&globbed);
    assert!(out.contains("docs/a.md:"), "{out}");
    assert!(out.contains("docs/sub/b.md:"), "{out}");
    assert!(!out.contains("skip.md"), "{out}");
    assert!(!out.contains(".hidden.md"), "{out}");
    assert!(!out.contains("c.txt"), "{out}");
    assert!(!out.contains("node_modules"), "{out}");

    // A bare directory walks the same way as `<dir>/**`.
    let walked = paths(&invoke(&["docs"]));
    assert!(walked.contains("docs/a.md:"), "{walked}");
    assert!(walked.contains("docs/sub/b.md:"), "{walked}");
    assert!(!walked.contains("skip.md"), "{walked}");

    // --no-ignore stops reading .gitignore, so the ignored file reappears; a
    // hidden file is still skipped because that is a separate default.
    let unignored = paths(&invoke(&["--no-ignore", "docs/**/*.md"]));
    assert!(unignored.contains("docs/skip.md:"), "{unignored}");
    assert!(!unignored.contains(".hidden.md"), "{unignored}");

    // A literal path is always checked, even when .gitignore would exclude it:
    // filtering applies to discovery, not to an explicitly named file.
    let literal = paths(&invoke(&["docs/skip.md"]));
    assert!(literal.contains("docs/skip.md:"), "{literal}");

    // An existing file whose name contains a glob metacharacter stays reachable
    // by naming it: an existing path wins over glob interpretation.
    std::fs::write(directory.join("lit[1].md"), "w—eird").unwrap();
    let bracketed = paths(&invoke(&["lit[1].md"]));
    assert!(bracketed.contains("lit[1].md:"), "{bracketed}");

    // An explicit --format treats every discovered file as that format, so the
    // extension filter no longer applies and the .txt file is checked too.
    let forced = paths(&invoke(&["--format", "markdown", "docs/**/*"]));
    assert!(forced.contains("docs/c.txt:"), "{forced}");

    // A glob that matches nothing is a usage error, like an unmatched pattern.
    let unmatched = invoke(&["docs/**/*.rst"]);
    assert_eq!(unmatched.status.code(), Some(2));
    assert!(
        String::from_utf8(unmatched.stderr)
            .unwrap()
            .contains("no lintable files matched")
    );

    // A directory with no lintable files is likewise an error rather than an
    // empty, silently-successful run.
    let empty = directory.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    std::fs::write(empty.join("only.txt"), "x—y").unwrap();
    assert_eq!(invoke(&["empty"]).status.code(), Some(2));

    std::fs::remove_dir_all(&directory).unwrap();
}

/// Wire `--fix` into the built-in `check` command (ADR 0019, internal/147). The
/// only built-in rule that declares a fix today is `omnicaliber/repeated-sentence`, whose
/// fix is `unsafe` (deleting prose is a surprising bulk change), so these tests
/// drive it with `--unsafe-fixes` and confirm the safe default leaves it be.
#[test]
fn fix_applies_tier_gated_fixes_and_reports_survivors() {
    let directory = std::env::temp_dir().join(format!("omnicaliber-fix-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/repeated-sentence":{}}}"#,
    )
    .unwrap();
    let invoke = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(&directory)
            .args(args)
            .output()
            .unwrap()
    };
    let duplicate = "The quick brown fox jumps over the lazy dog. \
                     The quick brown fox jumps over the lazy dog.\n";
    let write = || std::fs::write(directory.join("a.md"), duplicate).unwrap();
    let read = || std::fs::read_to_string(directory.join("a.md")).unwrap();

    // The safe default admits no unsafe fix: the file is untouched and the
    // finding still reports. A warning does not gate, so the run exits 0.
    write();
    let safe = invoke(&["--fix", "a.md"]);
    assert_eq!(safe.status.code(), Some(0));
    assert_eq!(read(), duplicate, "safe --fix must not apply an unsafe fix");
    assert!(
        String::from_utf8(safe.stdout)
            .unwrap()
            .contains("omnicaliber/repeated-sentence:"),
        "the unfixed finding still reports"
    );

    // `--unsafe-fixes` applies the deletion, rewrites the file, and re-checks: the
    // fixed finding is gone, so nothing reports and the run exits 0.
    write();
    let applied = invoke(&["--fix", "--unsafe-fixes", "a.md"]);
    assert_eq!(applied.status.code(), Some(0));
    assert_eq!(read(), "The quick brown fox jumps over the lazy dog. \n");
    assert!(
        !String::from_utf8(applied.stdout)
            .unwrap()
            .contains("omnicaliber/repeated-sentence:"),
        "a fixed finding does not remain"
    );
    assert!(
        String::from_utf8(applied.stderr).unwrap().contains("fixed"),
        "an applied fix is announced on stderr"
    );

    std::fs::remove_dir_all(&directory).unwrap();
}

/// `--fix-dry-run` previews the diff on stdout and writes nothing.
#[test]
fn fix_dry_run_previews_without_writing() {
    let directory =
        std::env::temp_dir().join(format!("omnicaliber-fix-dry-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/repeated-sentence":{}}}"#,
    )
    .unwrap();
    let duplicate = "The quick brown fox jumps over the lazy dog. \
                     The quick brown fox jumps over the lazy dog.\n";
    std::fs::write(directory.join("a.md"), duplicate).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .current_dir(&directory)
        .args(["--fix-dry-run", "--unsafe-fixes", "a.md"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    let diff = String::from_utf8(output.stdout).unwrap();
    assert!(
        diff.contains("--- a/a.md") && diff.contains("+++ b/a.md"),
        "{diff}"
    );
    assert_eq!(
        std::fs::read_to_string(directory.join("a.md")).unwrap(),
        duplicate,
        "a dry run must not write the file"
    );
    std::fs::remove_dir_all(&directory).unwrap();
}

/// A suppressed finding is never auto-fixed: suppression filtering runs inside
/// rule evaluation, so the finding never reaches fix selection (ADR 0019).
#[test]
fn fix_never_touches_a_suppressed_finding() {
    let directory =
        std::env::temp_dir().join(format!("omnicaliber-fix-suppress-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/repeated-sentence":{}}}"#,
    )
    .unwrap();
    let suppressed = "The quick brown fox jumps over the lazy dog.\n\
                      <!-- omnicaliber-disable-next-line omnicaliber/repeated-sentence -->\n\
                      The quick brown fox jumps over the lazy dog.\n";
    std::fs::write(directory.join("s.md"), suppressed).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .current_dir(&directory)
        .args(["--fix", "--unsafe-fixes", "s.md"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        std::fs::read_to_string(directory.join("s.md")).unwrap(),
        suppressed,
        "a suppressed finding must not be auto-fixed"
    );
    std::fs::remove_dir_all(&directory).unwrap();
}

/// With a baseline, fixing a baselined finding clears it from the surviving set,
/// so the run neither reports nor fails (ADR 0019). The fix changes the finding's
/// evidence, so its stale baseline entry no longer matches and persists untouched
/// until the baseline is regenerated.
#[test]
fn fix_with_a_baseline_resolves_without_regenerating_it() {
    let directory =
        std::env::temp_dir().join(format!("omnicaliber-fix-baseline-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/repeated-sentence":{}}}"#,
    )
    .unwrap();
    let invoke = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(&directory)
            .args(args)
            .output()
            .unwrap()
    };
    std::fs::write(
        directory.join("b.md"),
        "The quick brown fox jumps over the lazy dog. \
         The quick brown fox jumps over the lazy dog.\n",
    )
    .unwrap();
    assert_eq!(
        invoke(&["--write-baseline", "baseline.json", "b.md"])
            .status
            .code(),
        Some(0)
    );
    let recorded = std::fs::read(directory.join("baseline.json")).unwrap();
    let fixed = invoke(&[
        "--fix",
        "--unsafe-fixes",
        "--baseline",
        "baseline.json",
        "b.md",
    ]);
    assert_eq!(
        fixed.status.code(),
        Some(0),
        "a fixed finding does not fail the run"
    );
    assert_eq!(
        std::fs::read_to_string(directory.join("b.md")).unwrap(),
        "The quick brown fox jumps over the lazy dog. \n"
    );
    assert_eq!(
        std::fs::read(directory.join("baseline.json")).unwrap(),
        recorded,
        "the stale baseline entry persists until regeneration"
    );
    std::fs::remove_dir_all(&directory).unwrap();
}

/// `--fix --write-baseline` regenerates the baseline from the post-fix survivors:
/// a finding the fix resolved is not recorded, so the stale-entry problem the read
/// path lives with is exactly what regeneration clears.
#[test]
fn fix_with_write_baseline_records_the_post_fix_state() {
    let directory =
        std::env::temp_dir().join(format!("omnicaliber-fix-regen-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/repeated-sentence":{}}}"#,
    )
    .unwrap();
    std::fs::write(
        directory.join("b.md"),
        "The quick brown fox jumps over the lazy dog. \
         The quick brown fox jumps over the lazy dog.\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .current_dir(&directory)
        .args([
            "--fix",
            "--unsafe-fixes",
            "--write-baseline",
            "baseline.json",
            "b.md",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        std::fs::read_to_string(directory.join("b.md")).unwrap(),
        "The quick brown fox jumps over the lazy dog. \n"
    );
    let baseline: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(directory.join("baseline.json")).unwrap())
            .unwrap();
    assert!(
        baseline["entries"]
            .as_object()
            .unwrap()
            .values()
            .all(|entry| entry["revision"]["occurrences"]
                .as_array()
                .unwrap()
                .is_empty()),
        "fixed findings are absent while clean coverage is retained"
    );
    std::fs::remove_dir_all(&directory).unwrap();
}

/// Fix flags the `check` surface cannot honor are rejected before any work.
#[test]
fn fix_rejects_unhonorable_flag_combinations() {
    let directory =
        std::env::temp_dir().join(format!("omnicaliber-fix-reject-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("a.md"), "clean prose\n").unwrap();
    std::fs::write(directory.join("i.png"), b"not really a png").unwrap();
    let invoke = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(&directory)
            .args(args)
            .output()
            .unwrap()
    };
    let rejects = |args: &[&str], needle: &str| {
        let output = invoke(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(
            String::from_utf8(output.stderr).unwrap().contains(needle),
            "{args:?} should mention {needle:?}"
        );
    };
    rejects(&["--unsafe-fixes", "a.md"], "requires --fix");
    rejects(&["--fix", "i.png"], "cannot be fixed");
    rejects(
        &["--fix", "--output-format", "json", "a.md"],
        "not supported with --fix",
    );
    rejects(
        &["--fix-dry-run", "--write-baseline", "bl.json", "a.md"],
        "cannot regenerate a baseline",
    );
    std::fs::remove_dir_all(&directory).unwrap();
}

/// `describe` reports the effective ruleset for a path, resolved through the
/// same config `check` uses, as a versioned JSON document by default.
#[test]
fn describe_reports_effective_rules_as_versioned_json() {
    let directory =
        std::env::temp_dir().join(format!("omnicaliber-describe-json-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    // Override omnicaliber/no-em-dash down to info, enable a parameterized frequency rule and
    // an HTML length rule, so the projection must report post-override severity
    // and resolved parameters, not catalog defaults.
    std::fs::write(
        directory.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/no-em-dash":{"severity":"info"},"omnicaliber/em-dash-frequency":{"options": {"max_per_1000_words":5.0}},"omnicaliber/html-title-length":{"options": {"max_chars":60}}}}"#,
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .current_dir(&directory)
        .arg("describe")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let json = String::from_utf8(output.stdout).unwrap();
    assert!(json.contains("\"version\": 2"), "{json}");
    assert!(
        json.contains("\"path\": null"),
        "default set has no path: {json}"
    );
    assert!(
        json.contains("\"id\": \"omnicaliber/no-em-dash\""),
        "{json}"
    );
    // Post-override severity flows through, and `blocks` follows from it.
    assert!(json.contains("\"severity\": \"info\""), "{json}");
    assert!(json.contains("\"blocks\": false"), "{json}");
    // Parameters are pulled off the compiled rules.
    assert!(json.contains("\"max_per_1000_words\": 5.0"), "{json}");
    assert!(json.contains("\"max_chars\": 60"), "{json}");
    std::fs::remove_dir_all(directory).unwrap();
}

/// `describe` emits a configured JSON Schema off the compiled rule, and renders
/// text and Markdown views of the same projection.
#[test]
fn describe_renders_schema_and_text_and_markdown() {
    let directory =
        std::env::temp_dir().join(format!("omnicaliber-describe-views-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/json-schema":{"options": {"schema":{"type":"object","required":["title"]}}}}}"#,
    )
    .unwrap();
    let describe = |format: &str| {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(&directory)
            .args(["describe", "--output-format", format])
            .output()
            .unwrap()
    };
    let json = String::from_utf8(describe("json").stdout).unwrap();
    assert!(
        json.contains("\"type\": \"object\""),
        "schema reported: {json}"
    );
    assert!(json.contains("\"required\""), "{json}");
    let text = String::from_utf8(describe("text").stdout).unwrap();
    assert!(
        text.contains("omnicaliber/json-schema: error (blocks), structured"),
        "{text}"
    );
    let markdown = String::from_utf8(describe("markdown").stdout).unwrap();
    assert!(
        markdown.contains("## Enforced documentation rules"),
        "{markdown}"
    );
    assert!(
        markdown.contains("- **`omnicaliber/json-schema`** (error, **blocks**)"),
        "{markdown}"
    );
    // The Markdown fragment must not itself emit an em dash: it is meant to be
    // pasted into a guidance file that omnicaliber/no-em-dash would then flag.
    assert!(
        !markdown.contains('\u{2014}'),
        "fragment must be em-dash free: {markdown}"
    );
    std::fs::remove_dir_all(directory).unwrap();
}

/// A path given to `describe` is reported even when it does not exist yet, so an
/// agent can read the rules before writing the file; an unknown --rule fails.
#[test]
fn describe_handles_prospective_paths_and_rejects_unknown_rules() {
    let directory =
        std::env::temp_dir().join(format!("omnicaliber-describe-paths-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/no-em-dash":{}}}"#,
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .current_dir(&directory)
        .args(["describe", "not-yet-created.md"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let json = String::from_utf8(output.stdout).unwrap();
    assert!(json.contains("\"path\": \"not-yet-created.md\""), "{json}");
    assert!(
        json.contains("\"id\": \"omnicaliber/no-em-dash\""),
        "{json}"
    );
    let unknown = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .current_dir(&directory)
        .args(["describe", "--rule", "bogus-rule"])
        .output()
        .unwrap();
    assert_eq!(unknown.status.code(), Some(2), "{unknown:?}");
    // describe inspects paths, not content, so stdin is rejected.
    let stdin = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .current_dir(&directory)
        .args(["describe", "-"])
        .output()
        .unwrap();
    assert_eq!(stdin.status.code(), Some(2), "{stdin:?}");
    assert!(
        String::from_utf8(stdin.stderr).unwrap().contains("stdin"),
        "error should mention stdin"
    );
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn url_cache_survives_cli_restart_and_no_cache_bypasses_it() {
    use std::io::Read;
    let root = std::env::temp_dir().join(format!("lint-url-cache-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let config = root.join("config.json");
    std::fs::write(
        &config,
        r#"{"rules":{"omnicaliber/url-reachability":{"options": {"url_reachability":{"strict":true}}}}}"#,
    )
    .unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        let mut buffer = [0; 4096];
        let _ = socket.read(&mut buffer).unwrap();
        socket
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .unwrap();
    });
    let source = format!("[dead](http://{address}/missing)");
    let arguments = [
        "--config",
        config.to_str().unwrap(),
        "--cache-dir",
        root.to_str().unwrap(),
        "-",
    ];
    let first = run(&arguments, source.as_bytes());
    let first_text = String::from_utf8_lossy(&first.stdout);
    assert!(first_text.contains("HTTP 404"), "{first:?}");
    assert!(!first_text.contains("cached URL observation"));
    server.join().unwrap();
    assert!(root.join("decisions.sqlite3").exists());
    let second = run(&arguments, source.as_bytes());
    let second_text = String::from_utf8_lossy(&second.stdout);
    assert!(
        second_text.contains("HTTP 404 (cached URL observation)"),
        "{second:?}"
    );
    let mut bypass_args = arguments.to_vec();
    bypass_args.insert(0, "--no-cache");
    let bypass = run(&bypass_args, source.as_bytes());
    assert!(!String::from_utf8_lossy(&bypass.stdout).contains("HTTP 404"));
    assert!(!String::from_utf8_lossy(&bypass.stderr).contains("cached URL observation"));
    let third = run(&arguments, source.as_bytes());
    assert!(String::from_utf8_lossy(&third.stdout).contains("HTTP 404 (cached URL observation)"));
    let unavailable = format!("[error](http://{address}/unavailable)");
    let fresh_error = run(&arguments, unavailable.as_bytes());
    assert!(
        String::from_utf8_lossy(&fresh_error.stderr).contains("could not connect"),
        "{fresh_error:?}"
    );
    assert!(!String::from_utf8_lossy(&fresh_error.stderr).contains("cached URL observation"));
    assert_eq!(fresh_error.status.code(), Some(2));
    let cached_error = run(&arguments, unavailable.as_bytes());
    assert_eq!(cached_error.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&cached_error.stderr).contains("cached URL observation"),
        "{cached_error:?}"
    );
    std::fs::write(&config, r#"{"rules":{"omnicaliber/url-reachability":{}}}"#).unwrap();
    let tolerant_cached = run(&arguments, unavailable.as_bytes());
    assert_eq!(
        tolerant_cached.status.code(),
        Some(0),
        "{tolerant_cached:?}"
    );
    assert!(!String::from_utf8_lossy(&tolerant_cached.stderr).contains("could not connect"));
    let tolerant_fresh = run(&bypass_args, unavailable.as_bytes());
    assert_eq!(tolerant_fresh.status.code(), Some(0), "{tolerant_fresh:?}");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn url_rule_timeout_limits_an_unresponsive_server() {
    let root = std::env::temp_dir().join(format!("lint-url-timeout-cli-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let config = root.join("config.json");
    std::fs::write(&config, r#"{"rules":{"omnicaliber/url-reachability":{"options": {"url_reachability":{"strict":true,"timeout_seconds":1,"retry_count":0}}}}}"#).unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let (release, wait) = std::sync::mpsc::channel::<()>();
    let server = std::thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        let _ = wait.recv_timeout(std::time::Duration::from_secs(5));
        drop(socket);
    });
    let source = format!("[slow](http://{address}/slow)");
    let result = run(
        &["--config", config.to_str().unwrap(), "--no-cache", "-"],
        source.as_bytes(),
    );
    let _ = release.send(());
    server.join().unwrap();
    assert_eq!(result.status.code(), Some(2), "{result:?}");
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("request timed out after 1 seconds"),
        "{result:?}"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn preferred_terms_fixes_markdown_and_html_and_rechecks() {
    let directory = std::env::temp_dir().join(format!("lint-preferred-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/preferred-terms":{"severity":"error", "options": {"terms":{"utilize":"use"}}}}}"#).unwrap();
    for (name, source, expected) in [
        (
            "a.md",
            "<!-- omnicaliber-disable-next-line omnicaliber/preferred-terms -->\nutilize\n\nutilize",
            "<!-- omnicaliber-disable-next-line omnicaliber/preferred-terms -->\nutilize\n\nuse",
        ),
        (
            "a.html",
            "<p>utilize &#117;tilize</p><code>utilize</code>",
            "<p>use use</p><code>utilize</code>",
        ),
    ] {
        std::fs::write(directory.join(name), source).unwrap();
        let invoke = |args: &[&str]| {
            Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
                .current_dir(&directory)
                .args(args)
                .output()
                .unwrap()
        };
        let safe = invoke(&["--fix", name]);
        assert_eq!(safe.status.code(), Some(1));
        assert_eq!(
            std::fs::read_to_string(directory.join(name)).unwrap(),
            source
        );
        let fixed = invoke(&["--fix", "--unsafe-fixes", name]);
        assert!(
            fixed.status.success(),
            "{}",
            String::from_utf8_lossy(&fixed.stderr)
        );
        assert_eq!(
            std::fs::read_to_string(directory.join(name)).unwrap(),
            expected
        );
        let checked = invoke(&[name]);
        assert!(checked.status.success());
        assert!(!String::from_utf8_lossy(&checked.stdout).contains("omnicaliber/preferred-terms:"));
    }
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn local_decisions_need_no_dotenv_or_api_key_and_report_failures() {
    let dir = std::env::temp_dir().join(format!("lint-local-decisions-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let config = dir.join("omnicaliber.json");
    std::fs::write(
        &config,
        r#"{
        "rules": {"omnicaliber/no-em-dash": {}, "omnicaliber/unslop-jev": {}},
        "decisions": {
            "provider": "system-one",
            "endpoint": "http://127.0.0.1:1/v1/systemone",
            "model": "tev1:4b",
            "max_retries": 0
        }
    }"#,
    )
    .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .args([
            "--config",
            config.to_str().unwrap(),
            "--no-cache",
            "--env-file",
            "missing-local-env-file",
            "-",
        ])
        .env_remove("OPENROUTER_API_KEY")
        .current_dir(&dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all("Bad—prose.".as_bytes())
        .unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(!result.status.success());
    let output = format!(
        "{}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(output.contains("transport failure"), "{output}");
    assert!(output.contains("omnicaliber/no-em-dash"), "{output}");
    assert!(!output.contains("OPENROUTER_API_KEY"), "{output}");
    assert!(!output.contains("missing-local-env-file"), "{output}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn scoped_terminology_fixes_only_authorized_regions() {
    let directory = std::env::temp_dir().join(format!("lint-scoped-terms-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/preferred-terms":{"severity":"error", "options": {"terms":{"primitive":"building block"},"scope":{"exclude":["quotation",{"section":"Technical definitions"}]}}}}}"#).unwrap();
    for (name, source, expected) in [
        (
            "scoped.md",
            "primitive\n\n> primitive\n\n## Technical definitions\nA choice decision is a primitive.\n## Marketing\nprimitive",
            "building block\n\n> primitive\n\n## Technical definitions\nA choice decision is a primitive.\n## Marketing\nbuilding block",
        ),
        (
            "scoped.html",
            "<p>primitive</p><q>primitive</q><h2>Technical definitions</h2><p>A choice decision is a primitive.</p><h2>Marketing</h2><p>primitive</p>",
            "<p>building block</p><q>primitive</q><h2>Technical definitions</h2><p>A choice decision is a primitive.</p><h2>Marketing</h2><p>building block</p>",
        ),
    ] {
        let path = directory.join(name);
        std::fs::write(&path, source).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(&directory)
            .args(["--no-env-file", "--fix", "--unsafe-fixes", name])
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        assert_eq!(std::fs::read_to_string(path).unwrap(), expected);
    }
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn verbose_text_exposes_producer_without_changing_default_output() {
    let input = "a — b".as_bytes();
    let ordinary = run(&["-"], input);
    let verbose = run(&["--verbose", "-"], input);
    assert_eq!(ordinary.status.code(), verbose.status.code());
    let ordinary = String::from_utf8(ordinary.stdout).unwrap();
    let verbose = String::from_utf8(verbose.stdout).unwrap();
    assert!(!ordinary.contains("producer:"));
    assert!(verbose.contains("producer: builtin"));
    assert_eq!(verbose.replace("  producer: builtin\n", ""), ordinary);
}

#[test]
fn shared_json_retains_completed_files_beside_input_failures() {
    let directory =
        std::env::temp_dir().join(format!("omnicaliber-shared-report-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("a.md"), "a — b").unwrap();
    for fix in [false, true] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        command.current_dir(&directory).args([
            "--rule",
            "omnicaliber/no-em-dash",
            "missing.md",
            "a.md",
        ]);
        if fix {
            command.arg("--fix");
        } else {
            command.args(["--output-format", "json"]);
        }
        let output = command.output().unwrap();
        assert_eq!(
            output.status.code(),
            Some(2),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        if fix {
            assert!(String::from_utf8_lossy(&output.stdout).contains("omnicaliber/no-em-dash"));
            assert!(String::from_utf8_lossy(&output.stderr).contains("missing.md"));
            continue;
        }
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["completion"], "partial");
        assert_eq!(report["gate"], "error");
        let artifacts = report["artifacts"].as_array().unwrap();
        assert_eq!(artifacts.len(), 2);
        assert_eq!(artifacts[0]["path"], "a.md");
        assert_eq!(artifacts[0]["findings"].as_array().unwrap().len(), 1);
        assert_eq!(artifacts[1]["path"], "missing.md");
        assert!(!artifacts[1]["failures"].as_array().unwrap().is_empty());
    }
    std::fs::remove_dir_all(directory).unwrap();
}

#[cfg(unix)]
#[test]
fn fix_write_failure_preserves_findings_and_continues_other_files() {
    use std::os::unix::fs::PermissionsExt;
    let directory = tempfile::tempdir().unwrap();
    let duplicate = "The quick brown fox jumps over the lazy dog. The quick brown fox jumps over the lazy dog.\n";
    std::fs::write(
        directory.path().join("omnicaliber.json"),
        r#"{"rules":{"omnicaliber/repeated-sentence":{}}}"#,
    )
    .unwrap();
    for name in ["a.md", "b.md"] {
        std::fs::write(directory.path().join(name), duplicate).unwrap();
    }
    std::fs::set_permissions(
        directory.path().join("a.md"),
        std::fs::Permissions::from_mode(0o444),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .current_dir(directory.path())
        .args(["--fix", "--unsafe-fixes", "a.md", "b.md"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("read-only"));
    assert!(String::from_utf8_lossy(&output.stdout).contains("omnicaliber/repeated-sentence"));
    assert_eq!(
        std::fs::read_to_string(directory.path().join("a.md")).unwrap(),
        duplicate
    );
    assert_eq!(
        std::fs::read_to_string(directory.path().join("b.md")).unwrap(),
        "The quick brown fox jumps over the lazy dog. \n"
    );
}
