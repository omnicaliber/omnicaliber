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
        ExpectedStop, InlineFile, RuleScope, SuiteWorkers, reuse_workers, rule_scope,
        validate_fixture, validate_path,
    },
};
use omnicaliber_core::{execution::run_results::Completion, reporting::escape_line};
use serde::Deserialize;
use std::path::Path;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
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
        let root = root
            .canonicalize()
            .map_err(|e| format!("{}: {e}", root.display()))?;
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
    #[serde(default, deserialize_with = "present")]
    files: Option<Vec<InlineFile>>,
    #[serde(default, deserialize_with = "case_rules")]
    rules: Option<Vec<String>>,
    #[serde(default)]
    expect: Vec<Expectation>,
    #[serde(default, deserialize_with = "case_stops")]
    stop: Vec<ExpectedStop>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Expectation {
    rule: String,
    #[serde(default, deserialize_with = "present")]
    score_threshold: Option<f64>,
    #[serde(default, deserialize_with = "present")]
    lines: Option<Vec<usize>>,
    #[serde(default, deserialize_with = "present")]
    findings: Option<Vec<Level>>,
    #[serde(default, deserialize_with = "present")]
    disabled: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    out_of_scope: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    filtered: Option<bool>,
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

fn case_stops<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<ExpectedStop>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Stops {
        One(ExpectedStop),
        Many(Vec<ExpectedStop>),
    }
    match Stops::deserialize(d)? {
        Stops::One(stop) => Ok(vec![stop]),
        Stops::Many(stops) if stops.is_empty() => Err(serde::de::Error::custom(
            "stop requires at least one assertion",
        )),
        Stops::Many(stops) => Ok(stops),
    }
}

fn case_rules<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Vec<String>>, D::Error> {
    Vec::<String>::deserialize(d).map(Some).map_err(|_| {
        serde::de::Error::custom(
            "expected an array of rule IDs in rules. Omit rules for the full policy",
        )
    })
}

fn levels(items: &[Level]) -> String {
    items
        .iter()
        .map(|f| format!("line {} {}", f.line, f.severity))
        .collect::<Vec<_>>()
        .join(", ")
}

#[derive(Default)]
struct Candidates {
    selected: usize,
    excluded: usize,
    suppressed: usize,
}

#[derive(Default)]
struct Evidence {
    unpriced: BTreeMap<String, usize>,
    skips: Vec<String>,
    scopes: HashMap<String, Result<RuleScope, String>>,
    candidates: HashMap<String, Candidates>,
}

