//! End-to-end protocol contracts, using the shipped examples and real processes.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]
#[path = "../../tests/common/mod.rs"]
mod common;

use omnicaliber_core::{
    artifacts::evidence::Snapshot,
    execution::run_results::{Completion, Gate},
    plugins::Cancellation,
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, Instant},
};
fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("examples/plugins")
}
fn host() -> common::Checker {
    common::Checker::load(common::opt_in_registry(), &examples().join("policy.json")).unwrap()
}
fn files() -> Vec<PathBuf> {
    ["sample.md", "sample.html", "sample.notes"]
        .map(|p| examples().join(p))
        .into()
}

#[tokio::test]
async fn same_rule_maps_unicode_entities_and_markup_across_three_adapters() {
    let report = host()
        .run(&files(), &[], false, &Cancellation::default())
        .await
        .unwrap();
    assert_eq!(report.gate(), Gate::Findings);
    assert_eq!(report.completion(), Completion::Complete);
    for artifact in report.artifacts() {
        assert!(artifact.failures().is_empty());
        assert_eq!(artifact.completed(), ["phrases/avoid"]);
        assert_eq!(artifact.findings().len(), 1);
        let source = fs::read_to_string(artifact.path()).unwrap();
        assert_eq!(artifact.snapshot(), &Some(Snapshot::new(source.as_bytes())));
        let diagnostic = &artifact.findings()[0];
        let excerpts: String = diagnostic
            .fragments()
            .iter()
            .map(|f| {
                assert_eq!(&source[f.span.clone()], f.excerpt);
                let evidence = serde_json::to_value(&f.evidence).unwrap();
                assert!(
                    evidence.to_string().contains(
                        &serde_json::to_value(Snapshot::new(source.as_bytes())).unwrap()["digest"]
                            .as_str()
                            .unwrap()
                            .to_owned()
                    )
                );
                f.excerpt.as_str()
            })
            .collect();
        if artifact.path().ends_with("notes") {
            assert_eq!(excerpts, "Café & tea");
        } else {
            assert_eq!(excerpts, "Café &amp; tea");
            assert!(diagnostic.fragments().len() >= 2);
        }
    }
}

#[tokio::test]
async fn native_index_workers_preserve_unicode_evidence_and_reject_markup_edits() {
    let directory = Fixture::new();
    for (extension, source) in [
        ("md", "é e\u{301} 😀 util**ise** utilise"),
        (
            "html",
            "<p>é e\u{301} 😀 util<strong>ise</strong> utilise</p>",
        ),
    ] {
        let path = directory.0.join(format!("sample.{extension}"));
        fs::write(&path, source).unwrap();
        let host =
            common::Checker::load(common::registry(), &examples().join("fix-policy.json")).unwrap();
        let report = host
            .run(
                std::slice::from_ref(&path),
                &[],
                false,
                &Cancellation::default(),
            )
            .await
            .unwrap();
        let artifact = &report.artifacts()[0];
        assert_eq!(artifact.findings().len(), 2);
        assert!(artifact.findings()[0].fragments().len() >= 2);
        assert!(artifact.findings()[0].fix.is_none());
        assert!(artifact.findings()[1].fix.is_some());
        let outcome = host
            .fix(
                &path,
                &[],
                omnicaliber_core::execution::fix::Tier::Safe,
                &Cancellation::default(),
            )
            .await
            .unwrap();
        assert_eq!(
            outcome.file.as_ref().unwrap().fixed,
            source.replace(" utilise", " use")
        );
    }
    for policy in ["policy.json", "js-policy.json"] {
        let host = common::Checker::load(common::registry(), &examples().join(policy)).unwrap();
        let path = directory.0.join("entities.md");
        let source = "é e\u{301} 😀 Ca**fé** &amp; tea Café &amp; tea";
        fs::write(&path, source).unwrap();
        let report = host
            .run(&[path], &[], false, &Cancellation::default())
            .await
            .unwrap();
        assert_eq!(report.gate(), Gate::Findings);
        let findings = report.artifacts()[0].findings();
        assert_eq!(findings.len(), 2);
        for finding in findings {
            let evidence: String = finding
                .fragments()
                .iter()
                .map(|fragment| {
                    assert_eq!(&source[fragment.span.clone()], fragment.excerpt);
                    fragment.excerpt.as_str()
                })
                .collect();
            assert_eq!(evidence, "Café &amp; tea");
        }
        assert!(findings[0].fragments().len() >= 2);
    }
}

