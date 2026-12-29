//! Explicit full-suite composition for integration tests.
#![allow(
    dead_code,
    reason = "each integration binary uses a subset of these helpers"
)]

use omnicaliber_core::{
    artifacts::markdown::Document,
    artifacts::text::ProseArtifact,
    execution::{
        model_calls::ModelService,
        run::{
            self, FixHost, FixedFile, Network, PlanRequest, Reject, Run, RunPlan, RunServices,
            RunSettings, read_log::ReadLog,
        },
        run_input::RunInput,
        run_results::{Diagnostic, RunReport},
    },
    plugins::{Cancellation, Host},
    rule_definition::Registry,
    rule_services::{RuleService, RuleServices},
    rules::Rule,
    texts::Texts,
    url_fetch::UrlRetrieval,
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// A Python worker that runs `body` for each rule of each request, with the
/// request and the rule's options in `r`. The body sets `result`.
pub(crate) fn worker(id: &str, body: &str) -> String {
    let body = body.replace('\n', "\n        ");
    format!(
        "import json, pathlib, sys, time
for line in sys.stdin:
    message = json.loads(line)
    for check in message.get('checks', [{{}}]):
        r = {{**message, **check}}
        {body}
        response = {{'protocol': 2, 'request': r['request'], 'export': r['export']}}
        response.update(id='{id}', version='1.0.0', result=result)
        print(json.dumps(response), flush=True)
"
    )
}

/// Findings of a run with no failures, or every failure message.
pub(crate) type Findings = Result<Vec<Diagnostic>, Vec<String>>;

/// Split a report for tests that assert either findings or failures.
pub(crate) fn findings(report: RunReport) -> Findings {
    let failures: Vec<String> = report
        .artifacts()
        .iter()
        .flat_map(omnicaliber_core::execution::run_results::ArtifactReport::failures)
        .map(|failure| format!("{}: {}", failure.subject, failure.message))
        .collect();
    if !failures.is_empty() {
        return Err(failures);
    }
    Ok(report
        .into_artifacts()
        .into_iter()
        .flat_map(|artifact| artifact.findings().to_vec())
        .collect())
}

pub(crate) fn lint(document: &Document<'_>, rules: &[Rule]) -> Findings {
    findings(omnicaliber_core::execution::lint_document_sync(
        document, rules,
    ))
}

pub(crate) fn lint_prose(document: &dyn ProseArtifact, rules: &[Rule]) -> Findings {
    findings(omnicaliber_core::execution::lint_prose_sync(
        document, rules,
    ))
}

pub(crate) fn lint_html(
    document: &omnicaliber_core::artifacts::html::Document<'_>,
    rules: &[Rule],
) -> Findings {
    findings(omnicaliber_core::execution::lint_html(document, rules))
}

pub(crate) fn lint_email(
    document: &omnicaliber_core::artifacts::email::Document<'_>,
    rules: &[Rule],
) -> Findings {
    findings(omnicaliber_core::execution::lint_email(document, rules))
}

pub(crate) fn lint_pdf(
    document: &omnicaliber_core::artifacts::pdf::Document,
    rules: &[Rule],
) -> Findings {
    findings(omnicaliber_core::execution::lint_pdf(document, rules))
}

/// Local SVG checks complete without awaiting any service.
pub(crate) fn lint_svg(
    document: &omnicaliber_core::artifacts::svg::Document<'_>,
    rules: &[Rule],
) -> Findings {
    let mut run = std::pin::pin!(omnicaliber_core::execution::lint_svg(document, rules, None));
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    let std::task::Poll::Ready(report) = std::future::Future::poll(run.as_mut(), &mut context)
    else {
        panic!("local SVG checks do not await");
    };
    findings(report)
}

/// Uncaptured findings from shared prose checks, for tests of APIs that consume
/// rule-local `Finding`s (baselines, grounding, reporting). Panics on failures.
pub(crate) fn raw_prose(
    document: &dyn ProseArtifact,
    rules: &[Rule],
) -> Vec<omnicaliber_core::execution::Finding> {
    use omnicaliber_core::{
        execution::rule_executor::Executor, finding_management::suppressions::Suppressions,
    };
    let prose = document.prose();
    let suppressions = Suppressions::new(document);
    let mut findings = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for rule in rules.iter().filter(|rule| seen.insert(rule.id())) {
        let Executor::Prose(check) = rule.executor() else {
            panic!("{} is not a shared prose check", rule.id());
        };
        let occurrences: Vec<_> = check.occurrence_policy().map_or_else(Vec::new, |policy| {
            prose
                .find(policy.pattern)
                .unwrap_or_else(|error| panic!("{error}"))
                .into_iter()
                .filter(|occurrence| policy.eligible(document, occurrence))
                .collect()
        });
        let result = check.evaluate(document, &prose, &occurrences, &suppressions);
        assert!(result.errors.is_empty(), "{:?}", result.errors);
        findings.extend(result.findings);
    }
    omnicaliber_core::execution::order_findings(&mut findings);
    findings
}

/// Primary source-byte span of a diagnostic.
pub(crate) trait Primary {
    fn span(&self) -> std::ops::Range<usize>;
}
impl Primary for omnicaliber_core::execution::Finding {
    fn span(&self) -> std::ops::Range<usize> {
        self.span.clone()
    }
}
impl Primary for Diagnostic {
    fn span(&self) -> std::ops::Range<usize> {
        self.primary().span.clone()
    }
}

pub(crate) fn registry() -> &'static Registry {
    static REGISTRY: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
    REGISTRY.get_or_init(|| {
        Registry::new(
            omnicaliber_core::rules::suite()
                .into_iter()
                .chain(rules_standard::suite())
                .chain(rules_engineering::suite())
                .chain(rules_contrib::suite())
                .chain(rules_unslop::suite()),
        )
        .unwrap_or_else(|error| panic!("invalid test suite: {error}"))
    })
}

