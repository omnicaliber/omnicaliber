//! A plan and a run over several inputs (ADR 0065).
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;
use omnicaliber_core::{
    execution::{
        fix::Tier,
        run::{
            self, FixHost, FixedFile, PlanRequest, Reject, Run, RunPlan, RunServices, RunSettings,
            read_log::ReadLog,
        },
        run_input::RunInput,
    },
    finding_management::baseline::Baseline,
    plugins::{Cancellation, Host, Requested},
    rule_services::{RuleService, RuleServices},
    texts::Texts,
};
use std::{fs, path::Path};

fn host(root: &Path, rules: &serde_json::Value) -> Host {
    let config = root.join("omnicaliber.json");
    let settings = common::only(serde_json::json!({ "rules": rules }));
    fs::write(&config, settings.to_string()).unwrap();
    Host::load(common::registry(), &config).unwrap()
}

fn settings(root: &Path) -> RunSettings {
    RunSettings {
        base: root.to_path_buf(),
        project_inputs: None,
        linked_base: None,
        linked_format: None,
        texts: Texts::default(),
        reads: ReadLog::default(),
        planning: false,
        reuse: None,
        baseline: None,
        cancel: Cancellation::default(),
    }
}

fn request(inputs: Vec<RunInput>, arguments: &[Requested]) -> PlanRequest<'_> {
    PlanRequest {
        inputs,
        arguments: Some(arguments),
        selected: &[],
        offered: RuleServices::of(&RuleService::ALL),
        shows_skips: true,
        reject: Reject::Plan,
    }
}

fn inputs(root: &Path, files: &[&str]) -> Vec<RunInput> {
    let files = files.iter().map(Path::new);
    files.map(|file| RunInput::file(root, file)).collect()
}

fn plan(root: &Path, rules: &serde_json::Value, files: &[&str]) -> RunPlan {
    let inputs = inputs(root, files);
    let arguments = run::named(&inputs);
    RunPlan::new(host(root, rules), request(inputs, &arguments)).unwrap()
}