#[tokio::test]
async fn reporters_receive_identical_clean_failed_planned_and_partial_results() {
    let host = host();
    for (paths, plan, gate) in [
        (vec![examples().join("clean.md")], false, Gate::Clean),
        (files(), false, Gate::Findings),
        (vec![examples().join("clean.md")], true, Gate::NotEvaluated),
        (
            vec![examples().join("sample.md"), examples().join("missing.md")],
            false,
            Gate::Error,
        ),
    ] {
        let report = host
            .run(&paths, &[], plan, &Cancellation::default())
            .await
            .unwrap();
        assert_eq!(report.gate(), gate);
        let rendered: Value = serde_json::from_str(
            &host
                .host()
                .unwrap()
                .render(&serde_json::to_value(&report).unwrap())
                .await
                .unwrap()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(rendered, serde_json::to_value(&report).unwrap());
        let mut text = Vec::new();
        omnicaliber_core::reporting::write_run(
            &mut text,
            &report,
            omnicaliber_core::reporting::FindingFilter::default(),
            omnicaliber_core::reporting::Detail::Readable,
        )
        .unwrap();
        let text = String::from_utf8(text).unwrap();
        assert!(text.contains("completion:"));
        if gate == Gate::Error {
            assert_eq!(report.artifacts()[0].findings().len(), 1);
            assert!(text.contains("error:"));
        }
        if plan {
            assert_eq!(report.artifacts()[0].completed(), [""; 0]);
        }
    }
}

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "lint-plugins-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        let fixture = Self(path);
        fixture.write("policy.json", &common::only(json!({"plugins":[{"manifest":"plugin.json","version":"1.0.0"}],"rules":{"fixture/check":{}},"formats":{"notes":{"id":"fixture/adapt","options":{}}}})));
        fixture.write("plugin.json", &json!({"protocol":2,"id":"fixture","version":"1.0.0","command":["python3","./worker.py"],"rules":{"check":{"requires":["prose"],"options_schema":{"type":"object","additionalProperties":false}}},"adapters":{"adapt":{"provides":["prose"],"options_schema":{"type":"object"}}},"reporters":{"json":{"type":"object"}}}));
        fixture.worker("result = {'findings': []}");
        fs::write(fixture.0.join("a.md"), "Café & tea").unwrap();
        fs::write(fixture.0.join("a.notes"), "Café & tea").unwrap();
        fixture
    }
    fn write(&self, path: &str, value: &Value) {
        fs::write(self.0.join(path), serde_json::to_string(value).unwrap()).unwrap();
    }
    fn edit(&self, file: &str, edit: impl FnOnce(&mut Value)) {
        let mut value: Value =
            serde_json::from_str(&fs::read_to_string(self.0.join(file)).unwrap()).unwrap();
        edit(&mut value);
        self.write(file, &value);
    }
    fn worker(&self, body: &str) {
        fs::write(self.0.join("worker.py"), common::worker("fixture", body)).unwrap();
    }
    fn load(&self) -> Result<common::Checker, String> {
        common::Checker::load(common::registry(), &self.0.join("policy.json"))
    }
    fn paths(&self) -> Vec<PathBuf> {
        vec![self.0.join("a.md")]
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn preflight_rejects_versions_duplicates_options_and_capabilities_without_spawning() {
    for (file, edit, expected) in [
        (
            "plugin.json",
            (|v: &mut Value| v["protocol"] = json!(3)) as fn(&mut Value),
            "protocol",
        ),
        ("plugin.json", |v| v["version"] = json!("2.0.0"), "version"),
        (
            "plugin.json",
            |v| v["rules"]["check"]["requires"] = json!(["html"]),
            "prose",
        ),
        (
            "policy.json",
            |v| {
                let p = v["plugins"][0].clone();
                v["plugins"].as_array_mut().unwrap().push(p);
            },
            "duplicate",
        ),
        (
            "policy.json",
            |v| v["rules"]["fixture/check"] = json!({"enabled":false,"options":{"typo":1}}),
            "options",
        ),
        (
            "policy.json",
            |v| {
                v["overrides"] =
                    json!([{"files":["*.txt"],"rules":{"fixture/check":{"options":{"typo":1}}}}]);
            },
            "options",
        ),
        (
            "policy.json",
            |v| v["rules"]["missing/check"] = json!({}),
            "unknown",
        ),
    ] {
        let fixture = Fixture::new();
        fixture.edit(file, edit);
        let error = fixture.load().err().expect("preflight should fail");
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn preflight_names_the_supported_protocol_range_for_an_out_of_range_manifest() {
    let fixture = Fixture::new();
    fixture.edit("plugin.json", |v| v["protocol"] = json!(3));
    let error = fixture
        .load()
        .err()
        .expect("a manifest outside the supported range should fail preflight");
    assert!(error.contains("protocol 3"), "{error}");
    assert!(error.contains("host supports protocol 2..=2"), "{error}");
}

#[tokio::test]
async fn installed_manifest_paths_and_ordered_overrides_use_explicit_selection() {
    let fixture = Fixture::new();
    fs::create_dir_all(fixture.0.join("node_modules/example")).unwrap();
    fs::rename(
        fixture.0.join("plugin.json"),
        fixture.0.join("node_modules/example/plugin.json"),
    )
    .unwrap();
    fs::rename(
        fixture.0.join("worker.py"),
        fixture.0.join("node_modules/example/worker.py"),
    )
    .unwrap();
    fixture.edit("policy.json", |v| {
        v["plugins"][0]["manifest"] = json!("node_modules/example/plugin.json");
        v["overrides"] = json!([{"files":["*.md"],"rules":{"fixture/check":{"enabled":false}}},{"files":["a.md"],"rules":{"fixture/check":{"enabled":true}}}]);
    });
    let host = fixture.load().unwrap();
    let report = host
        .run(&fixture.paths(), &[], false, &Cancellation::default())
        .await
        .unwrap();
    assert_eq!(report.gate(), Gate::Clean);
    assert_eq!(report.artifacts()[0].completed(), ["fixture/check"]);
    for (file, selected, expected) in [
        ("b.md", vec!["fixture/check".to_owned()], "disabled"),
        (
            "missing.pdf",
            vec!["fixture/check".to_owned()],
            "needs prose",
        ),
    ] {
        let error = host
            .run(
                &[fixture.0.join(file)],
                &selected,
                false,
                &Cancellation::default(),
            )
            .await
            .unwrap_err();
        assert!(error.contains(expected), "{error}");
    }
}

#[tokio::test]
async fn invalid_mappings_and_edits_fail_explicitly() {
    for body in [
        "result = {'snapshot': {}, 'fragments': []}",
        "result = {'snapshot': r['snapshot'], 'fragments': [{'text': 'Café'}]}",
        "result = {'snapshot': r['snapshot'], 'fragments': [{'text': 'x', 'span': {'start': 0, 'end': 999}}]}",
        "result = {'snapshot': r['snapshot'], 'fragments': [], 'edits': []}",
    ] {
        let fixture = Fixture::new();
        fixture.worker(body);
        let report = fixture
            .load()
            .unwrap()
            .run(
                &[fixture.0.join("a.notes")],
                &[],
                false,
                &Cancellation::default(),
            )
            .await
            .unwrap();
        assert_eq!(report.gate(), Gate::Error);
        assert_eq!(report.artifacts()[0].completed(), [""; 0]);
    }
    for body in [
        "result = {'findings': [{'location': {'kind': 'prose', 'span': {'start': 3, 'end': 4}}, 'message': 'split Unicode'}]}",
        "result = {'findings': [], 'edits': []}",
        "raise RuntimeError('rule exploded')",
        "print('bad json'); result = {}",
    ] {
        let fixture = Fixture::new();
        fixture.worker(body);
        let report = fixture
            .load()
            .unwrap()
            .run(&fixture.paths(), &[], false, &Cancellation::default())
            .await
            .unwrap();
        assert_eq!(report.gate(), Gate::Error);
    }
}

#[tokio::test]
async fn delayed_completion_deadlines_and_cancellation_preserve_finished_work() {
    let fixture = Fixture::new();
    fixture.worker("time.sleep(0.05)\nresult = {'findings': []}");
    let report = fixture
        .load()
        .unwrap()
        .run(&fixture.paths(), &[], false, &Cancellation::default())
        .await
        .unwrap();
    assert_eq!(report.gate(), Gate::Clean);
    fixture.edit("policy.json", |v| {
        v["plugins"][0]["timeout_seconds"] = json!(1);
    });
    fixture.worker("time.sleep(10)\nresult = {'findings': []}");
    let report = fixture
        .load()
        .unwrap()
        .run(&fixture.paths(), &[], false, &Cancellation::default())
        .await
        .unwrap();
    assert!(
        report.artifacts()[0].failures()[0]
            .message
            .contains("timed out")
    );
    fixture.edit("policy.json", |v| {
        v["plugins"][0]["timeout_seconds"] = json!(30);
    });
    // The cancellation marker must follow the first completed artifact.
    let host = fixture.load().unwrap().with_jobs(1);
    let cancellation = Cancellation::default();
    fs::write(fixture.0.join("b.md"), "Other text").unwrap();
    let paths = vec![fixture.0.join("b.md"), fixture.0.join("a.md")];
    // The first call completes; a marker proves the second call is in flight.
    let marker = fixture.0.join("started");
    fixture.worker(&format!("if 'Café & tea' == r['prose']['text']:\n    pathlib.Path({:?}).touch()\n    time.sleep(10)\nresult = {{'findings': [{{'location': {{'kind': 'prose', 'span': {{'start': 0, 'end': 1}}}}, 'message': 'found'}}]}}", marker.to_str().unwrap()));
    let execution = host.run(&paths, &[], false, &cancellation);
    let cancel = async {
        tokio::time::timeout(Duration::from_secs(5), async {
            while !marker.exists() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        cancellation.cancel();
    };
    let (report, ()) = tokio::join!(execution, cancel);
    let report = report.unwrap();
    assert_eq!(report.gate(), Gate::Error);
    assert_eq!(report.artifacts()[0].findings().len(), 1);
    assert!(
        report.artifacts()[1].failures()[0]
            .message
            .contains("cancelled")
    );
}

#[test]
fn a_failed_reporter_falls_back_to_text_and_fails_the_run() {
    let fixture = Fixture::new();
    fixture.edit("policy.json", |v| {
        v["reporter"] = json!({"id":"fixture/json","options":{}});
    });
    fixture.worker("if r['operation'] == 'report':\n    raise RuntimeError('reporter exploded')\nresult = {'findings': [{'location': {'kind': 'prose', 'span': {'start': 0, 'end': 1}}, 'message': 'retained'}]}");
    let command = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        command.arg("check");
        command
            .args(["--config"])
            .arg(fixture.0.join("policy.json"));
        command
    };
    let output = command().arg(&fixture.paths()[0]).output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stdout).contains("retained"));
    assert!(String::from_utf8_lossy(&output.stderr).contains("reporter failed"));
}

#[test]
fn rejects_duplicate_json_identities_and_exports_across_roles() {
    let fixture = Fixture::new();
    let policy = fs::read_to_string(fixture.0.join("policy.json")).unwrap();
    fs::write(
        fixture.0.join("policy.json"),
        policy.replace(
            "\"fixture/check\":{}",
            "\"fixture/check\":{},\"fixture/check\":{}",
        ),
    )
    .unwrap();
    assert!(fixture.load().err().unwrap().contains("duplicate key"));
    let fixture = Fixture::new();
    fixture.edit("plugin.json", |v| v["reporters"]["check"] = json!({}));
    assert!(
        fixture
            .load()
            .err()
            .unwrap()
            .contains("duplicate extension identity")
    );
}

#[cfg(unix)]
#[test]
fn cli_ctrl_c_retains_completed_results_and_terminates_worker() {
    check_cli_cancellation(false);
}

#[cfg(unix)]
#[test]
fn cli_ctrl_c_during_reporting_falls_back_to_completed_results() {
    check_cli_cancellation(true);
}

/// Built-in checks have no cancellation point, so the file in progress finishes.
#[cfg(unix)]
#[test]
fn ctrl_c_stops_runs_that_use_only_built_in_rules() {
    use std::io::{BufRead, BufReader};
    // Many short files: the run outlasts the signal, and no one file takes long.
    let text = "The quick brown fox jumps over the lazy dog \u{2014} twice.\n\n".repeat(200);
    for mode in [
        "--fix",
        "--fix-dry-run",
        "--write-baseline=accepted.json",
        "--output-format=json",
    ] {
        let directory = tempfile::tempdir().unwrap();
        let files: Vec<_> = (0..400).map(|index| format!("{index}.md")).collect();
        for file in &files {
            fs::write(directory.path().join(file), &text).unwrap();
        }
        // Its error shows when the run has started.
        fs::write(
            directory.path().join("first.md"),
            "<!-- omnicaliber-disable BadId -->\n",
        )
        .unwrap();
        fs::write(
            directory.path().join("omnicaliber.json"),
            common::only(
                json!({"rules": {"omnicaliber/no-em-dash": {}, "omnicaliber/repeated-sentence": {}}}),
            )
            .to_string(),
        )
        .unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg("check")
            .current_dir(directory.path())
            .args(["--jobs", "1", mode, "first.md"])
            .args(&files)
            .stdout(fs::File::create(directory.path().join("output")).unwrap())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
        let started = lines.next().unwrap().unwrap();
        assert!(started.contains("BadId"), "{mode}: {started}");
        let interrupted = Command::new("/bin/kill")
            .args(["-INT", &child.id().to_string()])
            .status();
        assert!(interrupted.unwrap().success());
        let deadline = Instant::now() + Duration::from_secs(60);
        while child.try_wait().unwrap().is_none() {
            if Instant::now() > deadline {
                child.kill().unwrap();
                panic!("{mode}: still running a minute after Ctrl-C");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let errors: Vec<_> = lines.map(Result::unwrap).collect();
        assert_eq!(child.wait().unwrap().code(), Some(2), "{mode}: {errors:?}");
        assert!(
            errors
                .iter()
                .any(|line| line.contains("399.md: input: cancelled")),
            "{mode}: {errors:?}"
        );
        assert_eq!(
            fs::read_to_string(directory.path().join("399.md")).unwrap(),
            text
        );
        assert!(!directory.path().join("accepted.json").exists(), "{mode}");
        if mode == "--output-format=json" {
            let report: serde_json::Value =
                serde_json::from_slice(&fs::read(directory.path().join("output")).unwrap())
                    .unwrap();
            assert_eq!(
                report["command"],
                json!({"outcome": "failed", "notifications": [
                    {"level": "error", "kind": "interrupted", "message": "the run was interrupted"}]})
            );
        }
    }
}

#[cfg(unix)]
fn check_cli_cancellation(reporting: bool) {
    let fixture = Fixture::new();
    fs::write(fixture.0.join("b.md"), "Other").unwrap();
    fs::write(fixture.0.join("c.md"), "Not started").unwrap();
    let marker = fixture.0.join("worker-pid");
    if reporting {
        fixture.edit("policy.json", |v| {
            v["reporter"] = json!({"id":"fixture/json","options":{}});
        });
    }
    let condition = if reporting {
        "r['operation'] == 'report'"
    } else {
        "r['prose']['text'] == 'Café & tea'"
    };
    let paths = if reporting {
        vec![fixture.0.join("b.md")]
    } else {
        ["b.md", "a.md", "c.md"]
            .map(|name| fixture.0.join(name))
            .to_vec()
    };
    fixture.worker(&format!(
        "if {condition}:\n    import os\n    pathlib.Path({:?}).write_text(str(os.getpid()))\n    time.sleep(30)\nresult = {{'findings': [{{'location': {{'kind': 'prose', 'span': {{'start': 0, 'end': 1}}}}, 'message': 'completed finding'}}]}}",
        marker.to_str().unwrap()
    ));
    let mut child = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .args(["--jobs", "1", "--config"])
        .arg(fixture.0.join("policy.json"))
        .args(paths)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !marker.exists() {
        if std::time::Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("worker did not start");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        Command::new("/bin/kill")
            .args(["-INT", &child.id().to_string()])
            .status()
            .unwrap()
            .success()
    );
    while child.try_wait().unwrap().is_none() {
        if std::time::Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("CLI did not finish cancellation");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("completed finding"));
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(errors.contains("cancelled"), "{errors}");
    if !reporting {
        assert!(errors.contains("c.md: input: cancelled"), "{errors}");
    }
    let pid = fs::read_to_string(marker).unwrap();
    while Command::new("/bin/kill")
        .args(["-0", pid.trim()])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success()
    {
        assert!(
            std::time::Instant::now() < deadline,
            "cancelled worker survived"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[tokio::test]
async fn a_python_data_argument_is_part_of_the_worker_policy() {
    let fixture = Fixture::new();
    fixture.edit("plugin.json", |manifest| {
        manifest["command"] = json!(["python3", "./worker.py", "./policy.py"]);
    });
    fixture.worker("result = {'findings': [{'message': 'review', 'location': {'kind': 'file'}}]}");
    let run = async |version: &str| {
        let data =
            format!("# /// script\n# dependencies = ['omnicaliber-worker=={version}']\n# ///\n");
        fs::write(fixture.0.join("policy.py"), data).unwrap();
        let report = fixture
            .load()
            .unwrap()
            .run(&fixture.paths(), &[], false, &Cancellation::default())
            .await
            .unwrap();
        assert_eq!(report.gate(), Gate::Findings);
        report
    };
    let baseline =
        omnicaliber_core::finding_management::baseline::Baseline::from_report(&run("0.10.0").await)
            .unwrap();
    for (version, expected) in [("0.10.0", true), ("0.11.0", false)] {
        let mut report = run(version).await;
        baseline.apply(&mut report).unwrap();
        assert_eq!(report.artifacts()[0].findings()[0].accepted(), expected);
    }
}

async fn replay_published_baseline(
    baseline: &str,
    fields: bool,
    pin: &str,
    change_worker: bool,
) -> Value {
    let fixture = Fixture::new();
    let mut policy = json!({
        "plugins": [{"manifest":"phrases.json","version":"1.0.0"}],
        "rules": {"phrases/avoid":{"options":{"phrase":"example"}},"omnicaliber/no-em-dash":{}}
    });
    if fields {
        policy["structured"] = json!({"front_matter_fields":["title"]});
    }
    fixture.write("policy.json", &policy);
    fs::write(
        fixture.0.join("phrases.json"),
        include_str!("../../tests/fixtures/baseline-phrases.json"),
    )
    .unwrap();
    let mut script =
        include_str!("../../tests/fixtures/baseline-rule.py.txt").replace("\r\n", "\n");
    if change_worker {
        script = script.replace(
            "document.prose.find(phrase)",
            "document.prose.rfind(phrase)",
        );
    }
    fs::write(
        fixture.0.join("rule.py"),
        format!("# /// script\n# dependencies = [\"omnicaliber-worker=={pin}\"]\n# ///\n{script}"),
    )
    .unwrap();
    fs::write(
        fixture.0.join("a.md"),
        "---\ntitle: Test\n---\nAn example—aside.\n",
    )
    .unwrap();
    fs::write(fixture.0.join("accepted.json"), baseline).unwrap();
    let output = tokio::time::timeout(
        Duration::from_secs(30),
        tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .kill_on_drop(true)
            .current_dir(&fixture.0)
            .env(
                "PYTHONPATH",
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../python"),
            )
            .args([
                "check",
                "--config",
                "policy.json",
                "--output-format",
                "json",
                "--baseline",
                "accepted.json",
                "a.md",
            ])
            .output(),
    )
    .await
    .expect("baseline replay timed out")
    .unwrap();
    assert!(matches!(output.status.code(), Some(0 | 1)), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let artifact = &report["artifacts"][0];
    assert_eq!(
        artifact["comparison"]["matches"].as_array().unwrap().len(),
        2,
        "{report}"
    );
    assert_eq!(artifact["failures"], json!([]));
    assert_eq!(
        fs::read_to_string(fixture.0.join("accepted.json")).unwrap(),
        baseline
    );
    artifact.clone()
}

#[tokio::test]
async fn published_baseline_keeps_only_comparable_markdown_acceptances() {
    let plain = replay_published_baseline(
        include_str!("../../tests/fixtures/baseline-0.11.json"),
        false,
        "0.12.0",
        false,
    )
    .await;
    assert_eq!(plain["findings"].as_array().unwrap().len(), 1);
    assert_eq!(plain["findings"][0]["rule_id"], "phrases/avoid");
    let selected = replay_published_baseline(
        include_str!("../../tests/fixtures/baseline-fields-0.11.json"),
        true,
        "0.12.0",
        false,
    )
    .await;
    assert_eq!(selected["findings"].as_array().unwrap().len(), 2);
    assert!(
        selected["comparison"]["matches"]
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m["state"] == "unassessed")
    );
}

#[tokio::test]
async fn published_baseline_ignores_only_the_worker_pin() {
    let baseline = include_str!("../../tests/fixtures/baseline-0.12.json");
    for pin in ["0.11.0", "0.12.0"] {
        let artifact = replay_published_baseline(baseline, true, pin, false).await;
        assert_eq!(artifact["findings"], json!([]), "{artifact}");
        assert!(
            artifact["comparison"]["matches"]
                .as_array()
                .unwrap()
                .iter()
                .all(|m| m["accepted"] == true)
        );
    }
    let changed = replay_published_baseline(baseline, true, "0.12.0", true).await;
    assert_eq!(changed["findings"].as_array().unwrap().len(), 1);
    assert_eq!(changed["findings"][0]["rule_id"], "phrases/avoid");
}

#[test]
fn published_baseline_without_source_evidence_is_invalid() {
    use omnicaliber_core::finding_management::baseline::Baseline;

    let mut stored: Value =
        serde_json::from_str(include_str!("../../tests/fixtures/baseline-0.12.json")).unwrap();
    stored["entries"]["a.md"]["revision"]["occurrences"][0]["anchors"] = json!([]);
    let error = Baseline::from_json(&stored.to_string()).unwrap_err();
    assert!(error.contains("evidence"), "{error}");
}

#[tokio::test]
async fn worker_startup_failure_preserves_only_proven_source_matches() {
    let fixture = Fixture::new();
    fixture.edit("policy.json", |value| {
        value["rules"]["omnicaliber/no-em-dash"] = json!({});
    });
    let check = |option: &'static str| {
        let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        command.kill_on_drop(true).current_dir(&fixture.0).args([
            "check",
            "--no-env-file",
            "--config",
            "policy.json",
            "--output-format",
            "json",
            option,
            "accepted.json",
            "a.md",
        ]);
        async move {
            tokio::time::timeout(Duration::from_secs(30), command.output())
                .await
                .expect("CLI exceeded 30 seconds")
                .unwrap()
        }
    };
    let input = fixture.0.join("a.md");
    let baseline = fixture.0.join("accepted.json");
    fs::write(&input, "Old \u{2014} text.\n").unwrap();
    let written = check("--write-baseline").await;
    assert!(written.status.success(), "{written:?}");
    let original = fs::read(&baseline).unwrap();

    fs::write(
        fixture.0.join("worker.py"),
        "raise SystemExit('stale lock')\n",
    )
    .unwrap();
    for (second, lines) in [("New", vec![2]), ("Old", vec![1, 2])] {
        fs::write(
            &input,
            format!("Old \u{2014} text.\n{second} \u{2014} text.\n"),
        )
        .unwrap();
        let output = check("--baseline").await;
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["gate"], "error");
        let artifact = &report["artifacts"][0];
        assert_eq!(
            artifact["failures"][0]["extension"], "fixture/check",
            "{report}"
        );
        assert!(
            artifact["failures"][0]["message"]
                .as_str()
                .unwrap()
                .contains("stale lock")
        );
        let found: Vec<_> = artifact["findings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|finding| finding["fragments"][0]["line"].as_u64().unwrap())
            .collect();
        assert_eq!(found, lines, "{report}");
        assert_eq!(
            artifact["comparison"]["matches"][0]["accepted"],
            second == "New"
        );
    }
    assert_eq!(check("--write-baseline").await.status.code(), Some(2));
    assert_eq!(fs::read(baseline).unwrap(), original);
}

#[test]
fn mixed_cli_baseline_matches_native_and_never_overwrites_on_incomplete_work() {
    let fixture = Fixture::new();
    fs::write(fixture.0.join("a.md"), "An example—aside.").unwrap();
    fixture.edit("policy.json", |value| {
        value["rules"]["omnicaliber/no-em-dash"] = json!({});
    });
    fixture.worker(
        "result = {'findings': [{'message': 'worker finding', 'location': {'kind': 'prose', 'span': {'start': 0, 'end': 2}}}]}",
    );
    let path = fixture.0.join("worker.py");
    let script = fs::read_to_string(&path).unwrap();
    let pin = |version: &str| {
        fs::write(&path, format!("# /// script\n# dependencies = [\"omnicaliber-worker=={version}\"]\n# ///\n{script}")).unwrap();
    };
    pin("0.9.0");
    let command = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        command.arg("check");
        command.current_dir(&fixture.0).args([
            "--config",
            "policy.json",
            "--output-format",
            "json",
            "a.md",
        ]);
        command
    };
    let generated = command()
        .args(["--write-baseline", "accepted.json"])
        .output()
        .unwrap();
    assert!(
        generated.status.success(),
        "{}",
        String::from_utf8_lossy(&generated.stderr)
    );
    let original = fs::read(fixture.0.join("accepted.json")).unwrap();
    pin(env!("CARGO_PKG_VERSION"));
    let accepted = command()
        .args(["--baseline", "accepted.json"])
        .output()
        .unwrap();
    assert!(
        accepted.status.success(),
        "{}",
        String::from_utf8_lossy(&accepted.stderr)
    );
    let report: Value = serde_json::from_slice(&accepted.stdout).unwrap();
    let artifact = &report["artifacts"][0];
    assert_eq!(artifact["completed"].as_array().unwrap().len(), 2);
    assert_eq!(artifact["findings"], json!([]));
    let stored: Value = serde_json::from_slice(&original).unwrap();
    let accepted_ids = &stored["entries"]["a.md"]["accepted"];
    assert_eq!(accepted_ids.as_array().unwrap().len(), 2);
    for _ in 0..2 {
        let written = command()
            .args(["--write-baseline", "accepted.json"])
            .output()
            .unwrap();
        assert!(written.status.success(), "{written:?}");
        assert_eq!(fs::read(fixture.0.join("accepted.json")).unwrap(), original);
    }
    fs::write(
        fixture.0.join("native.json"),
        r#"{"rules":{"omnicaliber/no-em-dash":{}}}"#,
    )
    .unwrap();
    let native = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(&fixture.0)
        .args([
            "--no-env-file",
            "--config",
            "native.json",
            "--rule",
            "omnicaliber/no-em-dash",
            "--baseline",
            "accepted.json",
            "a.md",
        ])
        .output()
        .unwrap();
    assert!(
        native.status.success(),
        "{}",
        String::from_utf8_lossy(&native.stderr)
    );
    fixture.worker("raise RuntimeError('failed check')");
    let failed = command()
        .args(["--write-baseline", "accepted.json"])
        .output()
        .unwrap();
    assert_eq!(failed.status.code(), Some(2));
    assert_eq!(fs::read(fixture.0.join("accepted.json")).unwrap(), original);
    let report: Value = serde_json::from_slice(&failed.stdout).unwrap();
    assert_eq!(report["completion"], "partial");
    assert_eq!(report["gate"], "error");
    assert_eq!(
        report["artifacts"][0]["completed"],
        json!(["omnicaliber/no-em-dash"])
    );
}

#[test]
fn baseline_generation_uses_final_fix_results_and_ignores_display_filters() {
    let fixture = Fixture::new();
    fs::write(fixture.0.join("a.md"), "bad text").unwrap();
    fixture.worker("result = {'findings': [{'message': 'replace bad', 'location': {'kind': 'prose', 'span': {'start': 0, 'end': 3}}, 'fix': {'safety': 'safe', 'edits': [{'span': {'start': 0, 'end': 3}, 'replacement': 'good'}]}}]} if r['prose']['text'].startswith('bad') else {'findings': []}");
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(&fixture.0)
        .args([
            "--config",
            "policy.json",
            "--fix",
            "--write-baseline",
            "accepted.json",
            "a.md",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        fs::read_to_string(fixture.0.join("a.md")).unwrap(),
        "good text"
    );
    let saved: Value =
        serde_json::from_slice(&fs::read(fixture.0.join("accepted.json")).unwrap()).unwrap();
    assert_eq!(saved["entries"], json!({}), "the fix left no findings");

    fs::write(fixture.0.join("a.md"), "bad text").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(&fixture.0)
        .args([
            "--config",
            "policy.json",
            "--quiet",
            "--write-baseline",
            "accepted.json",
            "a.md",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let saved: Value =
        serde_json::from_slice(&fs::read(fixture.0.join("accepted.json")).unwrap()).unwrap();
    assert_eq!(
        saved["entries"]["a.md"]["revision"]["occurrences"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn semantic_selection_requires_budget_but_local_selection_does_not() {
    let config = examples().join("proposal-policy.json");
    let input = examples().join("proposal-supported.json");
    for mode in [vec!["--rule", "omnicaliber/json-schema"], vec![]] {
        let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg("check")
            .args(["--config"])
            .arg(&config)
            .args(&mode)
            .arg(&input)
            .env_remove("OPENROUTER_API_KEY")
            .output()
            .unwrap();
        if mode.is_empty() {
            assert_eq!(output.status.code(), Some(2));
            assert!(String::from_utf8_lossy(&output.stderr).contains("needs --budget"));
        } else {
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
}

#[test]
fn surviving_worker_findings_keep_baseline_acceptance_across_fix_modes() {
    let fixture = Fixture::new();
    fs::write(fixture.0.join("a.md"), "bad text").unwrap();
    fixture.worker("result = {'findings':[{'message':'review text','location': {'kind': 'prose', 'span': {'start':0,'end':3}}}]}");
    for (write_fix, read_fix) in [(false, true), (true, false)] {
        for (write, fix) in [(true, write_fix), (false, read_fix)] {
            let mut command = Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
            command.arg("check");
            command
                .current_dir(&fixture.0)
                .args(["--config", "policy.json"]);
            if fix {
                command.arg("--fix");
            }
            command.args([
                if write {
                    "--write-baseline"
                } else {
                    "--baseline"
                },
                "accepted.json",
                "a.md",
            ]);
            let output = command.output().unwrap();
            assert!(
                output.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&output.stderr),
                String::from_utf8_lossy(&output.stdout)
            );
            let baseline: Value =
                serde_json::from_slice(&fs::read(fixture.0.join("accepted.json")).unwrap())
                    .unwrap();
            assert_eq!(
                baseline["entries"]["a.md"]["accepted"]
                    .as_array()
                    .unwrap()
                    .len(),
                1
            );
            assert_eq!(
                fs::read_to_string(fixture.0.join("a.md")).unwrap(),
                "bad text"
            );
        }
    }
}

#[tokio::test]
async fn fix_mode_preserves_findings_and_reports_worker_implementation_changes() {
    let fixture = Fixture::new();
    fs::write(fixture.0.join("a.md"), "bad text").unwrap();
    fixture.worker("p=pathlib.Path(__file__)\np.write_text(p.read_text()+'\\n# changed')\nresult = {'findings':[{'message':'review text','location': {'kind': 'prose', 'span': {'start':0,'end':3}}}]}");
    let outcome = fixture
        .load()
        .unwrap()
        .fix(
            &fixture.0.join("a.md"),
            &[],
            omnicaliber_core::execution::fix::Tier::Safe,
            &Cancellation::default(),
        )
        .await
        .unwrap();
    assert_eq!(outcome.report.artifacts()[0].findings().len(), 1);
    assert!(
        outcome.report.artifacts()[0]
            .failures()
            .iter()
            .any(|failure| failure.subject.as_str() == "fixture/check")
    );
    assert!(outcome.file.is_none());
}

#[tokio::test]
async fn artifact_semantics_do_not_depend_on_other_artifacts_rule_implementations() {
    let fixture = Fixture::new();
    fixture.write("other.json", &json!({"protocol":2,"id":"other","version":"1.0.0","command":["python3","./other.py"],"rules":{"check":{"requires":["prose"],"options_schema":{"type":"object"}}}}));
    fs::write(
        fixture.0.join("other.py"),
        common::worker("other", "result = {'findings': []}"),
    )
    .unwrap();
    fixture.edit("policy.json", |policy| {
        policy["plugins"]
            .as_array_mut()
            .unwrap()
            .push(json!({"manifest":"other.json","version":"1.0.0"}));
        policy["overrides"] =
            json!([{"files":["b.md"],"rules":{"fixture/check":{"enabled":false},"other/check":{}}}]);
    });
    let host = fixture.load().unwrap();
    let cancel = Cancellation::default();
    let first = fixture.0.join("a.md");
    let second = fixture.0.join("b.md");
    fs::write(&second, "second source").unwrap();
    let single = host
        .run(std::slice::from_ref(&first), &[], false, &cancel)
        .await
        .unwrap();
    let batch = host
        .run(&[first.clone(), second], &[], false, &cancel)
        .await
        .unwrap();
    assert_eq!(batch.gate(), Gate::Clean);
    assert_eq!(
        single.artifacts()[0].evaluation_identities(),
        batch.artifacts()[0].evaluation_identities()
    );
    let fixed = host
        .fix(
            &first,
            &[],
            omnicaliber_core::execution::fix::Tier::Safe,
            &cancel,
        )
        .await
        .unwrap();
    assert_eq!(
        single.artifacts()[0].evaluation_identities(),
        fixed.report.artifacts()[0].evaluation_identities()
    );
}

#[test]
fn fix_writeback_preserves_intervening_changes_and_independent_results() {
    for action in [
        "p.write_text('editor text')",
        "p.unlink(); p.write_text('bad text')",
        "p.unlink()",
    ] {
        let fixture = Fixture::new();
        for name in ["a.md", "b.md"] {
            fs::write(fixture.0.join(name), "bad text").unwrap();
        }
        fixture.worker(&format!(
            "marker = pathlib.Path('changed')\nif not marker.exists():\n    p = pathlib.Path('a.md')\n    {action}\n    marker.touch()\nresult = {{'findings': [{{'message': 'replace bad', 'location': {{'kind': 'prose', 'span': {{'start': 0, 'end': 3}}}}, 'fix': {{'safety': 'safe', 'edits': [{{'span': {{'start': 0, 'end': 3}}, 'replacement': 'good'}}]}}}}]}} if r['prose']['text'].startswith('bad') else {{'findings': [{{'message': 'review result', 'location': {{'kind': 'prose', 'span': {{'start': 0, 'end': 4}}}}}}]}}"
        ));
        let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg("check")
            .current_dir(&fixture.0)
            .args(["--config", "policy.json", "--fix", "a.md", "b.md"])
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(2),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stderr).contains("rerun fixes"));
        assert!(String::from_utf8_lossy(&output.stdout).contains("review result"));
        let path = fixture.0.join("a.md");
        match action {
            "p.write_text('editor text')" => {
                assert_eq!(fs::read_to_string(&path).unwrap(), "editor text");
            }
            "p.unlink()" => assert!(!path.exists()),
            _ => assert_eq!(fs::read_to_string(&path).unwrap(), "bad text"),
        }
        assert_eq!(
            fs::read_to_string(fixture.0.join("b.md")).unwrap(),
            "good text"
        );
    }
}

#[tokio::test]
async fn worker_entries_take_the_common_settings() {
    let fixture = Fixture::new();
    fixture.edit("plugin.json", |v| {
        v["rules"]["check"]["options_schema"] = json!({"type": "object"});
    });
    fixture.edit("policy.json", |v| {
        v["rules"]["fixture/check"] = json!({"options": {"phrase": "Café"}});
        v["overrides"] =
            json!([{"files": ["a.md"], "rules": {"fixture/check": {"severity": "warning"}}}]);
    });
    fixture.worker(
        "assert r['options'] == {'phrase': 'Café'}\nresult = {'findings': [{'message': 'found', 'location': {'kind': 'prose', 'span': {'start': 0, 'end': 5}}}]}",
    );
    let report = fixture
        .load()
        .unwrap()
        .run(&fixture.paths(), &[], false, &Cancellation::default())
        .await
        .unwrap();
    assert!(report.artifacts()[0].failures().is_empty(), "{report:?}");
    assert_eq!(
        report.artifacts()[0].findings()[0].severity(),
        omnicaliber_core::Severity::Warning,
        "{report:?}"
    );
    assert_eq!(report.gate(), Gate::Clean);
}

#[test]
fn worker_entries_reject_settings_that_workers_cannot_honor() {
    for (settings, expected) in [
        (
            json!({"confidence_threshold": 0.5}),
            "confidence_threshold is not supported",
        ),
        (
            json!({"derivations": ["pdf-text"]}),
            "derivations are not supported",
        ),
    ] {
        let fixture = Fixture::new();
        fixture.edit("policy.json", |v| v["rules"]["fixture/check"] = settings);
        let error = fixture.load().err().unwrap();
        assert!(error.contains(expected), "{error}");
    }
    let fixture = Fixture::new();
    fixture.edit("policy.json", |v| {
        v["rules"]["omnicaliber/no-em-dash"] = json!({"projections": {}});
    });
    let error = fixture.load().err().unwrap();
    assert!(
        error.contains("projections are for worker rules"),
        "{error}"
    );
}

#[test]
fn adapters_replace_source_readers_but_not_document_formats() {
    for extension in ["md", "json", "txt", "pdf"] {
        let fixture = Fixture::new();
        fixture.edit("policy.json", |v| {
            v["formats"] = json!({extension: {"id": "fixture/adapt", "options": {}}});
        });
        let error = fixture.load().err().unwrap();
        assert!(error.contains(&format!("formats.{extension}: ")), "{error}");
    }
    for extension in ["rs", "toml"] {
        let fixture = Fixture::new();
        fixture.edit("policy.json", |v| {
            v["formats"] = json!({extension: {"id": "fixture/adapt", "options": {}}});
        });
        assert!(fixture.load().is_ok(), "{extension}");
    }
}
