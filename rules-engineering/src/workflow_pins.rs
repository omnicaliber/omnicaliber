//! Compare each selected action input with its project's runtime pin.
use omnicaliber_core::{
    artifacts::structured::{Document, StructuredData},
    artifacts::text::TextSource,
    execution::{
        ExecutionError, Finding, RelatedLocation,
        linked_source::{Linked, LinkedFiles, MAX_LINKED_FILES, is_plain_text_peer},
        rule_executor::PreparedLinkedSource,
        run_results::{SelectionFailure, TargetSelection},
    },
    formats::Format,
    rule_definition::{Metadata, RuleDefinition, SourceRequirements},
    rules::CheckResult,
};
use serde_json::Value;
use std::{collections::HashSet, sync::Arc};

fn runtime_version(value: &str) -> bool {
    (1..=3).contains(&value.split('.').count())
        && value.split('.').all(|part| {
            !part.is_empty()
                && (part == "0" || !part.starts_with('0'))
                && part.bytes().all(|b| b.is_ascii_digit())
        })
}

const RULE: &str = "omnicaliber/workflow-pins";

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {
    /// Each action and input pair has one authoritative project pin.
    pins: Vec<Pin>,
}

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Pin {
    /// Action repository without the revision, such as oven-sh/setup-bun.
    action: String,
    /// Input name under the step's with mapping.
    input: String,
    /// Exact checkout path to a text file containing one X, X.Y or X.Y.Z version.
    file: String,
    /// Select a tool from a .tool-versions file instead of reading the entire value.
    tool: Option<String>,
    /// Require at least one matching action across selected YAML files.
    #[serde(default = "required")]
    require_match: bool,
}

