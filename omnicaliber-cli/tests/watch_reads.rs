//! `--watch` with rules that read other files: after a file that a check read
//! changes, the session reports what a fresh run reports.
#![allow(clippy::unwrap_used, reason = "test fixtures")]

use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead as _, BufReader},
    process::{Child, Command, Stdio},
    sync::mpsc::{Receiver, channel},
    time::{Duration, Instant},
};

/// Longer than any test, so a refresh can't hide a change that wasn't observed.
const NEVER: &str = "3600";

struct Project {
    root: tempfile::TempDir,
    /// The file to check.
    input: &'static str,
}

impl Project {
    fn new(config: &Value, input: &'static str, files: &[(&str, &str)]) -> Self {
        let root = tempfile::tempdir().unwrap();
        let project = Self { root, input };
        project.write("omnicaliber.json", &config.to_string());
        for (path, text) in files {
            project.write(path, text);
        }
        project
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.root.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn remove(&self, path: &str) {
        fs::remove_file(self.root.path().join(path)).unwrap();
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        command.arg("check");
        command
            .current_dir(self.root.path())
            .args(["--no-env-file", "--no-cache"]);
        if !args.contains(&"--output-format") {
            command.args(["--output-format", "json"]);
        }
        command.args(args).arg(self.input);
        command
    }

    /// What a fresh run reports, and its exit code.
    fn fresh(&self) -> (Option<i32>, Value) {
        let output = self.command(&[]).output().unwrap();
        let report = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
            panic!("{error}: {}", String::from_utf8_lossy(&output.stderr));
        });
        (output.status.code(), results(&report))
    }
}

/// The findings and failures of each file.
fn results(report: &Value) -> Value {
    let artifacts = report["artifacts"].as_array().unwrap();
    artifacts
        .iter()
        .map(|artifact| json!([artifact["path"], artifact["findings"], artifact["failures"]]))
        .collect()
}

struct Session<'a> {
    project: &'a Project,
    child: Child,
    reports: Receiver<Value>,
    errors: Receiver<String>,
}

impl<'a> Session<'a> {
    fn start(project: &'a Project, refresh_seconds: &str) -> Self {
        Self::with(project, &["--watch-refresh-seconds", refresh_seconds])
    }

    fn with(project: &'a Project, args: &[&str]) -> Self {
        Self::spawn(project, Command::new("env"), args)
    }

    /// Start the session through `launcher`, which runs the command that its
    /// arguments end with.
    fn spawn(project: &'a Project, mut launcher: Command, args: &[&str]) -> Self {
        let session = project.command(&[&["--watch", "--watch-debounce-ms", "50"], args].concat());
        let mut child = launcher
            .arg(session.get_program())
            .args(session.get_args())
            .current_dir(project.root.path())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let (sender, reports) = channel();
        std::thread::spawn(move || {
            for report in serde_json::Deserializer::from_reader(output).into_iter::<Value>() {
                if report.map(|report| sender.send(report)).is_err() {
                    break;
                }
            }
        });
        let output = BufReader::new(child.stderr.take().unwrap());
        let (sender, errors) = channel();
        std::thread::spawn(move || {
            for line in output.lines().map_while(Result::ok) {
                let _ = sender.send(line);
            }
        });
        Self {
            project,
            child,
            reports,
            errors,
        }
    }

    /// Wait for the report that a fresh run gives, which must exit with `code`.
    fn matches_fresh_run(&self, code: i32) {
        let (exit, expected) = self.project.fresh();
        assert_eq!(exit, Some(code), "{expected:#}");
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut last = Value::Null;
        while last != expected {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.reports.recv_timeout(left) {
                Ok(report) => last = results(&report),
                Err(error) => panic!("{error}: expected {expected:#}\nlast report {last:#}"),
            }
        }
    }

    fn fails_with(&self, text: &str) {
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut seen = Vec::new();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.errors.recv_timeout(left) {
                Ok(line) if line.contains(text) => return,
                Ok(line) => seen.push(line),
                Err(error) => panic!("{error}: no {text:?} in {seen:#?}"),
            }
        }
    }
}

