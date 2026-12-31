//! Compare each selected action input with its project's runtime pin.
use omnicaliber_core::{
    artifacts::structured::{Document, StructuredData},
    execution::{
        ExecutionError, Finding, RelatedLocation,
        linked_source::{Linked, LinkedFiles, MAX_LINKED_FILES, is_plain_text_peer},
        rule_executor::PreparedLinkedSource,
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
                    "Checks explicit inputs in YAML steps and jobs.*.steps. A step without the input makes no declaration.",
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
            semantics: "1".into(),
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
        Ok(PreparedLinkedSource(Arc::new(
            move |file, files, suppressions| {
                let mut report = CheckResult::default();
                if file.format == Format::Yaml {
                    match Document::parse_yaml(file.source) {
                        Ok(doc) => options.check(&doc, files, &mut report),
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
    fn check(&self, doc: &Document<'_>, files: &dyn LinkedFiles, report: &mut CheckResult) {
        let mut groups = vec![(doc.value(), String::new())];
        if let Some(jobs) = doc.value().get("jobs").and_then(Value::as_object) {
            groups.extend(
                jobs.iter()
                    .map(|(name, job)| (job, format!("/jobs/{}", pointer_key(name)))),
            );
        }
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
                let Some(inputs) = step.get("with") else {
                    continue;
                };
                let path = format!("{path}/steps/{index}/with");
                for (pin, cached) in self
                    .pins
                    .iter()
                    .zip(&mut expected)
                    .filter(|(p, _)| p.action.eq_ignore_ascii_case(action))
                {
                    let Some(inputs) = inputs.as_object() else {
                        report.errors.push(
                            ExecutionError::from("expected action inputs in a mapping")
                                .at(doc.location(&path)),
                        );
                        break;
                    };
                    for (key, value) in inputs
                        .iter()
                        .filter(|(k, _)| k.eq_ignore_ascii_case(&pin.input))
                    {
                        let span = doc.location(&format!("{path}/{}", pointer_key(key)));
                        let Some(actual) = value.as_str().filter(|s| release(s)) else {
                            report.errors.push(
                                ExecutionError::from(format!(
                                    "expected an exact X.Y.Z version for {key} at {path}/{key}"
                                ))
                                .at(span),
                            );
                            continue;
                        };
                        let result = cached.get_or_insert_with(|| pin.read(files));
                        pin.compare(actual, span, result, report);
                    }
                }
            }
        }
        if report.errors.is_empty() && expected.iter().all(Option::is_none) {
            files.report_empty_targets("no selected workflow input");
        }
    }
}

impl Pin {
    fn compare(
        &self,
        actual: &str,
        span: std::ops::Range<usize>,
        expected: &Result<(String, RelatedLocation), String>,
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
            Err(error) => report
                .errors
                .push(ExecutionError::from(error.clone()).at(span)),
        }
    }

    fn read(&self, files: &dyn LinkedFiles) -> Result<(String, RelatedLocation), String> {
        let file = match files.read(&self.file) {
            Linked::Found(file) => file,
            failure => {
                return Err(format!(
                    "cannot read project version from {}: {failure:?}",
                    self.file
                ));
            }
        };
        let version = self
            .version(&file.text)
            .filter(|v| release(v))
            .ok_or_else(|| {
                format!(
                    "expected one exact X.Y.Z version for {} in {}",
                    self.tool.as_deref().unwrap_or(&self.input),
                    self.file
                )
            })?;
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