const fn required() -> bool {
    true
}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const SOURCE_REQUIREMENTS: SourceRequirements = SourceRequirements::Comments;
    const GUIDANCE: Option<&'static str> =
        Some("Match each configured workflow input to the project's runtime version line.");
    type Options = Options;
    type Prepared = PreparedLinkedSource;
    fn metadata() -> Metadata {
        Metadata {
            id: omnicaliber_core::rule_id::RuleId::from_static(RULE),
            docs: omnicaliber_core::rules::catalog::RuleDoc {
                summary: "A workflow action input differs from the project runtime pin.",
                rationale: "One job can run an older runtime even when every other job agrees.",
                fix: r#"Set each selected input to the project version. To check Bun against .tool-versions, use
{"rules":{"omnicaliber/workflow-pins":{"enabled":true,"options":{"pins":[{"action":"oven-sh/setup-bun","input":"bun-version","file":".tool-versions","tool":"bun"}]}}}}
Run `omnicaliber check .github/workflows` to check the workflows against the pin."#,
                limitations: &[
                    "Use one to three decimal components without leading zeros. Quote two-part YAML versions such as '3.10' because a number can lose the final zero.",
                    "The rule does not interpret CalVer or full SemVer syntax. Zero-padded dates (26.04), dashed dates (2026-04), prereleases, build metadata and v prefixes leave the check incomplete.",
                    "Only node-version for actions/setup-node and python-version for actions/setup-python allow narrower versions. For example, 24.12.0 satisfies 24. Other inputs require identical numeric declarations.",
                    "The rule checks declarations. It cannot resolve expressions, ranges or moving aliases such as latest, or verify which release a runner installs.",
                    "Select node-version-file or python-version-file to require the configured path and forbid literal overrides. File inputs need a single-version file without a tool selector. The rule checks both inputs when present.",
                    "Each matching YAML step needs its input. Each action must appear across the selected YAML files unless you set require_match to false.",
                ],
            },
            analysis: omnicaliber_core::rules::catalog::Analysis::LinkedSource,
            services: omnicaliber_core::rule_services::RuleServices::NONE,
            fix_safety: None,
            severity: omnicaliber_core::severity::Severity::Error,
            locality: omnicaliber_core::rules::Locality::Project,
            confidence_threshold: None,
            supports_confidence_threshold: false,
            available_in_browser: true,
            supports_comment_bodies: false,
            on_by_default: false,
            semantics: "3".into(),
        }
    }

    fn text_inputs(options: &Options) -> Vec<String> {
        options.pins.iter().map(|p| p.file.clone()).collect()
    }

    fn validate(options: &mut Options) -> Result<(), String> {
        if !(1..=MAX_LINKED_FILES).contains(&options.pins.len()) {
            return Err(format!(
                "configure between 1 and {MAX_LINKED_FILES} workflow pins"
            ));
        }
        let mut seen = HashSet::new();
        for pin in &options.pins {
            let name = |s: &str| {
                !s.is_empty()
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            };
            let (literal, reference) = pin.inputs();
            if pin.tool.is_some()
                && reference.is_some_and(|key| pin.input.eq_ignore_ascii_case(key))
            {
                return Err(format!(
                    "{} requires a single-version file without tool",
                    pin.input
                ));
            }
            if !pin.action.contains('/')
                || !pin.action.split('/').all(name)
                || !name(&pin.input)
                || pin.tool.as_deref().is_some_and(|tool| !name(tool))
                || !seen.insert((
                    pin.action.to_ascii_lowercase(),
                    literal.to_ascii_lowercase(),
                ))
            {
                return Err("provide a unique owner/action and input without a revision, and a valid tool name".into());
            }
            if !is_plain_text_peer(&pin.file)
                || pin.file.contains(['\\', ':', '*', '?', '[', ']'])
                || pin
                    .file
                    .split('/')
                    .any(|part| matches!(part, "" | "." | ".."))
            {
                return Err(format!(
                    "expected an exact checkout-relative text path for {}",
                    pin.file
                ));
            }
        }
        Ok(())
    }

    fn prepare(options: Options) -> Result<Self::Prepared, String> {
        let configuration = omnicaliber_core::artifacts::evidence::Snapshot::new(
            &serde_json::to_vec(&options).map_err(|error| error.to_string())?,
        )
        .digest()
        .to_owned();
        Ok(PreparedLinkedSource(Arc::new(
            move |file, files, suppressions| {
                let mut report = CheckResult::default();
                if file.format == Format::Yaml {
                    match Document::parse_yaml(file.source) {
                        Ok(doc) => options.check(&doc, files, &mut report, &configuration),
                        Err(error) => report.errors.push(error.into()),
                    }
                    report
                        .findings
                        .retain(|f| !suppressions.suppressed(file.source, RULE, f.span.start));
                } else {
                    files.report_empty_targets("not a YAML workflow");
                }
                report
            },
        )))
    }
}