impl Drop for Session<'_> {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn inputs(root: &str) -> String {
    json!({
        "projects": [{"name": "local", "root": root, "revision": "working-tree", "heading_anchors": "gfm"}],
        "reference_types": [{
            "name": "adr",
            "references": r"\bADR-(?P<id>[0-9]{4})\b",
            "definitions": r"^adr/(?P<id>[0-9]{4})-[^/]+\.md$",
        }],
        "supersession": {"type": "genre/adr@1", "field": "superseded_by", "reference_type": "adr"},
    })
    .to_string()
}

fn references(rule: &str, readme: &str, files: &[(&str, &str)]) -> Project {
    let config = json!({
        "project": "project.json",
        "rules": {rule: {}},
        "facets": {"genre": {"signals": [{"type": "genre/adr@1", "paths": ["adr/*.md"]}]}},
    });
    let project = Project::new(&config, "README.md", files);
    project.write("project.json", &inputs("."));
    project.write("README.md", readme);
    project
}

#[test]
fn published_routes_watch_both_sources_for_collisions() {
    let project = references(
        "omnicaliber/references-exist",
        "[x](/guide/#title)\n",
        &[("pages/guide.md", "# Title\n")],
    );
    let mut config: Value = serde_json::from_str(&inputs(".")).unwrap();
    config["projects"][0]["site_routes"] = json!([{"prefix": "/", "source": "pages"}]);
    project.write("project.json", &config.to_string());
    let session = Session::start(&project, NEVER);
    session.matches_fresh_run(0);
    project.write("pages/guide/index.md", "# Other\n");
    session.matches_fresh_run(1);
    project.remove("pages/guide.md");
    session.matches_fresh_run(1);
    project.write("pages/guide/index.md", "# Title\n");
    session.matches_fresh_run(0);
}

#[test]
fn references_exist_follows_link_targets_and_the_project_file() {
    let readme = "[x](docs/target.md#title) and [y](later/new.md)\n";
    let files = [("docs/target.md", "# Title\n"), ("later/new.md", "x\n")];
    let project = references("omnicaliber/references-exist", readme, &files);
    let session = Session::start(&project, NEVER);
    session.matches_fresh_run(0);

    project.remove("docs/target.md");
    session.matches_fresh_run(1);
    project.write("docs/target.md", "# Other\n");
    session.matches_fresh_run(1);
    project.write("docs/target.md", "# Title\n");
    session.matches_fresh_run(0);

    // A new link to a directory that doesn't exist yet.
    project.write("README.md", "[z](a/b/c.md)\n");
    session.matches_fresh_run(1);
    project.write("a/b/c.md", "x\n");
    session.matches_fresh_run(0);

    project.write("project.json", &inputs("nope"));
    session.fails_with("nope: No such file or directory");
    // The root appears without the link's target.
    fs::create_dir(project.root.path().join("nope")).unwrap();
    session.matches_fresh_run(2);
    project.write("project.json", &inputs("."));
    session.matches_fresh_run(0);
}

/// Point a symlink somewhere else.
#[cfg(unix)]
fn relink(project: &Project, link: &str, target: &str) {
    let link = project.root.path().join(link);
    let _ = fs::remove_file(&link);
    std::os::unix::fs::symlink(target, link).unwrap();
}

#[cfg(unix)]
#[test]
fn references_exist_follows_the_symlinks_in_a_link() {
    let files = [("one/a.md", "x\n"), ("two/b.md", "x\n")];
    let readme = "[x](current/a.md)\n";
    let project = references("omnicaliber/references-exist", readme, &files);
    relink(&project, "current", "one");
    let session = Session::start(&project, NEVER);
    session.matches_fresh_run(0);
    relink(&project, "current", "two");
    session.matches_fresh_run(1);
    relink(&project, "current", "three");
    session.matches_fresh_run(2);
    project.write("three/a.md", "x\n");
    session.matches_fresh_run(0);
}

#[test]
fn references_exist_follows_the_only_file_in_a_linked_directory() {
    let files = [("docs/a.md", "x\n")];
    let project = references("omnicaliber/references-exist", "[x](docs/)\n", &files);
    let session = Session::start(&project, NEVER);
    session.matches_fresh_run(0);
    project.remove("docs/a.md");
    session.matches_fresh_run(1);
}

