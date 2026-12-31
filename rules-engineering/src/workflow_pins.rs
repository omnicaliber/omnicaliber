//! Compare each selected action input with its project's runtime pin.
use omnicaliber_core::{
    artifacts::structured::{Document, StructuredData},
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

use super::version_pins::release;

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
    /// Exact checkout path to a text file containing one X.Y.Z version.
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
        Some("Match each configured workflow input to the project's exact runtime version.");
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
                    "Each matching YAML step needs the input. For actions/setup-node, node-version-file can name the configured single-version file.",
                    "Each action must appear across the selected YAML files. Set require_match to false for partial runs that may omit it.",
                    "Omit tool for a file containing just one X.Y.Z release. Expressions and version ranges leave the check incomplete.",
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
            semantics: "2".into(),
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
            if !pin.action.contains('/')
                || !pin.action.split('/').all(name)
                || !name(&pin.input)
                || pin.tool.as_deref().is_some_and(|tool| !name(tool))
                || !seen.insert((
                    pin.action.to_ascii_lowercase(),
                    pin.input.to_ascii_lowercase(),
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
        let mut found = false;
        for (key, value) in inputs {
            let reference = self.action.eq_ignore_ascii_case("actions/setup-node")
                && self.input.eq_ignore_ascii_case("node-version")
                && key.eq_ignore_ascii_case("node-version-file");
            if !reference && !key.eq_ignore_ascii_case(&self.input) {
                continue;
            }
            found = true;
            let pointer = format!("{step_path}/with/{}", pointer_key(key));
            let span = doc.location(&pointer);
            if reference {
                if self.tool.is_some() || value.as_str() != Some(&self.file) {
                    report.errors.push(
                        ExecutionError::from(format!(
                            "{key} must name the single-version file {:?}",
                            self.file
                        ))
                        .at(span),
                    );
                } else if let Err(error) = cached.get_or_insert_with(|| self.read(files)) {
                    report.errors.push(linked_error(error, span));
                }
            } else if let Some(actual) = value.as_str().filter(|s| release(s)) {
                let result = cached.get_or_insert_with(|| self.read(files));
                self.compare(actual, span, result, report);
            } else {
                report.errors.push(
                    ExecutionError::from(format!(
                        "expected an exact X.Y.Z version for {key} at {pointer}"
                    ))
                    .at(span),
                );
            }
        }
        if !found {
            self.missing(doc, step_path, report);
        }
    }

    fn missing(&self, doc: &Document<'_>, path: &str, report: &mut CheckResult) {
        report.errors.push(
            ExecutionError::from(format!("{} requires with.{}", self.action, self.input))
                .at(doc.location(&format!("{path}/uses"))),
        );
    }

    fn compare(
        &self,
        actual: &str,
        span: std::ops::Range<usize>,
        expected: &ProjectVersion,
        report: &mut CheckResult,
    ) {
        match expected {
            Ok((version, related)) if version != actual => report.findings.push(Finding {
                rule_id: omnicaliber_core::rule_id::RuleId::from_static(RULE),
                finding_code: Some("mismatch".into()),
                reference_type: None,
                structured: None,
                message: format!(
                    "{} sets {} to {actual}. Use {version} from {}.",
                    self.action, self.input, self.file
                ),
                span,
                related: vec![related.clone()],
                frequency: None,
                confidence: None,
                fix: None,
            }),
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
            .filter(|v| release(v))
            .ok_or_else(|| format!("{}: expected one exact X.Y.Z version", source()))?;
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