#[tokio::test]
async fn each_file_reaches_the_host_in_input_order() {
    let dir = tempfile::tempdir().unwrap();
    let files = ["b.md", "a.md", "c.md"];
    for file in files {
        fs::write(dir.path().join(file), "One \u{2014} two.\n").unwrap();
    }
    let rules = serde_json::json!({ "omnicaliber/no-em-dash": {} });
    let plan = plan(dir.path(), &rules, &files);
    let run = Run::new(plan, RunServices::default(), settings(dir.path())).unwrap();
    let mut seen = Vec::new();
    let outcome = run
        .check(|input, _| {
            seen.extend(input.map(|input| input.key().to_owned()));
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(seen, files);
    let findings = outcome
        .report
        .artifacts()
        .iter()
        .map(|a| a.findings().len());
    assert_eq!(findings.collect::<Vec<_>>(), [1, 1, 1]);
}

#[tokio::test]
async fn a_rule_that_calls_a_model_needs_one() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.md"), "Text.\n").unwrap();
    let rules = serde_json::json!({ "omnicaliber/fact-check": {} });
    let plan = plan(dir.path(), &rules, &["a.md"]);
    let error = Run::new(plan, RunServices::default(), settings(dir.path()))
        .err()
        .unwrap();
    assert_eq!(
        error,
        "omnicaliber/fact-check: no decision model is connected"
    );
}

#[tokio::test]
async fn a_cancelled_run_fails_every_file() {
    let dir = tempfile::tempdir().unwrap();
    for file in ["a.md", "b.md"] {
        fs::write(dir.path().join(file), "Text.\n").unwrap();
    }
    let rules = serde_json::json!({ "omnicaliber/no-em-dash": {} });
    let plan = plan(dir.path(), &rules, &["a.md", "b.md"]);
    let settings = settings(dir.path());
    settings.cancel.cancel();
    let run = Run::new(plan, RunServices::default(), settings).unwrap();
    let outcome = run.check(|_, _| Ok(())).await.unwrap();
    let artifacts = outcome.report.artifacts();
    assert_eq!(artifacts.len(), 2);
    for artifact in artifacts {
        assert_eq!(artifact.failures()[0].message, "cancelled");
    }
}

#[tokio::test]
async fn a_failure_that_the_host_adds_reaches_the_outcome() {
    use omnicaliber_core::execution::run_results::{Failure, FailureSubject};
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.md"), "One \u{2014} two.\n").unwrap();
    let rules = serde_json::json!({ "omnicaliber/no-em-dash": {} });
    let plan = plan(dir.path(), &rules, &["a.md"]);
    let run = Run::new(plan, RunServices::default(), settings(dir.path())).unwrap();
    let outcome = run
        .check(|_, report| {
            report.fail(Failure::stage(FailureSubject::Output, "no space left"));
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(outcome.report.exit_code(), 2);
    assert_eq!(outcome.report.artifacts()[0].findings().len(), 1);
}

#[tokio::test]
async fn an_error_from_the_host_ends_the_run() {
    let dir = tempfile::tempdir().unwrap();
    for file in ["a.md", "b.md"] {
        fs::write(dir.path().join(file), "Text.\n").unwrap();
    }
    let rules = serde_json::json!({ "omnicaliber/no-em-dash": {} });
    let plan = plan(dir.path(), &rules, &["a.md", "b.md"]);
    let run = Run::new(plan, RunServices::default(), settings(dir.path())).unwrap();
    let mut seen = 0;
    let result = run.check(|_, _| {
        seen += 1;
        Err("broken pipe".into())
    });
    assert_eq!(result.await.err().unwrap(), "broken pipe");
    assert_eq!(seen, 1);
}

#[tokio::test]
async fn a_baseline_accepts_what_an_earlier_run_found() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.md"), "One \u{2014} two.\n").unwrap();
    let rules = serde_json::json!({ "omnicaliber/no-em-dash": {} });
    let check = async |baseline| {
        let plan = plan(dir.path(), &rules, &["a.md"]);
        let settings = RunSettings {
            baseline,
            ..settings(dir.path())
        };
        let run = Run::new(plan, RunServices::default(), settings).unwrap();
        run.check(|_, _| Ok(())).await.unwrap().report
    };
    let first = check(None).await;
    assert!(!first.artifacts()[0].findings()[0].accepted());
    let second = check(Some(Baseline::from_report(&first).unwrap())).await;
    assert!(second.artifacts()[0].findings()[0].accepted());
}

#[test]
fn a_plan_leaves_out_a_rule_that_needs_a_service_the_host_lacks() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.md"), "Text.\n").unwrap();
    let rules = serde_json::json!({
        "omnicaliber/no-em-dash": {},
        "omnicaliber/references-exist": {},
    });
    let inputs = inputs(dir.path(), &["a.md"]);
    let arguments = run::named(&inputs);
    let plan = RunPlan::new(
        host(dir.path(), &rules),
        PlanRequest {
            offered: RuleServices::of(&[RuleService::DecisionModel]),
            ..request(inputs, &arguments)
        },
    )
    .unwrap();
    let rules: Vec<_> = plan.selections().flat_map(|rules| &rules.builtin).collect();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].id(), "omnicaliber/no-em-dash");
    let summary = plan.skips().summary().join("\n");
    assert!(
        summary.contains("omnicaliber/references-exist: this run offers no project files"),
        "{summary}"
    );
}

#[test]
fn an_unknown_named_format_rejects_the_plan() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.md"), "Text.\n").unwrap();
    let rules = serde_json::json!({ "omnicaliber/no-em-dash": {} });
    let inputs = inputs(dir.path(), &["a.md"]);
    let arguments = run::named(&inputs);
    let host = host(dir.path(), &rules).with_format(Some("mystery"));
    let error = RunPlan::new(host, request(inputs, &arguments))
        .err()
        .unwrap();
    assert!(
        error.starts_with("a.md: unknown format \"mystery\""),
        "{error}"
    );
}

