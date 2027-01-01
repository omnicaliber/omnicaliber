//! Machine-readable renderings of a whole run's reportable findings.
//!
//! The built-in runner streams text per file, but a document format (JSON or
//! SARIF) is one document for the run. Both serialize the combined report. Format
//! selection is a pure view: it never changes which rules run, the baseline, or
//! the exit code, matching the display-filter discipline of `--min-severity`.
//!
//! See the machine-readable output survey
//! and [ADR 0032](../../docs/decisions/0032-machine-readable-output.md).

use omnicaliber_core::execution::run_results::{CommandReport, Condition, OutcomeStatus, Producer};
use omnicaliber_core::rule_definition::{Metadata, markdown_text};
use omnicaliber_core::rules::catalog::RuleDoc;
use serde_json::{Value, json};

/// Serialization chosen for the run's findings. Text is the human default and is
/// rendered elsewhere, per file; JSON and SARIF are aggregated here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum OutputFormat {
    /// Human-readable diagnostics, streamed per file (the existing reporter).
    #[default]
    Text,
    /// A stable, versioned omnicaliber JSON document.
    Json,
    /// SARIF 2.1.0, for GitHub code scanning and CI dashboards.
    Sarif,
}

impl OutputFormat {
    /// Whether findings are buffered into one document rather than streamed as
    /// text. JSON and SARIF both emit a single value for the whole run.
    pub(crate) const fn is_aggregate(self) -> bool {
        matches!(self, Self::Json | Self::Sarif)
    }
}

/// A rule's documentation, with `text` applied to each field.
fn help(docs: RuleDoc, text: impl Fn(&str) -> String) -> String {
    let mut help = format!(
        "Trigger: {}\n\nWhy it matters: {}\n\nHow to address it: {}",
        text(docs.summary),
        text(docs.rationale),
        text(docs.fix)
    );
    if !docs.limitations.is_empty() {
        // Markdown needs the blank line before a list.
        help.push_str("\n\nLimitations:\n");
        for limitation in docs.limitations {
            help.push_str("\n- ");
            help.push_str(&text(limitation));
        }
    }
    help
}

/// Text detail selected by `--verbose`.
pub(crate) const fn detail(verbose: bool) -> omnicaliber_core::reporting::Detail {
    if verbose {
        omnicaliber_core::reporting::Detail::Evidence
    } else {
        omnicaliber_core::reporting::Detail::Readable
    }
}

fn sarif_rule_descriptor(id: &str, builtin: Option<&Metadata>) -> Value {
    let mut descriptor = json!({"id": id});
    if let Some(rule) = builtin {
        let docs = rule.docs();
        descriptor["shortDescription"] = json!({"text": docs.summary});
        descriptor["help"] = json!({"text": help(docs, str::to_owned)});
        if let Some(url) = rule.documentation_url() {
            // GitHub code scanning shows `help.markdown` and ignores `helpUri`.
            descriptor["help"]["markdown"] = json!(format!(
                "{}\n\n[Rule documentation]({url})",
                help(docs, markdown_text)
            ));
            descriptor["helpUri"] = json!(url);
        }
    }
    descriptor
}

/// Add producer details to verbose text output.
pub(crate) fn write_producers(
    output: &mut dyn std::io::Write,
    report: &omnicaliber_core::execution::run_results::RunReport,
    filter: omnicaliber_core::reporting::FindingFilter,
) -> std::io::Result<()> {
    for artifact in report.artifacts() {
        for finding in artifact
            .findings()
            .iter()
            .filter(|f| !f.accepted() && filter.includes(f))
        {
            write!(
                output,
                "{}: {}: producer: {}",
                omnicaliber_core::reporting::escape_line(artifact.path()),
                finding.rule_id,
                finding.producer.runner()
            )?;
            if let Producer::Worker { name, version } = &finding.producer {
                write!(output, " {name}@{version}")?;
            }
            writeln!(output)?;
        }
    }
    Ok(())
}