/// The suites without their default rules, for tests of hosts and configurations
/// that expect only the rules they list. It can't be used with a default rule.
pub(crate) fn opt_in_registry() -> &'static Registry {
    static REGISTRY: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
    REGISTRY.get_or_init(|| {
        let definitions = omnicaliber_core::rules::suite()
            .into_iter()
            .chain(rules_standard::suite())
            .chain(rules_engineering::suite())
            .chain(rules_contrib::suite())
            .chain(rules_unslop::suite())
            .filter(|definition| !definition.metadata().on_by_default);
        Registry::new(definitions).unwrap_or_else(|error| panic!("invalid test suite: {error}"))
    })
}

/// `config` with each default rule that its `rules` omit turned off.
pub(crate) fn only(mut config: serde_json::Value) -> serde_json::Value {
    let defaults = registry()
        .definitions()
        .filter(|definition| definition.metadata().on_by_default);
    for definition in defaults {
        let rules = config["rules"]
            .as_object_mut()
            .unwrap_or_else(|| panic!("the configuration has no rules"));
        rules
            .entry(definition.metadata().id())
            .or_insert_with(|| serde_json::json!({"enabled": false}));
    }
    config
}

/// [`only`] for configuration text.
pub(crate) fn only_text(config: &str) -> String {
    let config = json5::from_str(config).unwrap_or_else(|error| panic!("{error}: {config}"));
    only(config).to_string()
}

pub(crate) fn rule(id: &str, options: serde_json::Value) -> Rule {
    registry()
        .configure(id, options)
        .unwrap_or_else(|error| panic!("invalid test rule {id}: {error}"))
}

pub(crate) fn frequency(maximum: f64) -> Result<Rule, String> {
    registry().configure(
        "omnicaliber/em-dash-frequency",
        serde_json::json!({"max_per_1000_words": maximum}),
    )
}

pub(crate) fn html(rule: rules_standard::evaluation::html::HtmlRule) -> Rule {
    use rules_standard::evaluation::html::HtmlRule;
    let options = match rule {
        HtmlRule::TitleLength(limit) | HtmlRule::DescriptionLength(limit) => {
            serde_json::json!({"max_chars": limit.maximum()})
        }
        _ => serde_json::json!({}),
    };
    self::rule(rule.id(), options)
}

pub(crate) fn email(rule: rules_standard::evaluation::email::EmailRule) -> Rule {
    self::rule(rule.id(), serde_json::json!({}))
}

/// Write a configuration into `directory`: `base` (or the default rules when
/// `None`) with `patch` merged over it, such as an `extractors` block.
pub(crate) fn config_file(
    directory: &std::path::Path,
    base: Option<&std::path::Path>,
    patch: &serde_json::Value,
) -> std::path::PathBuf {
    fn merge(target: &mut serde_json::Value, patch: &serde_json::Value) {
        match (target, patch) {
            (serde_json::Value::Object(target), serde_json::Value::Object(patch)) => {
                for (key, value) in patch {
                    merge(target.entry(key).or_insert(serde_json::Value::Null), value);
                }
            }
            (target, patch) => *target = patch.clone(),
        }
    }
    let mut config = base.map_or_else(
        || {
            serde_json::json!({"rules": {
                "omnicaliber/no-em-dash": {},
                "omnicaliber/unused-suppression": {},
            }})
        },
        |base| {
            let text = std::fs::read_to_string(base)
                .unwrap_or_else(|error| panic!("{}: {error}", base.display()));
            serde_json::from_str(&text)
                .unwrap_or_else(|error| panic!("{}: {error}", base.display()))
        },
    );
    merge(&mut config, patch);
    let written = directory.join("omnicaliber-test-config.json");
    std::fs::write(&written, config.to_string())
        .unwrap_or_else(|error| panic!("{}: {error}", written.display()));
    written
}

/// Write an executable script through a child process so no file descriptor
/// open for writing reaches a sibling test's fork. Writing it in-process lets
/// a concurrent fork inherit the descriptor, and executing the script then
/// fails with `ETXTBSY` ("Text file busy") on Linux.
#[cfg(unix)]
pub(crate) fn write_executable(path: &std::path::Path, contents: &str) {
    use std::{
        io::Write as _,
        process::{Command, Stdio},
    };
    let mut child = Command::new("/bin/sh")
        .args(["-c", "cat > \"$1\" && chmod 700 \"$1\"", "sh"])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    child
        .stdin
        .take()
        .unwrap_or_else(|| panic!("{}: stdin unavailable", path.display()))
        .write_all(contents.as_bytes())
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let status = child
        .wait()
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    assert!(status.success(), "{}: {status}", path.display());
}