#[tokio::test]
async fn malformed_input_fails_unless_every_rule_that_reads_it_was_skipped() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.mdx"), "{").unwrap();
    let skipped = serde_json::json!({ "omnicaliber/html-placeholder-link": {} });
    // This run offers no model, so the second rule is left out, not skipped.
    let unoffered = serde_json::json!({
        "omnicaliber/html-placeholder-link": {},
        "omnicaliber/fact-check": {},
    });
    for (rules, failures) in [(skipped, 0), (unoffered, 1)] {
        let inputs = inputs(dir.path(), &["a.mdx"]);
        let arguments = run::named(&inputs);
        let mut request = request(inputs, &arguments);
        request.offered = RuleServices::NONE;
        let plan = RunPlan::new(host(dir.path(), &rules), request).unwrap();
        let run = Run::new(plan, RunServices::default(), settings(dir.path())).unwrap();
        let report = run.check(|_, _| Ok(())).await.unwrap().report;
        assert_eq!(report.artifacts()[0].failures().len(), failures, "{rules}");
    }
}
/// Writes the fixes of a run to disk, or fails to.
#[derive(Default)]
struct Fixes {
    write: bool,
    /// Change this file instead of writing it, and fail.
    changed_by_another: Option<&'static str>,
    texts: Vec<(String, String)>,
    /// Refuse to fix this file.
    refuses: Option<&'static str>,
    /// Cancel the run once a file is fixed.
    interrupt: Option<Cancellation>,
    /// Replace this file once another is fixed.
    breaks: Option<std::path::PathBuf>,
}

impl FixHost for Fixes {
    fn before_read(&mut self, input: &RunInput) -> Result<(), String> {
        if self.refuses == Some(input.key()) {
            return Err("refused".into());
        }
        Ok(())
    }

    fn fixed(&mut self, input: &RunInput, file: FixedFile) -> Result<(), String> {
        let path = input.path().unwrap();
        if self.changed_by_another == Some(input.key()) {
            fs::write(path, "# Changed by another program\n").unwrap();
            return Err("the file changed".into());
        }
        if self.write {
            fs::write(path, &file.fixed).unwrap();
        }
        self.texts.push((input.key().into(), file.fixed));
        if let Some(cancel) = &self.interrupt {
            cancel.cancel();
        }
        if let Some(path) = &self.breaks {
            fs::write(path, "{").unwrap();
        }
        Ok(())
    }

    fn writes(&self) -> bool {
        self.write
    }
}

/// `guide.md`, whose heading a fix renames, and `index.md`, which links its old and new
/// anchors.
fn renamed_heading(root: &Path) -> serde_json::Value {
    fs::create_dir(root.join("docs")).unwrap();
    fs::write(root.join("docs/guide.md"), "# How to utilize it\n").unwrap();
    fs::write(
        root.join("docs/index.md"),
        "[old](guide.md#how-to-utilize-it)\n\n[new](guide.md#how-to-use-it)\n",
    )
    .unwrap();
    let projects = serde_json::json!({
        "projects": [
            {"name": "docs", "root": "docs", "revision": "test", "heading_anchors": "gfm"},
        ],
    });
    fs::write(root.join("references.json"), projects.to_string()).unwrap();
    serde_json::json!({
        "omnicaliber/preferred-terms": {"options": {"terms": {"utilize": "use"}}},
        "omnicaliber/references-exist": {},
    })
}

