//! `--watch` with plugin rules: what starts a cycle, and what it reports.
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
    let policy = json!({"plugins":[{"manifest":"manifest.json","version":"1.0.0"}],"rules":{"watch/check":{}},"sources":{"terms":reference}});
    fs::write(root.path().join("manifest.json"), manifest.to_string()).unwrap();
    fs::write(root.path().join("policy.json"), policy.to_string()).unwrap();
    let worker = "import json,sys\nr=json.load(sys.stdin)\nf=r['inputs']['reference']\nprint(json.dumps({'protocol':1,'id':'watch','version':'1.0.0','result':{'inputs':{'reference':{k:f[k] for k in ('identity','capability','snapshot')}},'findings':[]}}))\n";
    fs::write(root.path().join("worker.py"), worker).unwrap();
    let mut child = Child(
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(root.path())
            .args([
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
    let identities = updated["artifacts"][0]["evaluation_identities"].clone();
    fs::write(
        root.path().join("worker.py"),
        format!("{worker}\n# New implementation revision\n"),
    )
    .unwrap();
    let revised = receive_until(&receiver, "worker implementation", |report| {
        report["artifacts"][0]["evaluation_identities"] != identities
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
    let policy = json!({"plugins":[{"manifest":"manifest.json","version":"1.0.0"}],"rules":{"watch/check":{}},"decisions":{"provider":"system-one","endpoint":"http://127.0.0.1:1/v1/systemone","model":"tev1:4b","max_retries":0}});
    fs::write(root.path().join("manifest.json"), manifest.to_string()).unwrap();
    fs::write(root.path().join("policy.json"), policy.to_string()).unwrap();
    fs::write(root.path().join("budget.json"), json!({"source":"test fixture","budget_usd":1,"models":{"tev1:4b":{"per_request":0.001,"input_per_million":0,"output_per_million":0,"bytes_per_token":4,"output_tokens":100}}}).to_string()).unwrap();
    // Service selection initializes the provider even when this check needs no callback.
    fs::write(root.path().join("worker.py"), "import json,sys\nr=json.loads(sys.stdin.readline())\nf=r['inputs']['primary']\nprint(json.dumps({'protocol':1,'id':'watch','version':'1.0.0','result':{'inputs':{'primary':{k:f[k] for k in ('identity','capability','snapshot')}},'findings':[]}}))\n").unwrap();
    let mut child = Child(
        Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .current_dir(root.path())
            .env_remove("OPENROUTER_API_KEY")
            .args([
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

/// A watch of one file with a rule that reports the text of `hidden.txt`, which
/// only its worker knows about.
struct Session {
    root: Temp,
    child: Child,
    output: mpsc::Receiver<String>,
    errors: mpsc::Receiver<String>,
}

impl Session {
    fn start(config: &Value, args: &[&str]) -> Self {
        let root = Temp::new();
        let manifest = json!({
            "protocol": 1, "id": "team", "version": "1.0.0",
            "command": ["python3", "./worker.py"],
            "rules": {"check": {"requires": ["prose"], "options_schema": {"type": "object"}}},
            "reporters": {"summary": {"type": "object"}},
        });
        let mut policy = json!({
            "plugins": [{"manifest": "team.json", "version": "1.0.0"}],
            "rules": {"team/check": {}},
        });
        for (key, value) in config.as_object().unwrap() {
            policy[key] = value.clone();
        }
        let worker = "import json, pathlib, sys\n\
            r = json.load(sys.stdin)\n\
            here = pathlib.Path(__file__).parent\n\
            open(here / 'runs', 'a').write('x')\n\
            found = [{'message': (here / 'hidden.txt').read_text(), 'span': {'start': 0, 'end': 1}}]\n\
            print(json.dumps({'protocol': 1, 'id': 'team', 'version': '1.0.0', 'result': {'findings': found}}))\n";
        for (name, text) in [
            ("team.json", manifest.to_string()),
            ("omnicaliber.json", policy.to_string()),
            ("budget.json", BUDGET.to_owned()),
            ("worker.py", worker.to_owned()),
            ("hidden.txt", "first".to_owned()),
            ("input.md", "text\n".to_owned()),
        ] {
            fs::write(root.path().join(name), text).unwrap();
        }
        let mut child = Child(
            Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
                .current_dir(root.path())
                .env_remove("OPENROUTER_API_KEY")
                .args(["--watch", "--watch-debounce-ms", "50", "input.md"])
                .args(args)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap(),
        );
        let output = lines(child.0.stdout.take().unwrap());
        let errors = lines(child.0.stderr.take().unwrap());
        Self {
            root,
            child,
            output,
            errors,
        }
    }

    fn write(&self, name: &str, text: &str) {
        fs::write(self.root.path().join(name), text).unwrap();
    }

    fn runs(&self) -> usize {
        fs::read(self.root.path().join("runs")).map_or(0, |log| log.len())
    }

    /// Wait for a line that contains `text`, and return the lines before it.
    fn until(lines: &mpsc::Receiver<String>, text: &str) -> Vec<String> {
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut seen = Vec::new();
        loop {
            let line = lines
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap_or_else(|_| panic!("no {text:?} in {seen:#?}"));
            if line.contains(text) {
                return seen;
            }
            seen.push(line);
        }
    }
}

const BUDGET: &str = r#"{"source": "test", "budget_usd": 1, "models": {"m": {"per_request": 0,
    "input_per_million": 0, "output_per_million": 0, "bytes_per_token": 4, "output_tokens": 9}}}"#;

fn lines(stream: impl std::io::Read + Send + 'static) -> mpsc::Receiver<String> {
    use std::io::BufRead as _;
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(stream).lines() {
            if line.map(|line| sender.send(line)).is_err() {
                break;
            }
        }
    });
    receiver
}

#[test]
fn idle_refreshes_notice_undeclared_files_and_print_only_changes() {
    let session = Session::start(&json!({}), &["--watch-refresh-seconds", "1"]);
    Session::until(&session.output, "team/check: first");
    Session::until(&session.errors, "findings reported");
    let deadline = Instant::now() + Duration::from_secs(20);
    while session.runs() < 3 {
        assert!(Instant::now() < deadline, "no idle refresh");
        std::thread::sleep(Duration::from_millis(50));
    }
    session.write("hidden.txt", "second");
    let before = Session::until(&session.output, "team/check: second");
    assert!(
        !before.iter().any(|line| line.contains("team/check")),
        "an unchanged refresh prints nothing: {before:#?}"
    );
}

#[test]
fn a_session_recovers_from_a_broken_manifest_and_names_its_unused_reporter() {
    let reporter = json!({"reporter": {"id": "team/summary", "options": {}}});
    let session = Session::start(&reporter, &["--watch-refresh-seconds", "3600"]);
    Session::until(&session.errors, "reporter doesn't run in watch mode");
    Session::until(&session.output, "team/check: first");
    Session::until(&session.errors, "findings reported");
    let path = session.root.path().join("team.json");
    let manifest = fs::read_to_string(&path).unwrap();
    session.write("team.json", "{");
    Session::until(&session.errors, "team.json");
    session.write("hidden.txt", "fixed");
    session.write("team.json", &manifest);
    Session::until(&session.output, "team/check: fixed");
}

#[test]
#[cfg(unix)]
fn one_budget_lasts_the_session_and_changing_it_needs_a_restart() {
    let mut session = Session::start(&json!({}), &["--budget", "budget.json"]);
    Session::until(&session.output, "team/check: first");
    Session::until(&session.errors, "findings reported");
    session.write(
        "budget.json",
        &BUDGET.replace("\"budget_usd\": 1", "\"budget_usd\": 2"),
    );
    Session::until(&session.errors, "restart the session");
    session.write("budget.json", BUDGET);
    Session::until(&session.output, "team/check: first");

    // The ledger prints when the session ends.
    let pid = session.child.0.id().to_string();
    assert!(
        Command::new("/bin/kill")
            .args(["-INT", &pid])
            .status()
            .unwrap()
            .success()
    );
    Session::until(&session.errors, "_usd\"");
    assert!(session.child.0.wait().unwrap().success());
}