fn with_findings(
    mut summary: String,
    findings: &[&omnicaliber_core::execution::run_results::Diagnostic],
) -> String {
    use std::fmt::Write;
    for finding in findings {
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
}

fn clean_failure(
    rule: &str,
    source: &str,
    checked: bool,
    reason: &str,
    candidates: Option<&Candidates>,
) -> Option<String> {
    if source.trim().is_empty() {
        return Some("empty fixture".into());
    }
    if !checked {
        return Some(format!("no confirmed targets ({reason})"));
    }
    if candidates.is_none()
        && matches!(
            rule,
            "omnicaliber/unslop-decision-model" | "omnicaliber/ubiquitous-language-decision-model"
        )
    {
        return Some("missing sentence selection counts".into());
    }
    let counts = candidates.filter(|counts| counts.selected == 0)?;
    let hint = if counts.excluded > 0 {
        "check candidate_contains or use filtered: true to assert exclusion"
    } else {
        "include an unsuppressed prose sentence"
    };
    Some(format!(
        "no sentences selected ({} excluded, {} suppressed). {hint}",
        counts.excluded, counts.suppressed
    ))
}

#[test]
fn completed_sentence_rules_need_selection_evidence() {
    let missing = |rule| clean_failure(rule, "Hello.", true, "", None);
    for rule in [
        "omnicaliber/unslop-decision-model",
        "omnicaliber/ubiquitous-language-decision-model",
    ] {
        assert_eq!(
            missing(rule).as_deref(),
            Some("missing sentence selection counts")
        );
    }
    assert_eq!(missing("omnicaliber/no-em-dash"), None);
}

impl Case {
    fn label(&self, round: Option<u8>) -> String {
        let label = escape_line(&format!("{} ({})", self.name, self.path.display()));
        match round {
            Some(n) => format!("{label} trial {n}"),
            None => label,
        }
    }

    fn validate_selection(&self) -> Result<(), String> {
        if let Some(ids) = &self.rules {
            let mut unique = HashSet::new();
            if ids.is_empty() {
                return Err(
                    "expected at least one ID in rules. Omit rules for the full policy".into(),
                );
            }
            for id in ids {
                if id.trim().is_empty() || !unique.insert(id) {
                    return Err(format!(
                        "expected distinct, nonblank IDs in rules, got {id:?}"
                    ));
                }
            }
            for rule in self
                .expect
                .iter()
                .map(|e| &e.rule)
                .chain(self.stop.iter().map(|s| &s.rule))
            {
                if !unique.contains(rule) {
                    return Err(format!(
                        "assertion for {rule:?} is outside rules. Add it to rules or omit rules for the full policy"
                    ));
                }
            }
        }
        Ok(())
    }

    fn validate(&mut self) -> Result<(), String> {
        validate_path(&self.path)?;
        if let Some(files) = &mut self.files {
            if self.text.is_some() || self.fixture.is_some() {
                return Err("use files without case text or fixture".into());
            }
            let mut paths = HashSet::new();
            for file in files.iter() {
                validate_path(&file.path)?;
                if !paths.insert(&file.path) {
                    return Err(format!("duplicate fixture path {}", file.path.display()));
                }
                validate_fixture(file.text.as_deref(), file.fixture.as_deref())
                    .map_err(|e| format!("{}: {e}", file.path.display()))?;
            }
            let index = files
                .iter()
                .position(|f| f.path == self.path)
                .ok_or("files must include the case path")?;
            let primary = files.remove(index);
            self.text = primary.text;
            self.fixture = primary.fixture;
        }
        validate_fixture(self.text.as_deref(), self.fixture.as_deref())?;
        if self.expect.is_empty() && self.stop.is_empty() {
            return Err("expected at least one assertion".into());
        }
        for stop in &self.stop {
            stop.validate()?;
        }
        self.validate_selection()?;
        let mut rules = HashSet::new();
        for assertion in &mut self.expect {
            if assertion.rule.trim().is_empty() || !rules.insert(&assertion.rule) {
                return Err("each assertion needs a distinct rule".into());
            }
            if let Some(value) = assertion.score_threshold
                && (!(0.0..=1.0).contains(&value)
                    || (assertion.lines.is_none() && assertion.findings.is_none()))
            {
                return Err("score_threshold needs lines or findings and a value in [0,1]".into());
            }
            let same_rule = self.stop.iter().any(|s| s.rule == assertion.rule);
            match (
                &mut assertion.lines,
                &mut assertion.findings,
                assertion.disabled,
                assertion.out_of_scope,
                assertion.filtered,
            ) {
                (Some(lines), None, None, None, None) => {
                    if lines.contains(&0) {
                        return Err("line numbers start at 1".into());
                    }
                    if lines.is_empty() && same_rule {
                        return Err("a stopped rule cannot assert clean lines".into());
                    }
                    lines.sort_unstable();
                }
                (None, Some(items), None, None, None) => {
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
                (None, None, None, None, Some(true)) if !same_rule => {}
                (None, None, Some(true), None, None) | (None, None, None, Some(true), None) => {
                    if same_rule {
                        return Err("a stopped rule cannot be disabled or out of scope".into());
                    }
                }
                _ => {
                    return Err(
                        "use exactly one of lines, findings, disabled: true, out_of_scope: true or filtered: true"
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

    fn inputs(&self, root: &Path, suite: &Path, source: &str) -> Result<Texts, String> {
        let primary = (root.join(&self.path), source.as_bytes());
        let Some(files) = &self.files else {
            return Ok(Texts::new([primary]));
        };
        let mut members = vec![(primary.0, primary.1.to_vec())];
        for file in files {
            let bytes = if let Some(text) = &file.text {
                text.as_bytes().to_vec()
            } else {
                let path = suite.with_file_name(file.fixture.as_ref().ok_or("missing fixture")?);
                std::fs::read_to_string(&path)
                    .map_err(|e| format!("{} ({}): {e}", file.path.display(), path.display()))?
                    .into_bytes()
            };
            members.push((root.join(&file.path), bytes));
        }
        Ok(Texts::inline(members))
    }

    async fn check(
        &self,
        texts: Texts,
        args: &Arguments,
        policy: &Policy<'_>,
        cancel: Cancellation,
        account: Option<&omnicaliber_core::accounting::Account>,
        cache: &model_services::SharedCache,
    ) -> Result<(RunReport, Evidence), String> {
        let root = &policy.root;
        let input = RunInput::file(root, &self.path);
        if !inputs::is_text(None, &input) {
            return Err("expected a text fixture".into());
        }
        let PreparedRun { plan, mut models } = prepare_run(
            args,
            &[input],
            None,
            account,
            cache,
            Some((&texts, policy, self.rules.as_deref().unwrap_or_default())),
        )
        .await?;
        let selections = models
            .provider
            .as_mut()
            .map(omnicaliber_core::decisions::OpenRouter::observe_selections);
        let mut evidence = Evidence {
            unpriced: super::unpriced_rules(args, &plan)?,
            ..Evidence::default()
        };
        for assertion in &self.expect {
            if assertion.disabled.is_some() || assertion.out_of_scope.is_some() {
                evidence.scopes.insert(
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
            planning: args.plan,
            reuse: None,
            baseline: None,
            cancel,
        };
        let run = Run::new(plan, models.into_services(network(args)?), settings)?;
        let mut outcome = run.check(|_, _| Ok(())).await?;
        evidence.skips = outcome
            .skips
            .groups(&outcome.report)
            .into_iter()
            .map(|group| {
                let paths = if group.paths.is_empty() {
                    String::new()
                } else {
                    format!("{}: ", group.paths.join(", "))
                };
                format!(
                    "{paths}skipped {}: {}",
                    group.rules.join(", "),
                    group.reason
                )
            })
            .collect();
        outcome.skips.record(&mut outcome.report);
        if let Some(selections) = selections {
            for selection in selections.try_iter() {
                if Path::new(&selection.context.artifact) == self.path {
                    let counts = evidence
                        .candidates
                        .entry(selection.context.rule_id)
                        .or_default();
                    counts.selected += selection.selected;
                    counts.excluded += selection.excluded;
                    counts.suppressed += selection.suppressed;
                }
            }
        }
        Ok((outcome.report, evidence))
    }

    fn compare(&self, source: &str, report: &RunReport, evidence: &Evidence) -> Vec<String> {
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
            let mismatch = |summary| with_findings(summary, &findings);
            if let Some(scope) = evidence.scopes.get(rule) {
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
            let candidates = evidence.candidates.get(rule);
            if assertion.filtered.is_some() {
                if !checked
                    || !actual.is_empty()
                    || !candidates.is_some_and(|c| c.selected == 0 && c.excluded > 0)
                {
                    errors.push(mismatch(format!(
                        "{rule}: expected the candidate filter to exclude all eligible sentences"
                    )));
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
            } else if actual.is_empty()
                && let Some(problem) = clean_failure(rule, source, checked, reason, candidates)
            {
                errors.push(format!("{rule}: expected clean, {problem}"));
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

pub(super) struct Options {
    pub fresh_trials: Option<u8>,
    pub trial_json: bool,
    pub plan: bool,
    pub ledger_json: bool,
}

pub(super) async fn run(
    path: &Path,
    budget: Option<PathBuf>,
    selected: Option<&str>,
    list: bool,
    verbose: bool,
    options: Options,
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
    let (args, account) = trial_settings(
        path.with_file_name(&suite.config),
        budget,
        options.fresh_trials.is_some(),
        options.plan,
    )?;
    let policy = Policy::load(&args, &suite.reuse_workers)?;
    execute(
        path,
        &args,
        account.as_ref(),
        &policy,
        &suite.cases,
        verbose,
        options,
    )
    .await
}

fn trial_settings(
    config: PathBuf,
    budget: Option<PathBuf>,
    fresh: bool,
    plan: bool,
) -> Result<(Arguments, Option<omnicaliber_core::accounting::Account>), String> {
    let mut args = Arguments::try_parse_from(["check", "--no-env-file", "--", "-"])
        .map_err(|error| error.to_string())?;
    args.config = Some(config);
    args.installation = sandbox::resolve(None, None).map_err(|error| format!("{error:#}"))?;
    args.budget = budget;
    args.plan = plan;
    let account = read_account(&args)?;
    if fresh {
        let prices = account
            .as_ref()
            .ok_or("fresh trials require --budget")?
            .report()?;
        if prices.assumptions.budget_usd.is_none() {
            return Err("--fresh-trials requires budget_usd in the budget file".into());
        }
        args.host.cache.network.no_cache = true;
    }
    Ok((args, account))
}

fn record_plan(
    result: Result<(RunReport, Evidence), String>,
    preview: &mut super::costs::SuitePlan,
    label: &str,
    verbose: bool,
) -> bool {
    let errors = match result {
        Ok((report, evidence)) => {
            for (id, files) in evidence.unpriced {
                *preview.workers.entry(id).or_default() += files;
            }
            if verbose {
                show_rules(label, &report, &evidence.skips);
            }
            if report.completion() != Completion::Partial {
                return true;
            }
            errors_with_worker_hint(&report, true)
        }
        Err(error) => vec![error],
    };
    eprintln!("INCOMPLETE {label}: {}", escape_line(&errors.join("; ")));
    false
}

async fn execute(
    path: &Path,
    args: &Arguments,
    account: Option<&omnicaliber_core::accounting::Account>,
    policy: &Policy<'_>,
    cases: &[Case],
    verbose: bool,
    options: Options,
) -> Result<u8, String> {
    let json = options.trial_json || options.ledger_json;
    let mut preview = super::costs::SuitePlan::default();
    let cache = model_services::SharedCache::default();
    let mut status = 0;
    let mut results = BTreeMap::new();
    let mut rows = Vec::new();
    for round in 1..=options.fresh_trials.unwrap_or(1) {
        let mut partial = false;
        let mut per_round = BTreeMap::new();
        let samples = if options.trial_json {
            &mut per_round
        } else {
            &mut results
        };
        for case in cases {
            let label = case.label(options.fresh_trials.map(|_| round));
            let (texts, source) = match case
                .source(path)
                .and_then(|s| Ok((case.inputs(&policy.root, path, &s)?, s)))
            {
                Ok(inputs) => inputs,
                Err(error) => {
                    status = 2;
                    partial = true;
                    eprintln!("FAIL {label}: {}", escape_line(&error));
                    if options.fresh_trials.is_some() && !options.plan {
                        record(case, None, std::iter::empty(), samples);
                    }
                    policy.workers.finish_case(false, &Cancellation::default());
                    continue;
                }
            };
            let cancel = Cancellation::default();
            let trial = options
                .fresh_trials
                .filter(|_| !options.plan)
                .and_then(|_| account.map(omnicaliber_core::accounting::Account::trial));
            let result = case
                .check(
                    texts,
                    args,
                    policy,
                    cancel.clone(),
                    trial.as_ref().map(|t| &t.0).or(account),
                    &cache,
                )
                .await;
            if let Some((_, observations)) = trial {
                record(
                    case,
                    result.as_ref().ok().map(|r| &r.0),
                    observations.try_iter(),
                    samples,
                );
            }
            if options.plan {
                partial |= result
                    .as_ref()
                    .is_ok_and(|(_, evidence)| !evidence.unpriced.is_empty());
                let success = record_plan(result, &mut preview, &label, verbose);
                policy.workers.finish_case(success, &cancel);
                if !success {
                    partial = true;
                    status = 2;
                }
                continue;
            }
            let complete = result
                .as_ref()
                .is_ok_and(|(report, _)| report.completion() == Completion::Complete);
            let errors = check_result(case, &source, &label, result, &mut status, verbose);
            policy
                .workers
                .finish_case(complete && errors.is_empty(), &cancel);
            print_result(&label, errors, &mut status, json);
        }
        if options.plan
            && let Some(account) = account
        {
            preview.rounds.push((account.entry_count()?, partial));
        }
        for ((case, rule), sample) in per_round {
            rows.push(sample.row(round, &case, &rule));
        }
    }
    if !options.ledger_json {
        for ((name, rule), stats) in results {
            stats.print(&name, &rule);
        }
    }
    preview.failed = status == 2;
    options
        .output(args, account, &cache, &preview, &rows)
        .await?;
    Ok(status)
}

impl Options {
    async fn output(
        &self,
        args: &Arguments,
        account: Option<&omnicaliber_core::accounting::Account>,
        cache: &model_services::SharedCache,
        preview: &super::costs::SuitePlan,
        rows: &[serde_json::Value],
    ) -> Result<(), String> {
        write_accounting(
            args,
            account,
            cache,
            super::AccountingOutput::Suite {
                plan: preview,
                ledger: self.ledger_json,
                trials: (self.ledger_json && self.trial_json).then_some(rows),
            },
            None,
        )
        .await?;
        if self.trial_json && !self.ledger_json {
            serde_json::to_writer(std::io::stdout().lock(), rows).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

fn print_result(label: &str, errors: Vec<String>, status: &mut u8, json: bool) {
    if errors.is_empty() {
        if !json {
            println!("PASS {label}");
        }
    } else {
        *status = (*status).max(1);
        for error in errors {
            eprintln!("FAIL {label}: {}", escape_line(&error));
        }
    }
}

fn show_rules(label: &str, report: &RunReport, skips: &[String]) {
    for file in report.artifacts() {
        let path = if report.artifacts().len() > 1 {
            format!(" [{}]", escape_line(file.path().as_str()))
        } else {
            String::new()
        };
        let completed = file
            .completed()
            .iter()
            .map(omnicaliber_core::rule_id::RuleId::as_str)
            .collect::<Vec<_>>();
        eprintln!(
            "{label}{path} completed: {}",
            if completed.is_empty() {
                "none".into()
            } else {
                completed.join(", ")
            }
        );
    }
    for skip in skips {
        eprintln!("{label} {}", escape_line(skip));
    }
}

fn check_result(
    case: &Case,
    source: &str,
    label: &str,
    result: Result<(RunReport, Evidence), String>,
    status: &mut u8,
    verbose: bool,
) -> Vec<String> {
    match result {
        Ok((report, evidence)) => {
            if verbose {
                show_rules(label, &report, &evidence.skips);
            }
            if evidence.scopes.values().any(Result::is_err) {
                *status = 2;
            }
            let mut errors = case.compare(source, &report, &evidence);
            let mismatches = ExpectedStop::compare(&case.stop, &report, Some(&case.path));
            let matched = !case.stop.is_empty() && mismatches.is_empty();
            if report.completion() != Completion::Complete {
                let details = errors_with_worker_hint(&report, true).join("; ");
                let outcome = if matched {
                    "EXPECTED STOP"
                } else {
                    "INCOMPLETE"
                };
                eprintln!("{outcome} {label}: {}", escape_line(&details));
                if !matched {
                    *status = 2;
                    errors.push("unexpected incomplete check".into());
                }
            }
            errors.extend(mismatches);
            errors
        }
        Err(error) => {
            *status = 2;
            vec![error]
        }
    }
}

#[derive(Default)]
struct Samples {
    positive: bool,
    fresh: usize,
    judged: usize,
    false_positives: usize,
    misses: usize,
    failures: usize,
    abstentions: usize,
    budget_skips: usize,
    scores: BTreeMap<String, Vec<f64>>,
    decisions: Vec<serde_json::Value>,
    threshold: Option<f64>,
}

impl Samples {
    fn row(self, round: u8, case: &str, rule: &str) -> serde_json::Value {
        let outcome = if self.budget_skips > 0 {
            "budget_skipped"
        } else if self.failures > 0 {
            "failed"
        } else if self.judged == 0 {
            "abstained"
        } else if self.false_positives > 0 || (self.positive && self.misses == 0) {
            "violation"
        } else {
            "clean"
        };
        serde_json::json!({
            "round": round, "case": case, "rule": rule,
            "expected": if self.positive { "violation" } else { "clean" },
            "outcome": outcome, "fresh_decisions": self.fresh, "scores": self.scores, "decisions": self.decisions,
        })
    }

    fn print(&self, name: &str, rule: &str) {
        let label = escape_line(&format!("{name} ({rule})"));
        println!(
            "TRIALS {label} expected={} correct={} judged={} false_positives={} missed_violations={} fresh_decisions={} failures={} abstentions={} budget_skips={}",
            if self.positive { "violation" } else { "clean" },
            self.judged - self.false_positives - self.misses,
            self.judged,
            self.false_positives,
            self.misses,
            self.fresh,
            self.failures,
            self.abstentions,
            self.budget_skips
        );
        for (question, values) in &self.scores {
            let low = values.iter().copied().fold(f64::INFINITY, f64::min);
            let high = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let threshold = self
                .threshold
                .map(|t| {
                    let above = values.iter().filter(|v| **v >= t).count();
                    format!(
                        " threshold={t} at_or_above={above} crosses={}",
                        low < t && high >= t
                    )
                })
                .unwrap_or_default();
            println!(
                "SCORES {label} {} n={} min={low} max={high}{threshold}",
                escape_line(question),
                values.len()
            );
        }
    }
}

fn record(
    case: &Case,
    report: Option<&RunReport>,
    observations: impl Iterator<Item = omnicaliber_core::accounting::TrialObservation>,
    results: &mut BTreeMap<(String, String), Samples>,
) {
    use omnicaliber_core::{accounting::TrialObservation, execution::run_results::OutcomeStatus};
    let observations: Vec<_> = observations.collect();
    for expected in &case.expect {
        if expected.lines.is_none() && expected.findings.is_none() {
            continue;
        }
        let rule = &expected.rule;
        let stats = results
            .entry((case.name.clone(), rule.clone()))
            .or_default();
        stats.threshold = expected.score_threshold;
        stats.positive = !expected.lines.as_ref().is_some_and(Vec::is_empty);
        let mut decided = false;
        let mut skipped = false;
        for observation in &observations {
            match observation {
                TrialObservation::Decision(request, answers) if &request.rule_id == rule => {
                    stats.decisions.push(serde_json::json!({
                        "request_id": request.request_id,
                        "artifact": request.artifact,
                        "target": request.prose_target.as_ref().map(|(span, words)| serde_json::json!({
                            "start": span.start, "end": span.end, "words": words
                        })),
                        "targets": request.prose_targets,
                        "answers": answers,
                    }));
                    stats.fresh += 1;
                    decided = true;
                    for (question, score) in answers {
                        stats
                            .scores
                            .entry(question.clone())
                            .or_default()
                            .push(*score);
                    }
                }
                TrialObservation::BudgetSkip(id) if id == rule => skipped = true,
                _ => {}
            }
        }
        let file = report.and_then(|r| {
            r.artifacts()
                .iter()
                .find(|f| Path::new(f.path()) == case.path)
        });
        if skipped {
            stats.budget_skips += 1;
            continue;
        }
        let Some(file) = file else {
            stats.failures += 1;
            continue;
        };
        let failed = file.failures().iter().any(|f| {
            f.status == OutcomeStatus::Failed && f.rule_id().is_none_or(|id| id.as_str() == rule)
        }) || file
            .outcomes()
            .iter()
            .any(|o| o.rule.as_str() == rule && o.status == OutcomeStatus::Failed)
            || file
                .inputs()
                .get(rule)
                .is_some_and(|inputs| inputs.values().any(|input| input.error.is_some()));
        if let Some(id) = file.completed().iter().find(|id| id.as_str() == rule) {
            if !decided
                || file.empty_targets(id).is_some()
                || (!rule.starts_with("omnicaliber/")
                    && file.worker_targets(id).unwrap_or_default() == 0)
            {
                stats.abstentions += 1;
                continue;
            }
            stats.judged += 1;
            let found = file.findings().iter().any(|f| f.rule_id.as_str() == rule);
            stats.false_positives += usize::from(found && !stats.positive);
            stats.misses += usize::from(!found && stats.positive);
        } else if failed {
            stats.failures += 1;
        } else {
            stats.abstentions += 1;
        }
    }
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
            let (report, evidence) = tokio::time::timeout(
                Duration::from_secs(15),
                Box::pin(case.check(
                    case.inputs(root, root, "good")?,
                    &args,
                    &policy,
                    cancel.clone(),
                    None,
                    &cache,
                )),
            )
            .await
            .map_err(|_| "policy case timed out")??;
            assert_eq!(report.completion(), Completion::Complete);
            assert_eq!(
                case.compare("good", &report, &evidence),
                Vec::<String>::new()
            );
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

#[test]
fn trial_preserves_completed_rule_beside_comment_failure() -> Result<(), String> {
    use omnicaliber_core::{
        accounting::TrialObservation,
        execution::run_results::{ArtifactAccumulator, Failure, FailureSubject},
        rule_id::RuleId,
    };
    let id = RuleId::from_static("omnicaliber/ubiquitous-language-decision-model");
    let mut artifact = ArtifactAccumulator::new("a.md".into(), "1", vec![id.clone()]);
    artifact.record(&id, []);
    artifact.fail(Failure::stage(FailureSubject::Comments, "unavailable"));
    let report = RunReport::new(vec![artifact.finish()], false);
    let case = serde_json::from_value(serde_json::json!({
        "name":"clean","path":"a.md","text":"Orbit","expect":[{"rule":id.as_str(),"lines":[]}]
    }))
    .map_err(|e| e.to_string())?;
    let mut results = BTreeMap::new();
    let observation = TrialObservation::Decision(
        omnicaliber_core::accounting::RequestContext::new("a.md", id.as_str()),
        vec![("term".into(), 0.1)],
    );
    record(
        &case,
        Some(&report),
        std::iter::once(observation),
        &mut results,
    );
    let sample = results.values().next().ok_or("missing results")?;
    assert_eq!((sample.judged, sample.failures), (1, 0));
    Ok(())
}