/// Fix both files of [`renamed_heading`], and return each message of the report by file.
async fn fix_heading(root: &Path, files: &[&str], host: &mut Fixes) -> Vec<(String, String)> {
    let rules = renamed_heading(root);
    let settings = RunSettings {
        project_inputs: Some(root.join("references.json")),
        ..settings(root)
    };
    let run = Run::new(plan(root, &rules, files), RunServices::default(), settings).unwrap();
    let outcome = run.fix(Tier::Unsafe, host, |_, _| Ok(())).await.unwrap();
    let mut messages = Vec::new();
    for artifact in outcome.report.artifacts() {
        let name = artifact.path().clone();
        let findings = artifact.findings().iter().map(|f| f.message.clone());
        let failures = artifact.failures().iter().map(|f| f.message.clone());
        messages.extend(findings.chain(failures).map(|text| (name.clone(), text)));
    }
    messages
}

#[tokio::test]
async fn a_check_sees_the_fixes_of_every_file() {
    for files in [
        ["docs/guide.md", "docs/index.md"],
        ["docs/index.md", "docs/guide.md"],
    ] {
        for write in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let mut host = Fixes {
                write,
                ..Fixes::default()
            };
            let messages = fix_heading(dir.path(), &files, &mut host).await;
            assert_eq!(messages.len(), 1, "{files:?}, write={write}: {messages:?}");
            assert_eq!(messages[0].0, "docs/index.md");
            assert!(messages[0].1.contains("how-to-utilize-it"), "{messages:?}");
            let guide = fs::read_to_string(dir.path().join("docs/guide.md")).unwrap();
            assert_eq!(guide.contains("utilize"), !write);
            assert_eq!(host.texts.len(), 2);
        }
    }
}

#[tokio::test]
async fn a_file_that_the_host_could_not_fix_is_read_from_disk_again() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = Fixes {
        write: true,
        changed_by_another: Some("docs/guide.md"),
        ..Fixes::default()
    };
    let files = ["docs/guide.md", "docs/index.md"];
    let messages = fix_heading(dir.path(), &files, &mut host).await;
    // The new text has neither heading, and no term to replace.
    assert_eq!(messages.len(), 3, "{messages:?}");
    assert_eq!(
        messages[0],
        ("docs/guide.md".into(), "the file changed".into())
    );
    assert!(messages[1].1.contains("how-to-utilize-it"), "{messages:?}");
    assert!(messages[2].1.contains("how-to-use-it"), "{messages:?}");
}

#[tokio::test]
async fn project_inputs_that_a_fix_breaks_fail_beside_the_other_results() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = Fixes {
        write: true,
        breaks: Some(dir.path().join("references.json")),
        ..Fixes::default()
    };
    let files = ["docs/guide.md", "docs/index.md"];
    let messages = fix_heading(dir.path(), &files, &mut host).await;
    assert_eq!(host.texts.len(), 2);
    // Each rule that needed them gives the reason.
    for (path, message) in &messages {
        assert!(message.contains("EOF while parsing"), "{path}: {message}");
    }
    let broken: Vec<_> = messages
        .iter()
        .filter(|(path, _)| path == "references.json")
        .collect();
    assert_eq!(broken.len(), 1, "{messages:?}");
    assert!(broken[0].1.contains("EOF while parsing"), "{messages:?}");
    for file in files {
        let of_file = |(path, _): &&(String, String)| path == file;
        assert!(
            messages.iter().any(|message| of_file(&message)),
            "{messages:?}"
        );
    }
}