/// Checks and fixes files as a host does: each call reads the configuration and makes one
/// plan and one run of it (ADR 0065).
pub(crate) struct Checker {
    registry: &'static Registry,
    config: PathBuf,
    jobs: Option<usize>,
    provider: Option<omnicaliber_core::decisions::OpenRouter>,
    network: Option<Network>,
}

/// One file after its fixes, and the report on its fixed text.
#[derive(Debug)]
pub(crate) struct Fixed {
    /// Absent if the run couldn't fix the file.
    pub(crate) file: Option<FixedFile>,
    pub(crate) report: RunReport,
}

impl Checker {
    /// Fails if the configuration is invalid.
    pub(crate) fn load(registry: &'static Registry, config: &Path) -> Result<Self, String> {
        Host::load(registry, config)?;
        Ok(Self {
            registry,
            config: config.to_path_buf(),
            jobs: None,
            provider: None,
            network: None,
        })
    }

    /// Serve every rule that calls a model with `provider`.
    pub(crate) fn with_models(mut self, provider: omnicaliber_core::decisions::OpenRouter) -> Self {
        self.provider = Some(provider);
        self
    }

    pub(crate) fn with_url_retrieval(mut self, urls: UrlRetrieval) -> Self {
        use omnicaliber_core::issue_state::{GitHubTransport, IssueCacheStorage, IssueStates};
        let issues = GitHubTransport::from_env()
            .unwrap_or_else(|error| panic!("cannot set up the GitHub transport: {error}"));
        self.network = Some(Network {
            urls: Arc::new(urls),
            issues: Arc::new(IssueStates::new(
                Arc::new(issues),
                IssueCacheStorage::Disabled,
            )),
        });
        self
    }

    pub(crate) fn with_jobs(mut self, jobs: usize) -> Self {
        self.jobs = Some(jobs);
        self
    }

    /// The plugin host of one call.
    pub(crate) fn host(&self) -> Result<Host, String> {
        let host = Host::load(self.registry, &self.config)?;
        Ok(match self.jobs {
            Some(jobs) => host.with_jobs(jobs),
            None => host,
        })
    }

    fn prepare(
        &self,
        paths: &[PathBuf],
        selected: &[String],
        planning: bool,
        cancel: &Cancellation,
    ) -> Result<Run, String> {
        let host = self.host()?;
        let base = host.configuration().root().to_path_buf();
        let project_inputs = host.configuration().project_inputs();
        let inputs: Vec<_> = paths
            .iter()
            .map(|path| RunInput::file(&base, path))
            .collect();
        let arguments = run::named(&inputs);
        let plan = RunPlan::new(
            host,
            PlanRequest {
                inputs,
                arguments: Some(&arguments),
                selected,
                offered: RuleServices::of(&RuleService::ALL),
                shows_skips: true,
                reject: Reject::Plan,
            },
        )?;
        let services = RunServices {
            provider: self.provider.clone(),
            workers: self
                .provider
                .clone()
                .filter(|client| !client.planning())
                .map(ModelService::new)
                .transpose()?,
            network: self.network.clone(),
            ..RunServices::default()
        };
        let settings = RunSettings {
            base,
            project_inputs,
            linked_base: None,
            linked_format: None,
            texts: Texts::default(),
            reads: ReadLog::default(),
            planning,
            reuse: None,
            baseline: None,
            cancel: cancel.clone(),
        };
        Run::new(plan, services, settings)
    }

    /// Check `paths` with the `selected` rules, or with every enabled one.
    pub(crate) async fn run(
        &self,
        paths: &[PathBuf],
        selected: &[String],
        planning: bool,
        cancel: &Cancellation,
    ) -> Result<RunReport, String> {
        let run = self.prepare(paths, selected, planning, cancel)?;
        let mut outcome = run.check(|_, _| Ok(())).await?;
        outcome.skips.record(&mut outcome.report);
        Ok(outcome.report)
    }

    /// Fix one file without writing it, and check the fixed text.
    pub(crate) async fn fix(
        &self,
        path: &Path,
        selected: &[String],
        tier: omnicaliber_core::execution::fix::Tier,
        cancel: &Cancellation,
    ) -> Result<Fixed, String> {
        struct Keep(Option<FixedFile>);
        impl FixHost for Keep {
            fn before_read(&mut self, _: &RunInput) -> Result<(), String> {
                Ok(())
            }
            fn fixed(&mut self, _: &RunInput, file: FixedFile) -> Result<(), String> {
                self.0 = Some(file);
                Ok(())
            }

            fn writes(&self) -> bool {
                false
            }
        }
        let run = self.prepare(&[path.to_path_buf()], selected, false, cancel)?;
        let mut host = Keep(None);
        let report = run.fix(tier, &mut host, |_, _| Ok(())).await?.report;
        Ok(Fixed {
            file: host.0,
            report,
        })
    }
}