/// Each directory needs its own watch, and adding them one by one took minutes
/// on macOS.
#[test]
fn links_into_many_directories_keep_the_session_responsive() {
    let project = references("omnicaliber/references-exist", "", &[]);
    let links = (0..800).map(|index| {
        project.write(&format!("d{index}/a.md"), "x\n");
        format!("[x](d{index}/a.md)")
    });
    let readme: Vec<_> = links.collect();
    project.write("README.md", &readme.join("\n"));
    let session = Session::start(&project, NEVER);
    session.matches_fresh_run(0);
    project.remove("d799/a.md");
    session.matches_fresh_run(1);
}

/// macOS allows fewer watches when a process can open fewer files. At that limit,
/// the session must still see an edit to its input.
#[cfg(unix)]
#[test]
fn links_beyond_the_watch_limit_do_not_hide_an_edit_to_the_input() {
    let project = references("omnicaliber/references-exist", "", &[]);
    let links = (0..60).map(|index| {
        project.write(&format!("d{index}/a.md"), "x\n");
        format!("[x](d{index}/a.md)")
    });
    let readme: Vec<_> = links.collect();
    let readme = readme.join("\n");
    project.write("README.md", &readme);
    let mut command = Command::new("sh");
    command.args(["-c", "ulimit -n 256 && exec \"$0\" \"$@\""]);
    let session = Session::spawn(&project, command, &["--watch-refresh-seconds", NEVER]);
    session.matches_fresh_run(0);
    // Let the session finish changing what it watches.
    std::thread::sleep(Duration::from_secs(2));
    project.write("README.md", &format!("{readme}\n[y](missing.md)\n"));
    session.matches_fresh_run(1);
}

/// Polling reports an unreadable directory again each second.
#[cfg(unix)]
#[test]
fn an_unreadable_linked_directory_does_not_repeat_the_report() {
    use std::os::unix::fs::PermissionsExt as _;
    let config = json!({"rules": {"omnicaliber/sync": {}}});
    let files = [
        ("a.py", "# omnicaliber-sync: lib/b.py#LIMIT\nLIMIT = 5\n"),
        ("lib/b.py", "LIMIT = 5\n"),
    ];
    let project = Project::new(&config, "a.py", &files);
    let lib = project.root.path().join("lib");
    let allow = |mode| fs::set_permissions(&lib, fs::Permissions::from_mode(mode)).unwrap();
    allow(0o000);
    if fs::read_dir(&lib).is_ok() {
        return; // Root can read everything.
    }
    let session = Session::with(
        &project,
        &["--watch-poll", "--watch-refresh-seconds", NEVER],
    );
    let first = session.reports.recv_timeout(Duration::from_secs(30));
    // The first error starts one more cycle.
    let mut reports = 0;
    while session.reports.recv_timeout(Duration::from_secs(4)).is_ok() {
        reports += 1;
        assert!(reports < 3, "the session keeps reporting");
    }
    allow(0o755);
    first.unwrap();
}

#[test]
fn an_idle_refresh_finds_a_new_definition() {
    let project = references("omnicaliber/references-exist", "ADR-0001\n", &[]);
    let session = Session::start(&project, "1");
    session.matches_fresh_run(1);
    project.write("adr/0001-first.md", "# First\n");
    session.matches_fresh_run(0);
}

#[test]
fn stale_adr_reference_follows_the_records() {
    let files = [
        ("adr/0001-first.md", "# First\n"),
        ("adr/0002-second.md", "# Second\n"),
    ];
    let project = references("omnicaliber/stale-adr-reference", "ADR-0001\n", &files);
    let session = Session::start(&project, NEVER);
    session.matches_fresh_run(0);
    project.write(
        "adr/0001-first.md",
        "---\nsuperseded_by: \"0002\"\n---\n\n# First\n",
    );
    session.matches_fresh_run(1);
    project.remove("adr/0002-second.md");
    session.matches_fresh_run(2);
}

#[test]
fn sync_follows_linked_files() {
    let config = json!({"rules": {"omnicaliber/sync": {}}});
    let files = [
        ("a.py", "# omnicaliber-sync: lib/b.py#LIMIT\nLIMIT = 5\n"),
        ("lib/b.py", "LIMIT = 5\n"),
    ];
    let project = Project::new(&config, "a.py", &files);
    let session = Session::start(&project, NEVER);
    session.matches_fresh_run(0);
    project.write("lib/b.py", "LIMIT = 6\n");
    session.matches_fresh_run(1);
    project.remove("lib/b.py");
    session.matches_fresh_run(1);
    project.write("lib/b.py", "LIMIT = 5\n");
    session.matches_fresh_run(0);
}