#[cfg(unix)]
#[tokio::test]
async fn each_name_of_one_file_is_checked_with_its_own_fixes() {
    for files in [["a.md", "link.md"], ["link.md", "a.md"]] {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.md"), "We utilize it.\n").unwrap();
        std::os::unix::fs::symlink("a.md", dir.path().join("link.md")).unwrap();
        let config = common::only(serde_json::json!({
            "rules": {"omnicaliber/preferred-terms": {"options": {"terms": {"utilize": "use"}}}},
            "overrides": [{"files": ["link.md"], "rules": {
                "omnicaliber/preferred-terms": {"options": {"terms": {"use": "utilize"}}},
            }}],
        }));
        let path = dir.path().join("omnicaliber.json");
        fs::write(&path, config.to_string()).unwrap();
        let inputs = inputs(dir.path(), &files);
        let arguments = run::named(&inputs);
        let host = Host::load(common::registry(), &path).unwrap();
        let plan = RunPlan::new(host, request(inputs, &arguments)).unwrap();
        let run = Run::new(plan, RunServices::default(), settings(dir.path())).unwrap();
        let mut host = Fixes::default();
        let outcome = run
            .fix(Tier::Unsafe, &mut host, |_, _| Ok(()))
            .await
            .unwrap();
        let utilize = |name: &str| {
            let text = host.texts.iter().find(|(path, _)| path == name);
            text.unwrap().1.contains("utilize")
        };
        assert!(!utilize("a.md") && utilize("link.md"), "{:?}", host.texts);
        for artifact in outcome.report.artifacts() {
            assert_eq!(artifact.findings().len(), 0, "{files:?}: {artifact:?}");
        }
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_name_that_could_not_be_fixed_is_checked_as_it_was() {
    for files in [["a.md", "link.md"], ["link.md", "a.md"]] {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.md"), "We utilize it.\n").unwrap();
        std::os::unix::fs::symlink("a.md", dir.path().join("link.md")).unwrap();
        let rules = serde_json::json!({
            "omnicaliber/preferred-terms": {"options": {"terms": {"utilize": "use"}}},
        });
        let plan = plan(dir.path(), &rules, &files);
        let run = Run::new(plan, RunServices::default(), settings(dir.path())).unwrap();
        let mut host = Fixes {
            refuses: Some("link.md"),
            ..Fixes::default()
        };
        let outcome = run
            .fix(Tier::Unsafe, &mut host, |_, _| Ok(()))
            .await
            .unwrap();
        for artifact in outcome.report.artifacts() {
            let refused = usize::from(artifact.path() == "link.md");
            assert_eq!(
                artifact.findings().len(),
                refused,
                "{files:?}: {artifact:?}"
            );
            assert_eq!(
                artifact.failures().len(),
                refused,
                "{files:?}: {artifact:?}"
            );
        }
    }
}

#[tokio::test]
async fn an_interrupt_between_files_keeps_the_fix_and_checks_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let rules = renamed_heading(dir.path());
    let settings = settings(dir.path());
    let mut host = Fixes {
        write: true,
        interrupt: Some(settings.cancel.clone()),
        ..Fixes::default()
    };
    let plan = plan(dir.path(), &rules, &["docs/guide.md", "docs/index.md"]);
    let run = Run::new(plan, RunServices::default(), settings).unwrap();
    let outcome = run
        .fix(Tier::Unsafe, &mut host, |_, _| Ok(()))
        .await
        .unwrap();
    assert_eq!(host.texts.len(), 1);
    let guide = fs::read_to_string(dir.path().join("docs/guide.md")).unwrap();
    assert_eq!(guide, "# How to use it\n");
    let artifacts = outcome.report.artifacts();
    assert_eq!(artifacts.len(), 2);
    for artifact in artifacts {
        assert_eq!(artifact.failures().len(), 1, "{artifact:?}");
        assert_eq!(artifact.failures()[0].message, "cancelled");
    }
}

#[tokio::test]
async fn a_cancelled_run_fixes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let rules = renamed_heading(dir.path());
    let settings = settings(dir.path());
    settings.cancel.cancel();
    let plan = plan(dir.path(), &rules, &["docs/guide.md"]);
    let run = Run::new(plan, RunServices::default(), settings).unwrap();
    let mut host = Fixes::default();
    let outcome = run.fix(Tier::Safe, &mut host, |_, _| Ok(())).await.unwrap();
    assert_eq!(host.texts, []);
    let failures = outcome.report.artifacts()[0].failures();
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].message, "cancelled");
}

