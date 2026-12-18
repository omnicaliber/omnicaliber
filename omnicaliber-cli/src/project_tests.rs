//! Check each fixture with the project policy before comparing selected results.
use super::{
    Arguments, Cancellation, PreparedRun, ReadLog, Run, RunInput, RunReport, RunSettings, Texts,
    inputs, model_services, network, prepare_run, project_inputs, read_account, read_config,
    report_errors, sandbox, write_accounting,
};
use clap::Parser;
use omnicaliber_core::{execution::run_results::Completion, reporting::escape_line};
use serde::Deserialize;
use std::path::{Component, Path};
use std::{collections::HashSet, path::PathBuf};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Suite {
    config: PathBuf,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    name: String,
    path: PathBuf,
    text: String,
    expect: Vec<Expectation>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Expectation {
    rule: String,
    lines: Vec<usize>,
}

impl Case {
    fn validate(&mut self) -> Result<(), String> {
        if self.path.file_name().is_none()
            || self
                .path
                .to_string_lossy()
                .ends_with(std::path::is_separator)
            || !self
                .path
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
        {
            return Err("expected a project-relative file path".into());
        }
        if self.expect.is_empty() {
            return Err("expected at least one assertion".into());
        }
        let mut rules = HashSet::new();
        for assertion in &mut self.expect {
            if assertion.rule.trim().is_empty() || !rules.insert(&assertion.rule) {
                return Err("each assertion needs a distinct rule".into());
            }
            if assertion.lines.contains(&0) {
                return Err("line numbers start at 1".into());
            }
            assertion.lines.sort_unstable();
        }
        Ok(())
    }

    async fn check(
        &self,
        args: &Arguments,
        account: Option<&omnicaliber_core::accounting::Account>,
        cache: &model_services::SharedCache,
    ) -> Result<RunReport, String> {
        let (config, root) = read_config(args)?;
        let input = RunInput::file(&root, &self.path);
        if !inputs::is_text(None, &input) {
            return Err("expected a text fixture".into());
        }
        let texts = Texts::new([(root.join(&self.path), self.text.as_bytes())]);
        let PreparedRun { plan, models } = prepare_run(
            args,
            &[input],
            Some((config, root.clone())),
            account,
            cache,
            Some(&texts),
        )
        .await?;
        let settings = RunSettings {
            project_inputs: project_inputs(args, plan.host().configuration()),
            base: root,
            linked_base: None,
            linked_format: None,
            texts,
            reads: ReadLog::default(),
            planning: false,
            reuse: None,
            baseline: None,
            cancel: Cancellation::default(),
        };
        let run = Run::new(plan, models.into_services(network(args)?), settings)?;
        let mut outcome = run.check(|_, _| Ok(())).await?;
        outcome.skips.record(&mut outcome.report);
        Ok(outcome.report)
    }

    fn compare(&self, report: &RunReport) -> Vec<String> {
        let mut errors = report_errors(report);
        if report.completion() != Completion::Complete && errors.is_empty() {
            errors.push("incomplete check".into());
        }
        let path = self.path.to_string_lossy();
        for assertion in &self.expect {
            let rule = &assertion.rule;
            let mut actual = Vec::new();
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
                    actual.push(finding.primary().line);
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
            actual.sort_unstable();
            if actual != assertion.lines {
                errors.push(format!(
                    "{rule}: expected lines {:?}, actual {actual:?}",
                    assertion.lines
                ));
            } else if actual.is_empty() && self.text.trim().is_empty() {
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

pub(super) async fn run(path: &Path, budget: Option<PathBuf>) -> Result<u8, String> {
    let bytes = std::fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut suite: Suite =
        serde_json::from_slice(&bytes).map_err(|error| format!("{}: {error}", path.display()))?;
    if suite.cases.is_empty() {
        return Err("expected at least one case".into());
    }
    let mut names = HashSet::new();
    for case in &mut suite.cases {
        if case.name.trim().is_empty() || !names.insert(case.name.clone()) {
            return Err(format!(
                "expected a unique case name at {}",
                case.path.display()
            ));
        }
        case.validate()
            .map_err(|error| format!("{} ({}): {error}", case.name, case.path.display()))?;
    }

    let mut args = Arguments::try_parse_from(["check", "--no-env-file", "--", "-"])
        .map_err(|error| error.to_string())?;
    args.config = Some(path.with_file_name(suite.config));
    args.installation = sandbox::resolve(None, None).map_err(|error| format!("{error:#}"))?;
    args.budget = budget;
    let account = read_account(&args)?;
    let cache = model_services::SharedCache::default();
    let mut status = 0;
    for case in suite.cases {
        let label = escape_line(&format!("{} ({})", case.name, case.path.display()));
        let errors = match case.check(&args, account.as_ref(), &cache).await {
            Ok(report) => {
                if report.completion() != Completion::Complete {
                    status = 2;
                }
                case.compare(&report)
            }
            Err(error) => {
                status = 2;
                vec![error]
            }
        };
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
        &std::collections::BTreeMap::new(),
        &[],
        None,
    )
    .await?;
    Ok(status)
}
