//! Watch must invalidate clean checks on reference and implementation changes.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]
use serde_json::{Value, json};
use std::{
    fs,
    process::{Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

struct Temp(std::path::PathBuf);
impl Temp {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "plugin-watch-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn path(&self) -> &std::path::Path {
        &self.0
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Child(std::process::Child);
impl Drop for Child {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn references_and_worker_changes_refresh_clean_evaluations() {
    let root = Temp::new();
    let external = Temp::new();
    let reference = external.path().join("terms.md");
    fs::write(&reference, "# Before\n").unwrap();
    fs::write(root.path().join("input.md"), "# Primary\n").unwrap();
    let manifest = json!({"protocol":1,"id":"watch","version":"1.0.0","command":["python3","./worker.py"],"rules":{"check":{"requires":["omnicaliber/fact-inputs@1"],"inputs":{"reference":{"capability":"omnicaliber/headings@1","source":"terms"}},"options_schema":{"type":"object"}}}});
    let policy = json!({"protocol":1,"plugins":[{"manifest":"manifest.json","version":"1.0.0"}],"rules":{"watch/check":{}},"sources":{"terms":reference}});
    fs::write(root.path().join("manifest.json"), manifest.to_string()).unwrap();
    fs::write(root.path().join("policy.json"), policy.to_string()).unwrap();
    let worker = "import json,sys\nr=json.load(sys.stdin)\nf=r['inputs']['reference']\nprint(json.dumps({'protocol':1,'id':'watch','version':'1.0.0','result':{'inputs':{'reference':{k:f[k] for k in ('identity','capability','snapshot')}},'findings':[]}}))\n";
    fs::write(root.path().join("worker.py"), worker).unwrap();
    let mut child = Child(
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(root.path())
            .args([
                "plugins",
                "--config",
                "policy.json",
                "--watch",
                "--watch-refresh-seconds",
                "3600",
                "--output-format",
                "json",
                "input.md",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let output = child.0.stdout.take().unwrap();
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        for report in serde_json::Deserializer::from_reader(output).into_iter::<Value>() {
            if sender.send(report.expect("valid report JSON")).is_err() {
                break;
            }
        }
    });
    let first = receiver
        .recv_timeout(Duration::from_secs(20))
        .expect("initial report");
    assert_eq!(first["gate"], "clean");
    let snapshot = first["artifacts"][0]["inputs"]["watch/check"]["reference"]["snapshot"].clone();
    fs::write(&reference, "# After\n").unwrap();
    let updated = receive_until(&receiver, "reference content", |report| {
        report["artifacts"][0]["inputs"]["watch/check"]["reference"]["snapshot"] != snapshot
    });
    assert_eq!(updated["gate"], "clean");
    let semantics = updated["artifacts"][0]["semantics"].clone();
    fs::write(
        root.path().join("worker.py"),
        format!("{worker}\n# New implementation revision\n"),
    )
    .unwrap();
    let revised = receive_until(&receiver, "worker implementation", |report| {
        report["artifacts"][0]["semantics"] != semantics
    });
    assert_eq!(revised["gate"], "clean");
    fs::remove_file(&reference).unwrap();
    let missing = receive_until(&receiver, "missing reference", |report| {
        report["gate"] == "error"
    });
    assert!(
        !missing["artifacts"][0]["failures"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    fs::write(&reference, "# Restored\n").unwrap();
    assert_eq!(
        receive_until(&receiver, "restored reference", |report| report["gate"]
            == "clean")["gate"],
        "clean"
    );
    let replacement = Temp::new();
    let next = replacement.path().join("other.md");
    fs::write(&next, "# Different root\n").unwrap();
    let mut policy = policy;
    policy["sources"]["terms"] = json!(next);
    fs::write(root.path().join("policy.json"), policy.to_string()).unwrap();
    let next_path = next.canonicalize().unwrap().display().to_string();
    let switched = receive_until(&receiver, "new reference root", |report| {
        report["artifacts"][0]["inputs"]["watch/check"]["reference"]["path"] == next_path
    });
    assert_eq!(switched["gate"], "clean");
    fs::remove_file(next).unwrap();
    assert_eq!(
        receive_until(&receiver, "missing new reference", |report| report["gate"]
            == "error")["gate"],
        "error"
    );
}

#[test]
fn local_model_watch_requires_no_openrouter_key() {
    let root = Temp::new();
    fs::write(root.path().join("input.md"), "# Primary\n").unwrap();
    let manifest = json!({"protocol":1,"id":"watch","version":"1.0.0","command":["python3","./worker.py"],"rules":{"check":{"requires":["omnicaliber/fact-inputs@1"],"services":["omnicaliber/decisions@1"],"inputs":{"primary":{"capability":"omnicaliber/headings@1","source":"primary"}},"options_schema":{"type":"object"}}}});
    let policy = json!({"protocol":1,"plugins":[{"manifest":"manifest.json","version":"1.0.0"}],"rules":{"watch/check":{}}});
    fs::write(root.path().join("manifest.json"), manifest.to_string()).unwrap();
    fs::write(root.path().join("policy.json"), policy.to_string()).unwrap();
    fs::write(root.path().join("omnicaliber.json"), json!({"rules":{},"decisions":{"provider":"system-one","endpoint":"http://127.0.0.1:1/v1/systemone","model":"tev1:4b","max_retries":0}}).to_string()).unwrap();
    fs::write(root.path().join("budget.json"), json!({"source":"test fixture","budget_usd":1,"models":{"tev1:4b":{"per_request":0.001,"input_per_million":0,"output_per_million":0,"bytes_per_token":4,"output_tokens":100}}}).to_string()).unwrap();
    // Service selection initializes the provider even when this check needs no callback.
    fs::write(root.path().join("worker.py"), "import json,sys\nr=json.loads(sys.stdin.readline())\nf=r['inputs']['primary']\nprint(json.dumps({'protocol':1,'id':'watch','version':'1.0.0','result':{'inputs':{'primary':{k:f[k] for k in ('identity','capability','snapshot')}},'findings':[]}}))\n").unwrap();
    let mut child = Child(
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(root.path())
            .env_remove("OPENROUTER_API_KEY")
            .args([
                "plugins",
                "--config",
                "policy.json",
                "--budget",
                "budget.json",
                "--watch",
                "--watch-refresh-seconds",
                "3600",
                "--output-format",
                "json",
                "input.md",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let output = child.0.stdout.take().unwrap();
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        for report in serde_json::Deserializer::from_reader(output).into_iter::<Value>() {
            if sender.send(report.expect("valid report JSON")).is_err() {
                break;
            }
        }
    });
    let report = receiver
        .recv_timeout(Duration::from_secs(20))
        .expect("local provider report without credentials");
    assert_eq!(report["gate"], "clean", "{report}");
}

fn receive_until(
    receiver: &mpsc::Receiver<Value>,
    stage: &str,
    predicate: impl Fn(&Value) -> bool,
) -> Value {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let report = receiver
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap_or_else(|error| panic!("{stage}: {error}"));
        if predicate(&report) {
            return report;
        }
    }
}

#[test]
fn quiet_and_min_severity_retain_error_findings_in_watch_reports() {
    let root = Temp::new();
    fs::write(root.path().join("input.md"), "one—two—three\n").unwrap();
    fs::write(
        root.path().join("policy.json"),
        json!({
            "protocol": 1,
            "rules": {
                "omnicaliber/no-em-dash": {"severity": "error"},
                "omnicaliber/em-dash-frequency": {"options": {"max_per_1000_words": 0}}
            }
        })
        .to_string(),
    )
    .unwrap();
    for flags in [vec!["--quiet"], vec!["--min-severity", "error"]] {
        let mut child = Child(
            Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
                .current_dir(root.path())
                .args([
                    "plugins",
                    "--config",
                    "policy.json",
                    "--watch",
                    "--output-format",
                    "json",
                    "input.md",
                ])
                .args(flags)
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        );
        let output = child.0.stdout.take().unwrap();
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let first = serde_json::Deserializer::from_reader(output)
                .into_iter::<Value>()
                .next();
            let _ = sender.send(first);
        });
        let report = receiver
            .recv_timeout(Duration::from_secs(20))
            .expect("initial report")
            .unwrap()
            .unwrap();
        assert_eq!(report["gate"], "findings");
        let findings = report["artifacts"][0]["findings"].as_array().unwrap();
        assert_eq!(findings.len(), 2);
        assert!(
            findings
                .iter()
                .all(|finding| finding["rule_id"] == "omnicaliber/no-em-dash")
        );
    }
}