pub(crate) fn write_run(
    format: OutputFormat,
    output: &mut dyn std::io::Write,
    report: &omnicaliber_core::execution::run_results::RunReport,
    filter: omnicaliber_core::reporting::FindingFilter,
    component: Option<&Value>,
    coverage: Option<&crate::rule_coverage::Summary>,
) -> std::io::Result<()> {
    // Callers render text themselves, with `--verbose`, and pass JSON or SARIF.
    if format == OutputFormat::Text {
        return omnicaliber_core::reporting::write_run(output, report, filter, detail(false));
    }
    let mut ordered = report.clone();
    ordered.sort_artifacts_by_path();
    let report = &ordered;
    if format == OutputFormat::Json {
        #[derive(serde::Serialize)]
        struct IndexedReport {
            finding_artifacts: Vec<usize>,
            #[serde(flatten)]
            document: Value,
        }
        let mut document = filter.project(report).map_err(std::io::Error::other)?;
        if let Some(component) = component {
            document["component"] = component.clone();
        }
        if let Some(rows) = coverage {
            document["rule_coverage"] =
                serde_json::to_value(rows).map_err(std::io::Error::other)?;
        }
        let finding_artifacts = report
            .artifacts()
            .iter()
            .enumerate()
            .filter(|(_, file)| {
                file.findings()
                    .iter()
                    .any(|finding| filter.includes(finding))
            })
            .map(|(index, _)| index)
            .collect();
        serde_json::to_writer_pretty(
            &mut *output,
            &IndexedReport {
                finding_artifacts,
                document,
            },
        )
        .map_err(std::io::Error::other)?;
    } else {
        write_sarif(output, report, filter, component)?;
    }
    writeln!(output)
}

fn write_sarif(
    output: &mut dyn std::io::Write,
    report: &omnicaliber_core::execution::run_results::RunReport,
    filter: omnicaliber_core::reporting::FindingFilter,
    component: Option<&Value>,
) -> std::io::Result<()> {
    let mut rule_ids: Vec<&str> = Vec::new();
    for finding in report
        .artifacts()
        .iter()
        .flat_map(omnicaliber_core::execution::run_results::ArtifactReport::findings)
        .filter(|finding| !finding.accepted() && filter.includes(finding))
    {
        if !matches!(finding.producer, Producer::Worker { .. })
            && !rule_ids.contains(&finding.rule_id.as_str())
        {
            rule_ids.push(&finding.rule_id);
        }
    }
    let registry = crate::composition::registry().map_err(std::io::Error::other)?;
    let rules: Vec<_> = rule_ids
        .iter()
        .map(|id| {
            sarif_rule_descriptor(
                id,
                registry
                    .get(id)
                    .map(omnicaliber_core::rule_definition::Descriptor::metadata),
            )
        })
        .collect();
    let mut extensions = Vec::new();
    let mut results = Vec::new();
    for artifact in report.artifacts() {
        for finding in artifact
            .findings()
            .iter()
            .filter(|f| !f.accepted() && filter.includes(f))
        {
            let rule_index = rule_ids.iter().position(|id| finding.rule_id == *id);
            results.push(
                run_result(finding, artifact.path(), rule_index, &mut extensions)
                    .map_err(std::io::Error::other)?,
            );
        }
    }
    let notifications: Vec<_> = report.artifacts().iter().flat_map(|artifact| {
            let failures = artifact.failures().iter().map(|failure| {
                let level = match failure.status {
                    omnicaliber_core::execution::run_results::OutcomeStatus::Failed => "error",
                    omnicaliber_core::execution::run_results::OutcomeStatus::Inconclusive => "warning",
                };
                json!({"level": level, "message": {"text": format!("{}: {}: {failure}", failure.anchor(artifact.path()), failure.subject)}})
            });
            let unresolved = artifact.unresolved().into_iter().map(|unresolved| {
                let level = match unresolved.status {
                    OutcomeStatus::Failed => "error",
                    OutcomeStatus::Inconclusive => "warning",
                };
                json!({"level": level, "message": {"text": format!("{}: {}", artifact.path(), unresolved.message)}})
            });
            let skips = artifact.skipped().iter().map(|skip| {
                json!({"level": "note", "message": {"text": format!("{}: skipped {}: {}", artifact.path(), skip.rule, skip.reason)}})
            });
            let unread = artifact.unread().iter().map(|unread| {
                json!({"level": "note", "message": {"text": unread.describe(artifact.path())},
                    "locations": [{"physicalLocation": {"artifactLocation": {"uri": artifact.path()},
                        "region": {"byteOffset": unread.location.span.start, "byteLength": unread.location.span.len(),
                            "startLine": unread.location.line}}}]})
            });
            failures.chain(unresolved).chain(skips).chain(unread).collect::<Vec<_>>()
        }).chain(report.file_sets().iter().flat_map(|record| {
            record.failures.iter().map(|failure| {
                json!({"level": "error", "message": {"text": format!("{}: {failure}", record.rule)}})
            })
        })).collect();
    let (configuration, command) = command_notifications(report);
    let execution: Vec<Value> = command.into_iter().chain(notifications).collect();
    let succeeded = report.completion()
        == omnicaliber_core::execution::run_results::Completion::Complete
        && !report.command_failed();
    let mut document = json!({"version": "2.1.0", "$schema": "https://json.schemastore.org/sarif-2.1.0.json", "runs": [{
        "tool": {"driver": {"name": "omnicaliber", "version": env!("CARGO_PKG_VERSION"), "rules": rules}, "extensions": extensions}, "results": results,
        "invocations": [{"executionSuccessful": succeeded,
            "toolExecutionNotifications": execution,
            "toolConfigurationNotifications": configuration}],
        "properties": {"completion": report.completion(), "gate": report.gate()}
    }]});
    if let Some(component) = component {
        document["runs"][0]["properties"]["component"] = component.clone();
    }
    serde_json::to_writer_pretty(output, &document).map_err(std::io::Error::other)
}

