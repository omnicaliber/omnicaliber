//! End-to-end protocol contracts, using the shipped examples and real processes.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]
#[path = "../../tests/common/mod.rs"]
mod common;

use omnicaliber_core::{
    artifacts::evidence::Snapshot,
    execution::run_results::{Completion, Gate},
    plugins::{Cancellation, Host},
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};
fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("examples/plugins")
}
fn host() -> Host {
    Host::load(common::registry(), &examples().join("policy.json")).unwrap()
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
            .fragments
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
            assert!(diagnostic.fragments.len() >= 2);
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
        let host = Host::load(common::registry(), &examples().join("fix-policy.json")).unwrap();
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
        assert!(artifact.findings()[0].fragments.len() >= 2);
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
        assert_eq!(outcome.fixed, source.replace(" utilise", " use"));
    }
    for policy in ["policy.json", "js-policy.json"] {
        let host = Host::load(common::registry(), &examples().join(policy)).unwrap();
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
                .fragments
                .iter()
                .map(|fragment| {
                    assert_eq!(&source[fragment.span.clone()], fragment.excerpt);
                    fragment.excerpt.as_str()
                })
                .collect();
            assert_eq!(evidence, "Café &amp; tea");
        }
        assert!(findings[0].fragments.len() >= 2);
    }
}

#[tokio::test]
async fn reporters_receive_identical_clean_failed_planned_and_partial_results() {
    let host = host();
    for (paths, plan, gate) in [
        (vec![examples().join("clean.md")], false, Gate::Clean),
        (files(), false, Gate::Findings),
        (
            vec![examples().join("missing.md")],
            true,
            Gate::NotEvaluated,
        ),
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
        )
        .unwrap();
        let text = String::from_utf8(text).unwrap();
        assert!(text.contains("completion:"));
        if gate == Gate::Error {
            assert_eq!(report.artifacts()[0].findings().len(), 1);
            assert!(text.contains("error:"));
        }
        if plan {
            assert!(report.artifacts()[0].snapshot().is_none());
            assert!(report.artifacts()[0].completed().is_empty());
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
        fixture.write("policy.json", &json!({"protocol":1,"plugins":[{"manifest":"plugin.json","version":"1.0.0"}],"rules":{"fixture/check":{}},"formats":{"notes":{"id":"fixture/adapt","options":{}}}}));
        fixture.write("plugin.json", &json!({"protocol":1,"id":"fixture","version":"1.0.0","command":["python3","./worker.py"],"rules":{"check":{"requires":["prose"],"options_schema":{"type":"object","additionalProperties":false}}},"adapters":{"adapt":{"provides":["prose"],"options_schema":{"type":"object"}}},"reporters":{"json":{"type":"object"}}}));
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
        fs::write(self.0.join("worker.py"), format!("import sys, json, time, pathlib\nr = json.load(sys.stdin)\n{body}\nprint(json.dumps({{'protocol': 1, 'id': 'fixture', 'version': '1.0.0', 'result': result}}))\n")).unwrap();
    }
    fn load(&self) -> Result<Host, String> {
        Host::load(common::registry(), &self.0.join("policy.json"))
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
            (|v: &mut Value| v["protocol"] = json!(2)) as fn(&mut Value),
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
            |v| v["rules"]["fixture/check"] = json!({"typo":1}),
            "options",
        ),
        (
            "policy.json",
            |v| v["overrides"] = json!([{"files":"*.md","rules":{"fixture/check":{"typo":1}}}]),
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
    fixture.edit("plugin.json", |v| v["protocol"] = json!(2));
    let error = fixture
        .load()
        .err()
        .expect("a manifest outside the supported range should fail preflight");
    assert!(error.contains("protocol 2"), "{error}");
    assert!(error.contains("host supports protocol 1..=1"), "{error}");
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
        v["overrides"] = json!([{"files":"*.md","rules":{"fixture/check":null}},{"files":"a.md","rules":{"fixture/check":{}}}]);
    });
    let host = fixture.load().unwrap();
    let report = host
        .run(&fixture.paths(), &[], false, &Cancellation::default())
        .await
        .unwrap();
    assert_eq!(report.gate(), Gate::Clean);
    assert_eq!(report.artifacts()[0].completed(), ["fixture/check"]);
    assert!(
        host.inspect(&[fixture.0.join("b.md")], &["fixture/check".into()])
            .is_err()
    );
    assert!(
        host.inspect(&[fixture.0.join("missing.pdf")], &[])
            .unwrap_err()
            .contains("lacks required capability prose")
    );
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
        assert!(report.artifacts()[0].completed().is_empty());
    }
    for body in [
        "result = {'findings': [{'span': {'start': 3, 'end': 4}, 'message': 'split Unicode'}]}",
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
    fixture.edit("policy.json", |v| v["timeout_ms"] = json!(50));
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
        v["timeout_ms"] = json!(30_000);
        // The cancellation marker must follow the first completed artifact.
        v["jobs"] = json!(1);
    });
    let host = fixture.load().unwrap();
    let cancellation = Cancellation::default();
    fs::write(fixture.0.join("b.md"), "Other text").unwrap();
    let paths = vec![fixture.0.join("b.md"), fixture.0.join("a.md")];
    // The first call completes; a marker proves the second call is in flight.
    let marker = fixture.0.join("started");
    fixture.worker(&format!("if 'Café & tea' == r['prose']['text']:\n    pathlib.Path({:?}).touch()\n    time.sleep(10)\nresult = {{'findings': [{{'span': {{'start': 0, 'end': 1}}, 'message': 'found'}}]}}", marker.to_str().unwrap()));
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
fn cli_reports_failures_without_clean_exit_and_inspects_without_inputs() {
    let fixture = Fixture::new();
    fixture.edit("policy.json", |v| {
        v["reporter"] = json!({"id":"fixture/json","options":{}});
    });
    fixture.worker("if r['operation'] == 'report':\n    raise RuntimeError('reporter exploded')\nresult = {'findings': [{'span': {'start': 0, 'end': 1}, 'message': 'retained'}]}");
    let command = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        command
            .args(["plugins", "--config"])
            .arg(fixture.0.join("policy.json"));
        command
    };
    let output = command().arg(&fixture.paths()[0]).output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stdout).contains("retained"));
    assert!(String::from_utf8_lossy(&output.stderr).contains("reporter failed"));
    let output = command().arg("--inspect").output().unwrap();
    assert!(output.status.success());
    assert!(serde_json::from_slice::<Value>(&output.stdout).unwrap()["plugins"].is_array());
}