#[cfg(unix)]
#[test]
fn sync_follows_the_symlinks_in_a_link() {
    let config = json!({"rules": {"omnicaliber/sync": {}}});
    let files = [
        (
            "a.py",
            "# omnicaliber-sync: current/b.py#LIMIT\nLIMIT = 5\n",
        ),
        ("one/b.py", "LIMIT = 5\n"),
        ("two/b.py", "LIMIT = 6\n"),
    ];
    let project = Project::new(&config, "a.py", &files);
    // Leaves the checkout and comes back to another symlink.
    let name = project.root.path().file_name().unwrap().to_str().unwrap();
    relink(&project, "entry", &format!("../{name}/current"));
    project.write("a.py", "# omnicaliber-sync: entry/b.py#LIMIT\nLIMIT = 5\n");
    relink(&project, "current", "one");
    let session = Session::start(&project, NEVER);
    session.matches_fresh_run(0);
    relink(&project, "current", "two");
    session.matches_fresh_run(1);
    relink(&project, "current", "three");
    session.matches_fresh_run(1);
    project.write("three/b.py", "LIMIT = 5\n");
    session.matches_fresh_run(0);
}

/// No model answers, so each run is incomplete, but for a reason that depends on
/// the linked file.
#[test]
fn sync_consistency_follows_linked_files() {
    let config = json!({
        "rules": {"omnicaliber/sync-consistency": {}},
        "decisions": {
            "provider": "system-one",
            "endpoint": "http://127.0.0.1:1/v1/systemone",
            "model": "tev1:4b",
            "max_retries": 0,
        },
    });
    let events = "# omnicaliber-sync-begin: /docs/events.md#event-list\nEVENTS = [\"a\"]\n# omnicaliber-sync-end\n";
    let docs = "<!-- omnicaliber-label: event-list -->\n- `a`\n<!-- omnicaliber-label-end -->\n";
    let files = [("events.py", events), ("docs/events.md", docs)];
    let project = Project::new(&config, "events.py", &files);
    let session = Session::start(&project, NEVER);
    session.matches_fresh_run(2);
    let before = project.fresh();
    project.write("docs/events.md", "No label.\n");
    assert_ne!(project.fresh(), before);
    session.matches_fresh_run(project.fresh().0.unwrap());
}

#[test]
fn watch_reports_verbose_skips_once() {
    let rule = "omnicaliber/heading-increment";
    let project = Project::new(
        &json!({"rules": {rule: {"severity": "warning"}}}),
        "data",
        &[
            ("data/a.json", "{}"),
            ("data/b.md", "# Title\n\n### Jump\n"),
        ],
    );
    for (flags, warning, verbose) in [
        (&[][..], true, false),
        (&["--min-severity", "warning"], true, false),
        (&["--min-severity", "error"], false, false),
        (&["--quiet"], false, false),
        (&["--verbose"], true, true),
        (&["--quiet", "--verbose"], false, true),
    ] {
        let session = Session::with(&project, flags);
        let cycle = || {
            let deadline = Instant::now() + Duration::from_secs(15);
            let mut details = Vec::new();
            loop {
                let line = session
                    .errors
                    .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                    .unwrap();
                if line == "omnicaliber: no findings" {
                    break;
                }
                details.push(line);
            }
            let report = session
                .reports
                .recv_timeout(Duration::from_secs(15))
                .unwrap();
            let files = report["artifacts"].as_array().unwrap();
            assert!(
                files.iter().any(|f| f["skipped"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|skip| skip["rule"] == rule)),
                "{report}"
            );
            assert_eq!(
                files.iter().any(|f| f["findings"][0]["rule_id"] == rule),
                warning,
                "{report}"
            );
            assert!(
                !details.iter().any(|line| line.contains("don't apply")),
                "{details:?}"
            );
            details.iter().any(|line| line.contains(rule))
        };
        assert_eq!(cycle(), verbose, "{flags:?}");
        if verbose {
            project.write("data/a.json", if warning { "[]" } else { "{}" });
            assert!(!cycle());
        }
    }
}