/// The command's notifications in SARIF's two groups: those for whoever
/// maintains the configuration, then those about the run.
fn command_notifications(
    report: &omnicaliber_core::execution::run_results::RunReport,
) -> (Vec<Value>, Vec<Value>) {
    let (mut configuration, mut execution) = (Vec::new(), Vec::new());
    for notification in report
        .command()
        .into_iter()
        .flat_map(CommandReport::notifications)
    {
        let mut properties = json!(notification.condition);
        let kind = properties
            .as_object_mut()
            .and_then(|fields| fields.remove("kind"));
        let value = json!({
            "level": notification.level,
            "message": {"text": notification.message},
            "descriptor": {"id": kind},
            "properties": properties,
        });
        match notification.condition {
            Condition::UnmatchedOverride { .. } => configuration.push(value),
            Condition::NoApplicableRule { .. }
            | Condition::RuleCoverage { .. }
            | Condition::DiscoveryError
            | Condition::SkippedSymlink { .. }
            | Condition::RedundantPath { .. }
            | Condition::Interrupted
            | Condition::BaselineNotGenerated => execution.push(value),
        }
    }
    (configuration, execution)
}

fn run_result(
    finding: &omnicaliber_core::execution::run_results::Diagnostic,
    path: &str,
    rule_index: Option<usize>,
    extensions: &mut Vec<Extension>,
) -> Result<Value, String> {
    let locations: Vec<_> = finding
        .fragments()
        .iter()
        .map(|fragment| run_location(fragment, path))
        .collect();
    let mut detail = json!(finding);
    if let Some(object) = detail.as_object_mut() {
        object.remove("producer");
    }
    let mut result = json!({
        "ruleId": finding.rule_id,
        "kind": "fail",
        "level": finding.severity().sarif_level(),
        "message": {"text": finding.message},
        "locations": locations.first().into_iter().collect::<Vec<_>>(),
        "relatedLocations": locations.iter().skip(1).collect::<Vec<_>>(),
        "partialFingerprints": {"omnicaliberEvidence/v1": omnicaliber_core::finding_management::baseline::diagnostic_digest(finding)?},
        "properties": {"finding": detail, "runner": finding.producer.runner()},
    });
    if let Producer::Worker { name, version } = &finding.producer {
        let (component, rule) = extension_rule(extensions, name, version, &finding.rule_id);
        result["rule"] = json!({"id": finding.rule_id, "index": rule, "toolComponent": {"name": name, "index": component}});
    } else {
        result["ruleIndex"] = json!(rule_index);
    }
    if let Some(confidence) = finding.confidence {
        result["rank"] = json!(confidence * 100.0);
        result["properties"]["confidence"] = json!(confidence);
    }
    Ok(result)
}