#[tokio::test]
async fn a_run_reads_supplied_text_for_a_path_without_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let rules = serde_json::json!({ "omnicaliber/no-em-dash": {} });
    let settings = RunSettings {
        texts: Texts::new([(dir.path().join("new.md"), "One \u{2014} two.\n")]),
        ..settings(dir.path())
    };
    let plan = plan(dir.path(), &rules, &["new.md"]);
    let run = Run::new(plan, RunServices::default(), settings).unwrap();
    let outcome = run.check(|_, _| Ok(())).await.unwrap();
    assert_eq!(outcome.report.artifacts()[0].findings().len(), 1);
    assert!(outcome.report.artifacts()[0].failures().is_empty());
}

#[tokio::test]
async fn a_host_that_proposes_fixes_fails_only_the_invalid_input() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.md"), "Text.\n").unwrap();
    fs::write(dir.path().join("b.pdf"), "%PDF-1.4\n").unwrap();
    let rules = serde_json::json!({ "omnicaliber/no-em-dash": {} });
    let inputs = inputs(dir.path(), &["b.pdf", "a.md"]);
    let arguments = run::named(&inputs);
    let request = PlanRequest {
        shows_skips: true,
        reject: Reject::Input,
        ..request(inputs, &arguments)
    };
    let plan = RunPlan::new(host(dir.path(), &rules), request).unwrap();
    let run = Run::new(plan, RunServices::default(), settings(dir.path())).unwrap();
    let mut host = Fixes::default();
    let outcome = run.fix(Tier::Safe, &mut host, |_, _| Ok(())).await.unwrap();
    assert_eq!(host.texts, [("a.md".into(), "Text.\n".into())]);
    let failures = outcome.report.artifacts()[0].failures();
    assert_eq!(
        failures[0].message,
        "image, PDF, and DOCX inputs have no editable text source"
    );
    assert!(outcome.report.artifacts()[1].failures().is_empty());
}

/// Without a classifier, a rule whose type only a model could decide is left out and
/// recorded, and a directive that names it isn't called unused.
#[tokio::test]
async fn a_rule_that_only_a_model_could_admit_is_left_out() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let config = serde_json::json!({
        "facets": {"genre": {
            "question": "What kind of document is this?",
            "signals": [{"type": "genre/email@1", "filenames": ["a.md"]}],
        }},
        "rules": {
            "omnicaliber/no-em-dash": {"requires": "genre/email@1"},
            "omnicaliber/suppression-reason": {"enabled": false},
        },
    });
    let path = root.join("omnicaliber.json");
    fs::write(&path, config.to_string()).unwrap();
    let text = "<!-- omnicaliber-disable-next-line omnicaliber/no-em-dash -->\nA day.\n";
    for file in ["a.md", "b.md"] {
        fs::write(root.join(file), text).unwrap();
    }
    let inputs = inputs(root, &["a.md", "b.md"]);
    let arguments = run::named(&inputs);
    let host = Host::load(common::registry(), &path).unwrap();
    let plan = RunPlan::new(host, request(inputs, &arguments)).unwrap();
    let run = Run::new(plan, RunServices::default(), settings(root)).unwrap();
    let outcome = run.check(|_, _| Ok(())).await.unwrap();
    let [signalled, undecided] = outcome.report.artifacts() else {
        panic!("{:?}", outcome.report);
    };
    assert_eq!(signalled.findings().len(), 1, "{signalled:?}");
    assert_eq!(undecided.findings().len(), 0, "{undecided:?}");
    assert!(undecided.failures().is_empty(), "{undecided:?}");
    let skipped = undecided.skipped();
    assert_eq!(skipped.len(), 1, "{skipped:?}");
    assert_eq!(skipped[0].rule, "omnicaliber/no-em-dash");
    assert!(skipped[0].reason.contains("decision model"), "{skipped:?}");
}