#[test]
fn rejects_duplicate_json_identities_and_exports_across_roles() {
    let fixture = Fixture::new();
    let policy = fs::read_to_string(fixture.0.join("policy.json")).unwrap();
    fs::write(
        fixture.0.join("policy.json"),
        policy.replace(
            "\"fixture/check\":{}",
            "\"fixture/check\":{},\"fixture/check\":null",
        ),
    )
    .unwrap();
    assert!(fixture.load().err().unwrap().contains("duplicate identity"));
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

#[cfg(unix)]
fn check_cli_cancellation(reporting: bool) {
    let fixture = Fixture::new();
    fixture.edit("policy.json", |value| value["jobs"] = json!(1));
    fs::write(fixture.0.join("b.md"), "Other").unwrap();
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
        vec![fixture.0.join("b.md"), fixture.0.join("a.md")]
    };
    fixture.worker(&format!(
        "if {condition}:\n    import os\n    pathlib.Path({:?}).write_text(str(os.getpid()))\n    time.sleep(30)\nresult = {{'findings': [{{'span': {{'start': 0, 'end': 1}}, 'message': 'completed finding'}}]}}",
        marker.to_str().unwrap()
    ));
    let mut child = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .args(["plugins", "--config"])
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
    assert!(
        text.contains("cancelled") || String::from_utf8_lossy(&output.stderr).contains("cancelled")
    );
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

#[test]
fn fileless_inspection_distinguishes_available_exports_and_selected_policy() {
    let report = host().inspect(&[], &[]).unwrap();
    assert_eq!(report["rules"]["phrases/avoid"]["phrase"], "Café & tea");
    assert_eq!(report["formats"]["notes"]["id"], "notes/text");
    assert_eq!(report["overrides"][0]["files"], "clean.md");
    assert_eq!(report["artifacts"], json!([]));
}

#[test]
fn mixed_cli_baseline_matches_native_and_never_overwrites_on_incomplete_work() {
    let fixture = Fixture::new();
    fs::write(fixture.0.join("a.md"), "An example—aside.").unwrap();
    fixture.edit("policy.json", |value| {
        value["rules"]["omnicaliber/no-em-dash"] = json!({});
    });
    fixture.worker(
        "result = {'findings': [{'message': 'worker finding', 'span': {'start': 0, 'end': 2}}]}",
    );
    let command = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        command.current_dir(&fixture.0).args([
            "plugins",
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
    assert_eq!(
        report["artifacts"][0]["completed"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert!(
        report["artifacts"][0]["findings"]
            .as_array()
            .unwrap()
            .iter()
            .all(|finding| finding["accepted"] == true)
    );
    let native = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .current_dir(&fixture.0)
        .args([
            "--no-env-file",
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
        report["artifacts"][0]["findings"][0]["rule_id"],
        "omnicaliber/no-em-dash"
    );
}

#[test]
fn baseline_generation_uses_final_fix_results_and_ignores_display_filters() {
    let fixture = Fixture::new();
    fs::write(fixture.0.join("a.md"), "bad text").unwrap();
    fixture.worker("p = pathlib.Path('calls')\np.write_text(p.read_text() + 'x' if p.exists() else 'x')\nresult = {'findings': [{'message': 'replace bad', 'span': {'start': 0, 'end': 3}, 'fix': {'safety': 'safe', 'edits': [{'span': {'start': 0, 'end': 3}, 'replacement': 'good'}]}}]} if r['prose']['text'].startswith('bad') else {'findings': []}");
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .current_dir(&fixture.0)
        .args([
            "plugins",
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
    assert_eq!(fs::read_to_string(fixture.0.join("calls")).unwrap(), "xx");
    let saved: Value =
        serde_json::from_slice(&fs::read(fixture.0.join("accepted.json")).unwrap()).unwrap();
    assert_eq!(
        saved["entries"]["a.md"]["revision"]["occurrences"],
        json!([])
    );
    assert_eq!(
        saved["entries"]["a.md"]["revision"]["evaluations"][0]["complete"],
        true
    );

    fs::write(fixture.0.join("a.md"), "bad text").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .current_dir(&fixture.0)
        .args([
            "plugins",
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
fn semantic_selection_requires_budget_but_planning_and_local_selection_do_not() {
    let config = examples().join("proposal-policy.json");
    let input = examples().join("proposal-supported.json");
    for mode in [
        vec!["--plan"],
        vec!["--rule", "omnicaliber/json-schema"],
        vec![],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .args(["plugins", "--config"])
            .arg(&config)
            .args(&mode)
            .arg(&input)
            .env_remove("OPENROUTER_API_KEY")
            .output()
            .unwrap();
        if mode.is_empty() {
            assert_eq!(output.status.code(), Some(2));
            assert!(String::from_utf8_lossy(&output.stderr).contains("require --budget"));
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
    fixture.worker("result = {'findings':[{'message':'review text','span':{'start':0,'end':3}}]}");
    for (write_fix, read_fix) in [(false, true), (true, false)] {
        for (write, fix) in [(true, write_fix), (false, read_fix)] {
            let mut command = Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
            command
                .current_dir(&fixture.0)
                .args(["plugins", "--config", "policy.json"]);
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
    fixture.worker("p=pathlib.Path(__file__)\np.write_text(p.read_text()+'\\n# changed')\nresult = {'findings':[{'message':'review text','span':{'start':0,'end':3}}]}");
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
    assert_eq!(outcome.report.findings().len(), 1);
    assert!(
        outcome
            .report
            .failures()
            .iter()
            .any(|failure| failure.extension == "implementation")
    );
    assert_eq!(outcome.fixed, "bad text");
}

#[tokio::test]
async fn artifact_semantics_do_not_depend_on_other_artifacts_rule_implementations() {
    let fixture = Fixture::new();
    fixture.write("other.json", &json!({"protocol":1,"id":"other","version":"1.0.0","command":["python3","./other.py"],"rules":{"check":{"requires":["prose"],"options_schema":{"type":"object"}}}}));
    fs::write(fixture.0.join("other.py"), "import json,sys\njson.load(sys.stdin)\nprint(json.dumps({'protocol':1,'id':'other','version':'1.0.0','result':{'findings':[]}}))\n").unwrap();
    fixture.edit("policy.json", |policy| {
        policy["plugins"]
            .as_array_mut()
            .unwrap()
            .push(json!({"manifest":"other.json","version":"1.0.0"}));
        policy["overrides"] =
            json!([{"files":"b.md","rules":{"fixture/check":null,"other/check":{}}}]);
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
        single.artifacts()[0].semantics(),
        batch.artifacts()[0].semantics()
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
    assert_eq!(single.artifacts()[0].semantics(), fixed.report.semantics());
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
            "marker = pathlib.Path('changed')\nif not marker.exists():\n    p = pathlib.Path('a.md')\n    {action}\n    marker.touch()\nresult = {{'findings': [{{'message': 'replace bad', 'span': {{'start': 0, 'end': 3}}, 'fix': {{'safety': 'safe', 'edits': [{{'span': {{'start': 0, 'end': 3}}, 'replacement': 'good'}}]}}}}]}} if r['prose']['text'].startswith('bad') else {{'findings': [{{'message': 'review result', 'span': {{'start': 0, 'end': 4}}}}]}}"
        ));
        let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(&fixture.0)
            .args([
                "plugins",
                "--config",
                "policy.json",
                "--fix",
                "a.md",
                "b.md",
            ])
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(2),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("rerun fixes"));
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

#[test]
fn min_severity_and_quiet_filter_display_without_changing_the_gate() {
    let fixture = Fixture::new();
    fs::write(fixture.0.join("a.md"), "one—two—three\n").unwrap();
    let invoke = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(&fixture.0)
            .args(["plugins", "--config", "policy.json", "--text", "a.md"])
            .args(args)
            .output()
            .unwrap()
    };
    for severity in ["warning", "error"] {
        fixture.write(
            "policy.json",
            &json!({
                "protocol": 1,
                "rules": {
                    "omnicaliber/no-em-dash": {"severity": severity},
                    "omnicaliber/em-dash-frequency": {"options": {"max_per_1000_words": 0}}
                }
            }),
        );
        for (flags, show_info, show_warning) in [
            (vec![], true, true),
            (vec!["--min-severity", "info"], true, true),
            (vec!["--min-severity", "warning"], false, true),
            (vec!["--min-severity", "error"], false, false),
            (vec!["--quiet"], false, false),
        ] {
            let output = invoke(&flags);
            let text = String::from_utf8(output.stdout).unwrap();
            assert_eq!(output.status.code(), Some(i32::from(severity == "error")));
            assert_eq!(
                text.contains("omnicaliber/em-dash-frequency:"),
                show_info,
                "{text}"
            );
            assert_eq!(
                text.contains("omnicaliber/no-em-dash:"),
                severity == "error" || show_warning,
                "{text}"
            );
        }
        for format in ["text", "json", "sarif"] {
            let quiet = invoke(&["--quiet", "--output-format", format]);
            let explicit = invoke(&["--min-severity", "error", "--output-format", format]);
            assert_eq!(quiet.status.code(), explicit.status.code());
            assert_eq!(quiet.stdout, explicit.stdout);
        }
    }
}