#[derive(serde::Serialize)]
struct Extension {
    name: String,
    version: String,
    rules: Vec<Value>,
}

fn extension_rule(
    extensions: &mut Vec<Extension>,
    name: &str,
    version: &str,
    id: &str,
) -> (usize, usize) {
    let component = extensions
        .iter()
        .position(|entry| entry.name == name && entry.version == version)
        .unwrap_or_else(|| {
            extensions.push(Extension {
                name: name.into(),
                version: version.into(),
                rules: Vec::new(),
            });
            extensions.len() - 1
        });
    let rules = &mut extensions[component].rules;
    let rule = rules
        .iter()
        .position(|rule| rule["id"] == id)
        .unwrap_or_else(|| {
            rules.push(sarif_rule_descriptor(id, None));
            rules.len() - 1
        });
    (component, rule)
}

fn run_location(
    fragment: &omnicaliber_core::execution::run_results::Fragment,
    path: &str,
) -> Value {
    use omnicaliber_core::artifacts::evidence::{Location, Precision, RepresentationKind};
    let mut location = json!({"physicalLocation": {"artifactLocation": {
        "uri": fragment.path.as_deref().unwrap_or(path)}}});
    if fragment.evidence.representation().kind() == RepresentationKind::Source
        && fragment.evidence.precision() != Precision::WholeArtifact
    {
        location["physicalLocation"]["region"] = json!({"byteOffset": fragment.span.start,
            "byteLength": fragment.span.len(), "startLine": fragment.line});
    } else {
        location["properties"] = json!({"evidence": fragment.evidence});
        location["logicalLocations"] = json!(
            fragment
                .evidence
                .locations()
                .iter()
                .filter_map(|l| match l {
                    Location::DerivedNode { node, .. } =>
                        Some(json!({"fullyQualifiedName": node.pointer})),
                    _ => None,
                })
                .collect::<Vec<_>>()
        );
    }
    location
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test fixtures and assertions")]
    use super::*;

    use omnicaliber_core::{Severity, execution::run_results::*, rule_id::RuleId};

    fn report(ids: &[&str]) -> RunReport {
        report_with(ids, |_| Producer::Builtin)
    }

    fn report_with(ids: &[&str], producer: impl Fn(&str) -> Producer) -> RunReport {
        let selected: Vec<RuleId> = ids
            .iter()
            .map(|id| RuleId::new(id).unwrap())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        let mut artifact = omnicaliber_core::execution::run_results::ArtifactAccumulator::new(
            "example.md".into(),
            "source-check-v1",
            selected.clone(),
        );
        artifact.capture_snapshot(omnicaliber_core::artifacts::evidence::Snapshot::new(
            b"example",
        ));
        let findings: Vec<_> = ids
            .iter()
            .map(|id| {
                Diagnostic::new(
                    producer(id),
                    RuleId::new(id).unwrap(),
                    "Example finding",
                    vec![omnicaliber_core::execution::capture::fragment("example", 0..1).unwrap()],
                )
                .unwrap()
                .with_severity(Severity::Warning)
            })
            .collect();
        for id in selected {
            artifact.record(
                &id,
                findings
                    .iter()
                    .filter(|finding| finding.rule_id == id)
                    .cloned()
                    .map(Ok),
            );
        }
        RunReport::new(vec![artifact.finish()], false)
    }

    #[test]
    fn producers_are_metadata_and_workers_use_extension_rules() {
        use omnicaliber_core::finding_management::baseline::Baseline;
        let ids = [
            "omnicaliber/no-em-dash",
            "example/one",
            "example/two",
            "other/one",
            "example/one",
        ];
        let plain = report(&ids);
        let attributed = report_with(&ids, |id| match id.split('/').next().unwrap() {
            "omnicaliber" => Producer::Builtin,
            name => Producer::Worker {
                name: name.into(),
                version: "1.2.3".into(),
            },
        });
        assert_eq!(
            serde_json::to_value(Baseline::from_report(&plain).unwrap()).unwrap(),
            serde_json::to_value(Baseline::from_report(&attributed).unwrap()).unwrap()
        );
        let document = render_run(&attributed);
        let run = &document["runs"][0];
        assert_eq!(run["tool"]["driver"]["rules"].as_array().unwrap().len(), 1);
        let extensions = run["tool"]["extensions"].as_array().unwrap();
        assert_eq!(extensions.len(), 2);
        for result in run["results"].as_array().unwrap() {
            if result["properties"]["runner"] == "worker" {
                assert!(result.get("ruleIndex").is_none());
                let reference = &result["rule"];
                let extension = &extensions[usize::try_from(
                    reference["toolComponent"]["index"].as_u64().unwrap(),
                )
                .unwrap()];
                let rule = &extension["rules"]
                    [usize::try_from(reference["index"].as_u64().unwrap()).unwrap()];
                assert_eq!(rule["id"], result["ruleId"]);
                assert_eq!(extension["version"], "1.2.3");
                assert!(result["properties"]["finding"].get("producer").is_none());
            }
        }
        let plain_sarif = render_run(&plain);
        for (before, after) in plain_sarif["runs"][0]["results"]
            .as_array()
            .unwrap()
            .iter()
            .zip(run["results"].as_array().unwrap())
        {
            assert_eq!(before["partialFingerprints"], after["partialFingerprints"]);
        }
        let json = serde_json::to_value(&attributed).unwrap();
        assert_eq!(
            json["artifacts"][0]["findings"][1]["producer"]["runner"],
            "worker"
        );
    }

    fn render_run(report: &RunReport) -> Value {
        let mut bytes = Vec::new();
        write_run(
            OutputFormat::Sarif,
            &mut bytes,
            report,
            omnicaliber_core::reporting::FindingFilter::default(),
            None,
            None,
        )
        .unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    fn assert_references(document: &Value, count: usize) {
        let run = &document["runs"][0];
        let rules = run["tool"]["driver"]["rules"].as_array().unwrap();
        assert_eq!(rules.len(), count);
        for result in run["results"].as_array().unwrap() {
            let index = usize::try_from(result["ruleIndex"].as_u64().unwrap()).unwrap();
            assert_eq!(result["ruleId"], rules[index]["id"]);
        }
    }

    #[test]
    fn derived_nodes_never_become_original_file_byte_ranges() {
        use omnicaliber_core::artifacts::{
            evidence::Snapshot,
            mapped_text::{MappedText, NodeLocation},
            text::TextSource,
        };
        let mut mapped = MappedText::new(Snapshot::new(b"docx package"), "provider-v1".into());
        mapped.push(
            "example",
            NodeLocation {
                pointer: "/document/nodes/2".into(),
                node_id: "node".into(),
                story: "body".into(),
                ordinal: 3,
                headings: vec![],
                cell: None,
                cell_extent: None,
                approximate_page: Some(1),
            },
        );
        let mut finding = report(&["example/check"]).artifacts()[0].findings()[0].clone();
        finding.fragments_mut()[0].evidence = mapped.resolve_evidence(0..1).unwrap();
        let mut artifact = omnicaliber_core::execution::run_results::ArtifactAccumulator::new(
            "example.docx".into(),
            "test",
            vec![finding.rule_id.clone()],
        );
        artifact.record(&finding.rule_id.clone(), [Ok(finding)]);
        let report = RunReport::new(vec![artifact.finish()], false);
        let json = render_run(&report);
        let location = &json["runs"][0]["results"][0]["locations"][0];
        assert!(location["physicalLocation"].get("region").is_none());
        assert_eq!(
            location["logicalLocations"][0]["fullyQualifiedName"],
            "/document/nodes/2"
        );
        let mut text = Vec::new();
        omnicaliber_core::reporting::write_run(
            &mut text,
            &report,
            omnicaliber_core::reporting::FindingFilter::default(),
            omnicaliber_core::reporting::Detail::Readable,
        )
        .unwrap();
        let text = String::from_utf8(text).unwrap();
        assert!(text.contains("example.docx: node /document/nodes/2"));
        assert!(!text.contains("example.docx:1:1"));
    }

    #[test]
    fn sarif_catalog_descriptors_retain_help() {
        let registry = crate::composition::registry().unwrap();
        for descriptor in registry.definitions() {
            let rule = descriptor.metadata();
            let shared = render_run(&report(&[rule.id(), rule.id()]));
            assert_references(&shared, 1);
            let descriptor = &shared["runs"][0]["tool"]["driver"]["rules"][0];
            assert_eq!(descriptor["shortDescription"]["text"], rule.docs().summary);
            let help = descriptor["help"]["text"].as_str().unwrap();
            let docs = rule.docs();
            for text in [docs.summary, docs.rationale, docs.fix]
                .into_iter()
                .chain(docs.limitations.iter().copied())
            {
                assert!(help.contains(text));
            }
            let name = rule.id().strip_prefix("omnicaliber/").unwrap();
            let url = format!("https://www.omnicaliber.com/reference/rules/#omnicaliber{name}");
            assert_eq!(descriptor["helpUri"], url);
            let markdown = descriptor["help"]["markdown"].as_str().unwrap();
            assert!(markdown.contains(&markdown_text(docs.fix)), "{markdown}");
            assert!(markdown.ends_with(&format!("({url})")), "{markdown}");
        }
    }

    #[test]
    fn sarif_unknown_and_custom_rules_keep_their_identity() {
        let shared = render_run(&report(&[
            "custom/no-em-dash",
            "omnicaliber/no-em-dash",
            "omnicaliber/unknown",
            "custom/no-em-dash",
        ]));
        for (document, count) in [(shared, 3)] {
            assert_references(&document, count);
            for descriptor in document["runs"][0]["tool"]["driver"]["rules"]
                .as_array()
                .unwrap()
            {
                if descriptor["id"] == "omnicaliber/no-em-dash" {
                    assert!(descriptor.get("help").is_some());
                } else {
                    assert_eq!(descriptor.as_object().unwrap().len(), 1);
                }
            }
        }
    }

    #[test]
    fn sarif_empty_and_accepted_runs_have_no_descriptors() {
        assert_references(&render_run(&report(&[])), 0);
        let mut accepted = report(&["omnicaliber/no-em-dash"]);
        omnicaliber_core::finding_management::baseline::Baseline::from_report(&accepted)
            .unwrap()
            .apply(&mut accepted)
            .unwrap();
        let document = render_run(&accepted);
        assert_references(&document, 0);
        assert_eq!(document["runs"][0]["results"], json!([]));
    }

    #[test]
    fn sarif_partial_runs_keep_findings_and_failures() {
        let mut partial = report(&["omnicaliber/no-em-dash"]);
        let artifact = partial
            .into_artifacts()
            .remove(0)
            .with_failure(Failure::rule(
                RuleId::new("custom/check").unwrap(),
                "failed",
            ));
        partial = RunReport::new(vec![artifact], false);
        let document = render_run(&partial);
        assert_references(&document, 1);
        let run = &document["runs"][0];
        assert_eq!(run["results"].as_array().unwrap().len(), 1);
        assert_eq!(run["invocations"][0]["executionSuccessful"], false);
        assert_eq!(
            run["invocations"][0]["toolExecutionNotifications"][0]["message"]["text"],
            "example.md: custom/check: failed"
        );
    }

    /// Checks without a cancellation point can all finish after Ctrl-C, so the
    /// artifacts alone can't show the failure.
    #[test]
    fn sarif_interrupted_run_fails_when_every_check_finished() {
        let mut interrupted = report(&[]);
        interrupted.set_command(vec![Notification {
            level: NotificationLevel::Error,
            message: "the run was interrupted".into(),
            condition: Condition::Interrupted,
        }]);
        assert_eq!(interrupted.completion(), Completion::Complete);
        assert_eq!(interrupted.exit_code(), 2);
        let invocation = &render_run(&interrupted)["runs"][0]["invocations"][0];
        assert_eq!(invocation["executionSuccessful"], false);
        assert_eq!(
            invocation["toolExecutionNotifications"][0]["descriptor"]["id"],
            "interrupted"
        );
        assert_eq!(invocation["toolConfigurationNotifications"], json!([]));
    }

    #[test]
    fn embedded_image_findings_keep_parent_provenance_without_text_coordinates()
    -> std::io::Result<()> {
        use omnicaliber_core::{
            artifacts::{evidence::Snapshot, image::BoundingBox},
            visual::VisualFinding,
        };
        let visual = VisualFinding {
            snapshot: Snapshot::new(b"normalized PNG"),
            rule_id: omnicaliber_core::rule_id::RuleId::from_static(
                "omnicaliber/image-pie-chart-decision-model",
            ),
            finding_code: "pie_chart",
            description: "Review the pie chart".into(),
            probability: 0.95,
            bounds: BoundingBox {
                x: 0,
                y: 0,
                width: 20,
                height: 10,
            },
        };
        let image =
            crate::OcrBackend::recognize(&crate::tests::RecognizedText, b"normalized PNG", "eng")
                .and_then(|document| document.with_snapshot(b"normalized PNG", "test OCR"))
                .map_err(std::io::Error::other)?;
        let raw = omnicaliber_core::execution::Finding {
            rule_id: visual.rule_id,
            finding_code: Some(visual.finding_code.into()),
            reference_type: None,
            structured: None,
            message: "review image".into(),
            span: 0..1,
            related: vec![],
            frequency: None,
            confidence: Some(visual.probability),
            fix: None,
        };
        let mut finding =
            omnicaliber_core::execution::capture::diagnostic_for(&image, &raw, Severity::Warning)
                .map_err(std::io::Error::other)?;
        finding.origin = Some(
            json!({"parent": Snapshot::new(b"original PDF"), "location": {"kind":"pdf", "page":2, "image":0}, "image":visual.snapshot}),
        );
        let mut artifact =
            ArtifactAccumulator::new("report.pdf".into(), "test", vec![finding.rule_id.clone()]);
        artifact.record(&finding.rule_id.clone(), [Ok(finding)]);
        let report = RunReport::new(vec![artifact.finish()], false);
        let mut bytes = Vec::new();
        write_run(
            OutputFormat::Json,
            &mut bytes,
            &report,
            omnicaliber_core::reporting::FindingFilter::default(),
            None,
            None,
        )?;
        let document: Value = serde_json::from_slice(&bytes)?;
        assert_eq!(document["artifacts"][0]["path"], "report.pdf");
        let record = &document["artifacts"][0]["findings"][0];
        assert_eq!(record["origin"]["location"]["page"], 2);
        assert!(record.get("line").is_none());
        assert!(record.get("span").is_none());
        assert_ne!(record["origin"]["parent"], record["origin"]["image"]);
        let sarif = render_run(&report);
        assert!(
            sarif["runs"][0]["results"][0]["locations"][0]["physicalLocation"]
                .get("region")
                .is_none()
        );
        Ok(())
    }
}