fn pointer_key(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

impl Options {
    fn check(
        &self,
        doc: &Document<'_>,
        files: &dyn LinkedFiles,
        report: &mut CheckResult,
        configuration: &str,
    ) {
        let mut groups = vec![(doc.value(), String::new())];
        if let Some(jobs) = doc.value().get("jobs").and_then(Value::as_object) {
            groups.extend(
                jobs.iter()
                    .map(|(name, job)| (job, format!("/jobs/{}", pointer_key(name)))),
            );
        }
        let mut selections: Vec<_> = self
            .pins
            .iter()
            .enumerate()
            .map(|(index, pin)| TargetSelection {
                comparison: None,
                rule: omnicaliber_core::rule_id::RuleId::from_static(RULE),
                selector: format!("pins[{index}] {} {}", pin.action, pin.input),
                file: None,
                selected: 0,
                excluded: None,
                suppressed: 0,
                require_match: pin.require_match,
                configuration: configuration.to_owned(),
            })
            .collect();
        let mut expected = vec![None; self.pins.len()];
        for (job, path) in groups {
            let Some(steps) = job.get("steps") else {
                continue;
            };
            let Some(steps) = steps.as_array() else {
                report.errors.push(
                    ExecutionError::from("expected a steps sequence")
                        .at(doc.location(&format!("{path}/steps"))),
                );
                continue;
            };
            for (index, step) in steps.iter().enumerate() {
                let Some((action, _)) = step["uses"].as_str().and_then(|s| s.split_once('@'))
                else {
                    continue;
                };
                let step_path = format!("{path}/steps/{index}");
                for ((pin, cached), selection) in self
                    .pins
                    .iter()
                    .zip(&mut expected)
                    .zip(&mut selections)
                    .filter(|((pin, _), _)| pin.action.eq_ignore_ascii_case(action))
                {
                    selection.selected += 1;
                    pin.check_step(doc, &step_path, step, files, cached, report);
                }
            }
        }
        if report.errors.is_empty() && selections.iter().all(|s| s.selected == 0) {
            files.report_empty_targets("no selected workflow input");
        }
        report.target_selections.extend(selections);
    }
}

fn linked_error(error: &str, span: std::ops::Range<usize>) -> ExecutionError {
    ExecutionError {
        selection_failure: Some(Box::new(SelectionFailure::LinkedSource)),
        ..ExecutionError::from(error.to_owned()).at(span)
    }
}

type ProjectVersion = Result<(String, RelatedLocation), String>;

impl Pin {
    fn inputs(&self) -> (&str, Option<&str>) {
        for (action, literal, reference) in [
            ("actions/setup-node", "node-version", "node-version-file"),
            (
                "actions/setup-python",
                "python-version",
                "python-version-file",
            ),
        ] {
            if self.action.eq_ignore_ascii_case(action)
                && (self.input.eq_ignore_ascii_case(literal)
                    || self.input.eq_ignore_ascii_case(reference))
            {
                return (literal, Some(reference));
            }
        }
        (&self.input, None)
    }

    fn check_step(
        &self,
        doc: &Document<'_>,
        step_path: &str,
        step: &Value,
        files: &dyn LinkedFiles,
        cached: &mut Option<ProjectVersion>,
        report: &mut CheckResult,
    ) {
        let Some(inputs) = step.get("with") else {
            self.missing(doc, step_path, report);
            return;
        };
        let Some(inputs) = inputs.as_object() else {
            report.errors.push(
                ExecutionError::from("expected action inputs in a mapping")
                    .at(doc.location(&format!("{step_path}/with"))),
            );
            return;
        };
        let (literal, reference) = self.inputs();
        let require_file = !literal.eq_ignore_ascii_case(&self.input);
        let mut found = false;
        for name in std::iter::once(literal).chain(reference) {
            let mut matches = inputs
                .iter()
                .filter(|(key, _)| key.eq_ignore_ascii_case(name));
            let Some((key, value)) = matches.next() else {
                continue;
            };
            found = true;
            let pointer = format!("{step_path}/with/{}", pointer_key(key));
            let span = doc.location(&pointer);
            if matches.next().is_some() {
                report
                    .errors
                    .push(ExecutionError::from(format!("ambiguous action input {key}")).at(span));
                continue;
            }
            if Some(name) == reference {
                match value.as_str().filter(|path| {
                    !path.trim().is_empty() && !path.contains("${{") && self.tool.is_none()
                }) {
                    Some(path) if path == self.file => {
                        if let Err(error) = cached.get_or_insert_with(|| self.read(files)) {
                            report.errors.push(linked_error(error, span));
                        }
                    }
                    Some(path) => {
                        self.wrong_source(&format!("{key} names {path:?}"), key, span, report);
                    }
                    None => report.errors.push(
                        ExecutionError::from(format!(
                            "{key} needs a literal path to a single-version file without tool"
                        ))
                        .at(span),
                    ),
                }
                continue;
            }
            let actual = value
                .as_str()
                .or_else(|| value.is_u64().then(|| &doc.source()[span.clone()]));
            if let Some(actual) = actual.filter(|s| runtime_version(s)) {
                if require_file {
                    self.wrong_source(
                        &format!("{key} overrides the project file"),
                        &self.input,
                        span,
                        report,
                    );
                } else {
                    self.compare(
                        actual,
                        span,
                        cached.get_or_insert_with(|| self.read(files)),
                        report,
                    );
                }
            } else {
                report.errors.push(
                    ExecutionError::from(format!(
                        "expected X, X.Y or X.Y.Z for {key} at {pointer}. Quote two-part versions to preserve precision."
                    ))
                    .at(span),
                );
            }
        }
        if !found {
            self.missing(doc, step_path, report);
        }
    }

    fn wrong_source(
        &self,
        problem: &str,
        key: &str,
        span: std::ops::Range<usize>,
        report: &mut CheckResult,
    ) {
        report.findings.push(Finding {
            rule_id: omnicaliber_core::rule_id::RuleId::from_static(RULE),
            finding_code: Some("source".into()),
            reference_type: None,
            structured: None,
            message: format!("{}: {problem}. Use only {key}: {}.", self.action, self.file),
            span,
            related: vec![],
            frequency: None,
            confidence: None,
            fix: None,
        });
    }

    fn missing(&self, doc: &Document<'_>, path: &str, report: &mut CheckResult) {
        report.errors.push(
            ExecutionError::from(format!("{} requires with.{}", self.action, self.input))
                .at(doc.location(&format!("{path}/uses"))),
        );
    }

    fn accepts(&self, actual: &str, project: &str) -> bool {
        let (_, file_input) = self.inputs();
        actual == project
            || (file_input.is_some()
                && actual
                    .strip_prefix(project)
                    .is_some_and(|suffix| suffix.starts_with('.')))
    }

    fn compare(
        &self,
        actual: &str,
        span: std::ops::Range<usize>,
        expected: &ProjectVersion,
        report: &mut CheckResult,
    ) {
        match expected {
            Ok((version, related)) if !self.accepts(actual, version) => {
                report.findings.push(Finding {
                    rule_id: omnicaliber_core::rule_id::RuleId::from_static(RULE),
                    finding_code: Some("mismatch".into()),
                    reference_type: None,
                    structured: None,
                    message: format!(
                        "{} sets {} to {actual}. Use '{version}' from {}.",
                        self.action, self.input, self.file
                    ),
                    span,
                    related: vec![related.clone()],
                    frequency: None,
                    confidence: None,
                    fix: None,
                });
            }
            Ok(_) => {}
            Err(error) => report.errors.push(linked_error(error, span)),
        }
    }

    fn read(&self, files: &dyn LinkedFiles) -> ProjectVersion {
        let source = || match &self.tool {
            Some(tool) => format!("{}: tool {tool}", self.file),
            None => self.file.clone(),
        };
        let file = match files.read(&self.file) {
            Linked::Found(file) => file,
            failure => {
                return Err(format!(
                    "{}: cannot read project version: {failure:?}",
                    source()
                ));
            }
        };
        let version = self
            .version(&file.text)
            .filter(|v| runtime_version(v))
            .ok_or_else(|| format!("{}: expected one X, X.Y or X.Y.Z version", source()))?;
        let start = version.as_ptr() as usize - file.text.as_ptr() as usize;
        Ok((version.to_owned(), file.cited(start..start + version.len())))
    }

    fn version<'a>(&self, text: &'a str) -> Option<&'a str> {
        let Some(tool) = &self.tool else {
            return Some(text.trim());
        };
        let mut rows = text.lines().filter_map(|line| {
            let mut words = line.split('#').next()?.split_whitespace();
            (words.next()? == tool).then_some(words)
        });
        let mut row = rows.next()?;
        let version = row.next()?;
        (row.next().is_none() && rows.next().is_none()).then_some(version)
    }
}
