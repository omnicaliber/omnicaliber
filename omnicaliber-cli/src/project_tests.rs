//! Check each fixture with the project policy before comparing selected results.
use super::{
    Arguments, Cancellation, PreparedRun, ReadLog, Run, RunInput, RunReport, RunSettings, Texts,
    errors_with_worker_hint, inputs, model_services, network, prepare_run, project_inputs,
    read_account, read_config, sandbox, write_accounting,
};
use clap::Parser;
use omnicaliber_core::{
    Severity,
    execution::harness::{
        ExpectedStop, RuleScope, SuiteWorkers, reuse_workers, rule_scope, validate_fixture,
        validate_path,
    },
};
use omnicaliber_core::{execution::run_results::Completion, reporting::escape_line};
use serde::Deserialize;
use std::path::Path;
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::PathBuf,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Suite {
    config: PathBuf,
    #[serde(default, deserialize_with = "reuse_workers")]
    reuse_workers: BTreeSet<String>,
    cases: Vec<Case>,
}

pub(super) struct Policy<'a> {
    root: PathBuf,
    pub(super) workers: SuiteWorkers<'a>,
    pub(super) providers: model_services::Providers,
}

impl<'a> Policy<'a> {
    fn load(args: &Arguments, ids: &'a BTreeSet<String>) -> Result<Self, String> {
        let (config, root) = read_config(args)?;
        let (host, providers) = super::compile_policy(config, &root)?;
        Ok(Self {
            root,
            workers: SuiteWorkers::new(host, ids)?,
            providers,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    name: String,
    path: PathBuf,
    #[serde(default, deserialize_with = "present")]
    text: Option<String>,
    #[serde(default, deserialize_with = "present")]
    fixture: Option<PathBuf>,
    #[serde(default)]
    expect: Vec<Expectation>,
    #[serde(default, deserialize_with = "present")]
    stop: Option<ExpectedStop>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Expectation {
    rule: String,
    #[serde(default, deserialize_with = "present")]
    lines: Option<Vec<usize>>,
    #[serde(default, deserialize_with = "present")]
    findings: Option<Vec<Level>>,
    #[serde(default, deserialize_with = "present")]
    disabled: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    out_of_scope: Option<bool>,
}

#[derive(Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
struct Level {
    line: usize,
    severity: Severity,
}

fn present<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

fn levels(items: &[Level]) -> String {
    items
        .iter()
        .map(|f| format!("line {} {}", f.line, f.severity))
        .collect::<Vec<_>>()
        .join(", ")
}

type Scopes = HashMap<String, Result<RuleScope, String>>;

impl Case {
    fn validate(&mut self) -> Result<(), String> {
        validate_path(&self.path)?;
        validate_fixture(self.text.as_deref(), self.fixture.as_deref())?;
        if self.expect.is_empty() && self.stop.is_none() {
            return Err("expected at least one assertion".into());
        }
        if let Some(stop) = &self.stop {
            stop.validate()?;
        }
        let mut rules = HashSet::new();
        for assertion in &mut self.expect {
            if assertion.rule.trim().is_empty() || !rules.insert(&assertion.rule) {
                return Err("each assertion needs a distinct rule".into());
            }
            let same_rule = self.stop.as_ref().is_some_and(|s| s.rule == assertion.rule);
            match (
                &mut assertion.lines,
                &mut assertion.findings,
                assertion.disabled,
                assertion.out_of_scope,
            ) {
                (Some(lines), None, None, None) => {
                    if lines.contains(&0) {
                        return Err("line numbers start at 1".into());
                    }
                    if lines.is_empty() && same_rule {
                        return Err("a stopped rule cannot assert clean lines".into());
                    }
                    lines.sort_unstable();
                }
                (None, Some(items), None, None) => {
                    if items.is_empty() {
                        return Err(
                            r#"findings cannot be empty. For a clean case use "lines": []"#.into(),
                        );
                    }
                    if items.iter().any(|item| item.line == 0) {
                        return Err("line numbers start at 1".into());
                    }
                    items.sort_unstable();
                }
                (None, None, Some(true), None) | (None, None, None, Some(true)) => {
                    if same_rule {
                        return Err("a stopped rule cannot be disabled or out of scope".into());
                    }
                }
                _ => {
                    return Err(
                        "use exactly one of lines, findings, disabled: true or out_of_scope: true"
                            .into(),
                    );
                }
            }
        }
        Ok(())
    }

    fn source(&self, suite: &Path) -> Result<std::borrow::Cow<'_, str>, String> {
        if let Some(text) = &self.text {
            return Ok(text.into());
        }
        let path = suite.with_file_name(self.fixture.as_ref().ok_or("missing fixture")?);
        std::fs::read_to_string(&path)
            .map(Into::into)
            .map_err(|error| format!("{}: {error}", path.display()))
    }

    async fn check(
        &self,
        source: &str,
        args: &Arguments,
        policy: &Policy<'_>,
        cancel: Cancellation,
        account: Option<&omnicaliber_core::accounting::Account>,
        cache: &model_services::SharedCache,
    ) -> Result<(RunReport, Scopes), String> {
        let root = &policy.root;
        let input = RunInput::file(root, &self.path);
        if !inputs::is_text(None, &input) {
            return Err("expected a text fixture".into());
        }
        let texts = Texts::new([(root.join(&self.path), source.as_bytes())]);
        let PreparedRun { plan, models } =
            prepare_run(args, &[input], None, account, cache, Some((&texts, policy))).await?;
        let mut scopes = Scopes::new();
        for assertion in &self.expect {
            if assertion.disabled.is_some() || assertion.out_of_scope.is_some() {
                scopes.insert(
                    assertion.rule.clone(),
                    rule_scope(plan.host(), &root.join(&self.path), &assertion.rule),
                );
            }
        }
        let settings = RunSettings {
            project_inputs: project_inputs(args, plan.host().configuration()),
            base: root.clone(),
            linked_base: None,
            linked_format: None,
            texts,
            reads: ReadLog::default(),
            planning: false,
            reuse: None,
            baseline: None,
            cancel,
        };
        let run = Run::new(plan, models.into_services(network(args)?), settings)?;
        let mut outcome = run.check(|_, _| Ok(())).await?;
        outcome.skips.record(&mut outcome.report);
        Ok((outcome.report, scopes))
    }

    fn compare(&self, source: &str, report: &RunReport, scopes: &Scopes) -> Vec<String> {
        let mut errors = Vec::new();
        let path = self.path.to_string_lossy();
        for assertion in &self.expect {
            let rule = &assertion.rule;
            let mut findings = Vec::new();
            let mut checked = false;
            let mut reason = "disabled or not selected";
            for file in report
                .artifacts()
                .iter()
                .filter(|file| file.path().as_str() == path)
            {
                for finding in file
                    .findings()
                    .iter()
                    .filter(|f| f.rule_id.as_str() == rule)
                {
                    findings.push(finding);
                }
                if let Some(skip) = file.skipped().iter().find(|skip| &skip.rule == rule) {
                    reason = &skip.reason;
                }
                if let Some(id) = file.completed().iter().find(|id| id.as_str() == rule) {
                    if let Some(empty) = file.empty_targets(id) {
                        reason = empty;
                    } else if !rule.starts_with("omnicaliber/")
                        && file.worker_targets(id).unwrap_or_default() == 0
                    {
                        reason = "worker must report positive targets_examined";
                    } else {
                        checked = true;
                    }
                }
            }
            let mut actual: Vec<_> = findings
                .iter()
                .map(|finding| Level {
                    line: finding.primary().line,
                    severity: finding.severity(),
                })
                .collect();
            actual.sort_unstable();
            let mismatch = |mut summary: String| {
                use std::fmt::Write;
                for finding in &findings {
                    let primary = finding.primary();
                    let _ = write!(
                        summary,
                        "; line {}:{} {}: {}",
                        primary.line,
                        primary.column,
                        finding.severity(),
                        finding.message
                    );
                }
                summary
            };
            if let Some(scope) = scopes.get(rule) {
                let (expected, label) = if assertion.disabled.is_some() {
                    (RuleScope::Disabled, "disabled by configuration")
                } else {
                    (RuleScope::OutOfScope, "out of scope")
                };
                match scope {
                    Err(error) => errors.push(error.clone()),
                    Ok(state) if *state != expected || !actual.is_empty() => {
                        errors.push(mismatch(format!("{rule}: expected {label} for {path}")));
                    }
                    Ok(_) => {}
                }
                continue;
            }
            if let Some(expected) = &assertion.findings {
                if &actual != expected {
                    errors.push(mismatch(format!(
                        "{rule}: expected [{}], actual [{}]",
                        levels(expected),
                        levels(&actual)
                    )));
                }
                continue;
            }
            let actual: Vec<_> = actual.iter().map(|f| f.line).collect();
            if let Some(lines) = &assertion.lines
                && &actual != lines
            {
                errors.push(mismatch(format!(
                    "{rule}: expected lines {lines:?}, actual {actual:?}"
                )));
            } else if actual.is_empty() && source.trim().is_empty() {
                errors.push(format!("{rule}: expected clean, empty fixture"));
            } else if actual.is_empty() && !checked {
                errors.push(format!(
                    "{rule}: expected clean, no confirmed targets ({reason})"
                ));
            }
        }
        errors
    }
}

fn load_suite(path: &Path, selected: Option<&str>) -> Result<Suite, String> {
    let bytes = std::fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut suite: Suite =
        serde_json::from_slice(&bytes).map_err(|error| format!("{}: {error}", path.display()))?;
    if suite.cases.is_empty() {
        return Err(format!("{}: expected at least one case", path.display()));
    }
    let mut names = HashSet::new();
    for (index, case) in suite.cases.iter_mut().enumerate() {
        if escape_line(&case.name) != case.name {
            return Err(format!(
                "{}: cases[{index}]: case names cannot contain line breaks or terminal controls: {:?}",
                path.display(),
                case.name
            ));
        }
        if case.name.trim().is_empty() || !names.insert(case.name.clone()) {
            return Err(format!(
                "{}: cases[{index}]: expected a unique case name, got {:?}",
                path.display(),
                case.name
            ));
        }
        case.validate().map_err(|error| {
            format!(
                "{}: {} ({}): {error}",
                path.display(),
                case.name,
                case.path.display()
            )
        })?;
    }

    if let Some(name) = selected {
        suite.cases.retain(|case| case.name == name);
        if suite.cases.is_empty() {
            return Err(format!(
                "no case named {name:?} in {}. Use --list to see exact names.",
                path.display()
            ));
        }
    }
    Ok(suite)
}

pub(super) async fn run(
    path: &Path,
    budget: Option<PathBuf>,
    selected: Option<&str>,
    list: bool,
) -> Result<u8, String> {
    let suite = load_suite(path, selected)?;
    if list {
        use std::io::Write;
        let mut output = std::io::stdout().lock();
        for case in suite.cases {
            writeln!(output, "{}", case.name).map_err(|e| e.to_string())?;
        }
        return Ok(0);
    }
    execute(path, budget, suite).await
}

async fn execute(path: &Path, budget: Option<PathBuf>, suite: Suite) -> Result<u8, String> {
    let mut args = Arguments::try_parse_from(["check", "--no-env-file", "--", "-"])
        .map_err(|error| error.to_string())?;
    args.config = Some(path.with_file_name(suite.config));
    args.installation = sandbox::resolve(None, None).map_err(|error| format!("{error:#}"))?;
    args.budget = budget;
    let account = read_account(&args)?;
    let cache = model_services::SharedCache::default();
    let policy = Policy::load(&args, &suite.reuse_workers)?;
    let mut status = 0;
    for case in suite.cases {
        let label = escape_line(&format!("{} ({})", case.name, case.path.display()));
        let source = match case.source(path) {
            Ok(source) => source,
            Err(error) => {
                status = 2;
                eprintln!("FAIL {label}: {}", escape_line(&error));
                policy.workers.finish_case(false, &Cancellation::default());
                continue;
            }
        };
        let cancel = Cancellation::default();
        let result = case
            .check(
                &source,
                &args,
                &policy,
                cancel.clone(),
                account.as_ref(),
                &cache,
            )
            .await;
        let complete = result
            .as_ref()
            .is_ok_and(|(report, _)| report.completion() == Completion::Complete);
        let errors = match result {
            Ok((report, scopes)) => {
                if scopes.values().any(Result::is_err) {
                    status = 2;
                }
                let mut errors = case.compare(&source, &report, &scopes);
                let matched = case
                    .stop
                    .as_ref()
                    .is_some_and(|s| s.matches(&report, Some(&case.path)));
                if report.completion() != Completion::Complete {
                    let details = errors_with_worker_hint(&report, true).join("; ");
                    let outcome = if matched {
                        "EXPECTED STOP"
                    } else {
                        "INCOMPLETE"
                    };
                    eprintln!("{outcome} {label}: {}", escape_line(&details));
                    if !matched {
                        status = 2;
                        errors.push("unexpected incomplete check".into());
                    }
                }
                if !matched && let Some(stop) = &case.stop {
                    errors.push(stop.mismatch(&report));
                }
                errors
            }
            Err(error) => {
                status = 2;
                vec![error]
            }
        };
        policy
            .workers
            .finish_case(complete && errors.is_empty(), &cancel);
        if errors.is_empty() {
            println!("PASS {label}");
        } else {
            status = status.max(1);
            for error in errors {
                eprintln!("FAIL {label}: {}", escape_line(&error));
            }
        }
    }
    write_accounting(
        &args,
        account.as_ref(),
        &cache,
        super::AccountingOutput::SessionLedger,
        None,
    )
    .await?;
    Ok(status)
}

#[tokio::test]
async fn cancellation_retires_idle_workers_before_the_next_policy_case() -> Result<(), String> {
    use serde_json::json;
    use std::fs;
    use std::time::Duration;

    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let root = dir.path();
    let worker =
        crate::test_common::worker("sample", "result = {'findings': [], 'targets_examined': 1}");
    fs::write(root.join("worker.py"), format!(
        "from pathlib import Path\nevents = Path(__file__).with_name('events')\nevents.open('a').write('start\\n')\n{worker}\nevents.open('a').write('closed\\n')\n"
    )).map_err(|e| e.to_string())?;
    fs::write(
        root.join("plugin.json"),
        json!({
            "protocol":2,"version":"1.0.0","id":"sample","command":["python3","./worker.py"],
            "rules":{"check":{"requires":["prose"],"options_schema":{"type":"object"}}}
        })
        .to_string(),
    )
    .map_err(|e| e.to_string())?;
    let mut args = Arguments::try_parse_from(["check", "--no-env-file", "--", "-"])
        .map_err(|e| e.to_string())?;
    args.config = Some(crate::test_common::config_file(
        root,
        None,
        &json!({
            "plugins":[{"manifest":"plugin.json","version":"1.0.0"}],"rules":{"sample/check":{}}
        }),
    ));
    let ids = BTreeSet::from(["sample".into()]);
    let case: Case = serde_json::from_value(json!({
        "name":"clean","path":"a.md","text":"good","expect":[{"rule":"sample/check","lines":[]}]
    }))
    .map_err(|e| e.to_string())?;
    let cache = model_services::SharedCache::default();
    for _ in 0..2 {
        let policy = Policy::load(&args, &ids)?;
        for interrupted in [true, false] {
            let cancel = Cancellation::default();
            let (report, scopes) = tokio::time::timeout(
                Duration::from_secs(15),
                Box::pin(case.check("good", &args, &policy, cancel.clone(), None, &cache)),
            )
            .await
            .map_err(|_| "policy case timed out")??;
            assert_eq!(report.completion(), Completion::Complete);
            assert_eq!(case.compare("good", &report, &scopes), Vec::<String>::new());
            // Cancellation can arrive after the last reply but before the case ends.
            if interrupted {
                cancel.cancel();
            }
            policy.workers.finish_case(true, &cancel);
        }
    }
    assert_eq!(
        fs::read_to_string(root.join("events")).map_err(|e| e.to_string())?,
        "start\nclosed\n".repeat(4)
    );
    Ok(())
}
