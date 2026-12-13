//! Runs one worker rule on captured content and grounds its findings in evidence.
use super::run_results::{
    ArtifactAccumulator, ArtifactReport, Diagnostic, Failure, FailureSubject, Fragment,
};
use crate::execution::fix;
use crate::{
    artifacts::{
        evidence::{self},
        prose::ProseView,
    },
    config::Config,
    plugins::{Cancellation, Host, protocol},
};
use serde_json::Value;
use std::path::Path;
// An envelope failure invalidates the response; item failures preserve siblings.
pub(super) type RuleFindings = Result<Vec<Result<Diagnostic, String>>, String>;
/// A file's prose for worker rules, with the extraction errors beside it.
pub(super) type WorkerProse = Result<(ProseView, Vec<String>), String>;

impl Host {
    pub(super) fn artifact_accumulator(
        &self,
        name: String,
        path: &Path,
        config: &Config,
        cancellation: &Cancellation,
    ) -> Result<ArtifactAccumulator, String> {
        Ok(
            ArtifactAccumulator::select(name, "worker-rules", config.rules.keys())
                .with_identities(self.evaluation_identities(path, config, cancellation)?),
        )
    }

    /// Run one worker rule on captured content. `prose` keeps the file's prose
    /// view between rules.
    pub(super) async fn check_worker_rule(
        &self,
        id: &str,
        settings: &crate::config::RuleConfig,
        (path, source): (&Path, Option<&str>),
        facts: &mut crate::plugins::FactCache,
        prose: &mut Option<WorkerProse>,
        cancellation: &Cancellation,
    ) -> RuleFindings {
        if cancellation.cancelled() {
            return Err("cancelled".into());
        }
        let options = &settings.options;
        if let Some(prepared) = self
            .prepare_rule_facts(id, path, source, facts, settings, cancellation)
            .await?
        {
            let (findings, outcomes) = self
                .check_fact_inputs(id, options, &prepared, cancellation)
                .await?;
            facts.outcomes.extend(outcomes);
            return Ok(findings
                .into_iter()
                .map(|finding| {
                    finding
                        .and_then(|finding| fact_diagnostic(id, finding, self.rule_producer(id)?))
                })
                .collect());
        }
        let source = source.ok_or("prose checks require UTF-8")?;
        record_primary(facts, id, path, source);
        if prose.is_none() {
            *prose = Some(self.worker_prose(path, source, facts, cancellation).await);
        }
        let (view, errors) = prose
            .as_ref()
            .ok_or("prose extraction was not attempted")?
            .as_ref()
            .map_err(Clone::clone)?;
        let findings = self.check(id, options, source, view, cancellation).await?;
        Ok(findings
            .into_iter()
            .map(Ok)
            .chain(errors.iter().cloned().map(Err))
            .collect())
    }

    async fn check(
        &self,
        id: &str,
        options: &Value,
        source: &str,
        prose: &ProseView,
        cancellation: &Cancellation,
    ) -> Result<Vec<Diagnostic>, String> {
        let findings = self
            .check_worker(id, options, source, prose, cancellation)
            .await?;
        let captured = super::capture::Fragments::new(source);
        findings
            .into_iter()
            .map(|finding| {
                let start = usize::try_from(finding.span.start)
                    .map_err(|_| format!("{id}: span offset overflow"))?;
                let end = usize::try_from(finding.span.end)
                    .map_err(|_| format!("{id}: span offset overflow"))?;
                let occurrence = prose
                    .occurrence(start..end)
                    .map_err(|e| format!("{id}: invalid finding mapping: {e}"))?;
                let fragments = occurrence
                    .spans
                    .into_iter()
                    .map(|span| captured.capture(span))
                    .collect::<Result<Vec<_>, String>>()?;
                let fix = Self::map_fix(prose, finding.fix)?;
                let mut diagnostic = Diagnostic::new(
                    self.rule_producer(id)?,
                    crate::rule_id::RuleId::new(id)?,
                    finding.message,
                    fragments,
                )?;
                diagnostic.fix = fix;
                Ok(diagnostic)
            })
            .collect()
    }

    /// Remap a worker-declared fix from analyzed-representation spans to original
    /// source spans (ADR 0019). Each edit, including a zero-width insertion, is
    /// mapped by [`ProseView::edit_target`], which yields a byte-exact source
    /// range or nothing. A fix is dropped (returns `Ok(None)`) when any edit has
    /// no such target, since an edit must address source bytes and must not
    /// overwrite more than the worker intended. Only a span-offset overflow is a
    /// hard error.
    fn map_fix(
        prose: &ProseView,
        declared: Option<protocol::Fix>,
    ) -> Result<Option<fix::Fix>, String> {
        let Some(declared) = declared else {
            return Ok(None);
        };
        let mut edits = Vec::with_capacity(declared.edits.len());
        for edit in declared.edits {
            let start = usize::try_from(edit.span.start)
                .map_err(|_| "fix span offset overflow".to_owned())?;
            let end = usize::try_from(edit.span.end)
                .map_err(|_| "fix span offset overflow".to_owned())?;
            let Some(span) = prose.edit_target(start..end) else {
                return Ok(None);
            };
            edits.push(fix::Edit {
                span,
                replacement: edit.replacement,
            });
        }
        Ok(Some(fix::Fix {
            safety: match declared.safety {
                protocol::FixSafety::Safe => fix::FixSafety::Safe,
                protocol::FixSafety::Unsafe => fix::FixSafety::Unsafe,
                protocol::FixSafety::Display => fix::FixSafety::Display,
            },
            edits,
        }))
    }
}
pub(super) fn fact_diagnostic(
    id: &str,
    finding: crate::plugins::FactDiagnostic,
    producer: super::run_results::Producer,
) -> Result<Diagnostic, String> {
    let fragments = finding
        .evidence
        .into_iter()
        .map(|fact| {
            let captured = fact
                .source
                .ok_or("fact evidence lacks its captured source")?;
            let source = if let Some(mapped) = &fact.mapped {
                mapped.artifact.source()
            } else {
                captured.text()?
            };
            let index = fact
                .mapped
                .as_ref()
                .map_or(&captured.index, |mapped| &mapped.index);
            let position = index
                .position(source, fact.span.start)
                .ok_or("invalid fact position")?;
            let mut evidence = if let Some(mapped) = &fact.mapped {
                mapped.artifact.resolve_evidence(fact.span.clone())?
            } else {
                captured.index.evidence(source, fact.span.clone())?
            };
            if evidence.representation().original() != &captured.snapshot {
                return Err("fact evidence original identity mismatch".into());
            }
            if fact
                .structured
                .as_ref()
                .is_some_and(|address| address.coarse)
            {
                evidence.coarse();
            }
            Ok(Fragment {
                path: Some(captured.path.display().to_string()),
                source: fact.role,
                evidence,
                structured: fact.structured,
                excerpt: source[fact.span.clone()].into(),
                context: source[fact.span.clone()].into(),
                context_occurrences: index.occurrences(source, &source[fact.span.clone()]),
                context_span: 0..fact.span.len(),
                span: fact.span,
                line: position.line,
                column: position.column,
            })
        })
        .collect::<Result<_, String>>()?;
    Diagnostic::new(
        producer,
        crate::rule_id::RuleId::new(id)?,
        finding.message,
        fragments,
    )
}

fn record_primary(facts: &mut crate::plugins::FactCache, id: &str, path: &Path, source: &str) {
    facts.dependencies.entry(id.into()).or_default().insert(
        "primary".into(),
        super::run_results::InputSource {
            evaluation: None,
            source: "primary".into(),
            path: path.display().to_string(),
            snapshot: Some(evidence::Snapshot::new(source.as_bytes())),
            error: None,
        },
    );
}

pub(super) fn collect_results(
    artifact: &mut ArtifactAccumulator,
    results: Vec<(String, RuleFindings)>,
) {
    for (id, result) in results {
        // Plugin registration composes owner/name from validated parts, so a
        // malformed identity here is a host defect, kept as a selection failure.
        let id = match crate::rule_id::RuleId::new(&id) {
            Ok(id) => id,
            Err(error) => {
                fail(artifact, FailureSubject::Selection, error);
                continue;
            }
        };
        match result {
            Ok(findings) => artifact.record(&id, findings),
            Err(error) => artifact.fail(Failure::rule(id, error)),
        }
    }
}

type Revisions = std::collections::BTreeMap<String, Result<String, String>>;

pub(super) fn finish_artifact(
    mut artifact: ArtifactAccumulator,
    facts: crate::plugins::FactCache,
    before: &Revisions,
    after: &Revisions,
) -> ArtifactReport {
    for (id, before) in before {
        let error = match (before, after.get(id)) {
            (Err(error), _) | (_, Some(Err(error))) => error.clone(),
            (Ok(before), Some(Ok(after))) if before == after => continue,
            _ => {
                "worker or extractor changed during evaluation; reload and refresh required".into()
            }
        };
        // Selection already reported any malformed identity.
        let Ok(id) = crate::rule_id::RuleId::new(id) else {
            continue;
        };
        // A missing program can't start or be identified, and one message is enough.
        // Other failures don't explain why a program can't be identified.
        if artifact.failures_of(&id).any(|failure| {
            failure == error || failure.starts_with(crate::adapter_process::CANNOT_START)
        }) {
            continue;
        }
        artifact.fail(Failure::rule(id, error));
    }
    artifact.set_dependencies(facts.dependencies, facts.outcomes);
    artifact.finish()
}

fn fail(artifact: &mut ArtifactAccumulator, stage: FailureSubject, message: String) {
    artifact.fail(Failure::stage(stage, message));
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test fixtures")]
mod tests {
    use super::*;
    use crate::artifacts::prose::ProseBuilder;
    use crate::plugins::protocol::{Edit, Fix, FixSafety, Span};

    #[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
    #[serde(deny_unknown_fields)]
    struct FixtureOptions {}
    struct VisualPolicy;
    impl crate::rule_definition::RuleDefinition for VisualPolicy {
        type Options = FixtureOptions;
        type Prepared = super::super::rule_executor::PreparedAsyncSvg;
        fn metadata() -> crate::rule_definition::Metadata {
            crate::rule_definition::Metadata {
                id: crate::rule_id::RuleId::from_static("omnicaliber/test-visual-policy"),
                docs: crate::rules::catalog::RuleDoc {
                    summary: "A captured visual test.",
                    rationale: "Check policy application.",
                    fix: "Review the evidence.",
                    limitations: &[],
                },
                analysis: crate::rules::catalog::Analysis::SvgPixels,
                requires_provider: true,
                needs_decision_model: false,
                requires_web_grounding: false,
                severity: crate::severity::Severity::Warning,
                locality: crate::rules::Locality::Document,
                fix_safety: None,
                confidence_threshold: Some(0.8),
                supports_confidence_threshold: true,
                available_in_browser: false,
                supports_comment_bodies: false,
                semantics: "fixture-v1".into(),
            }
        }
        fn validate(_: &mut FixtureOptions) -> Result<(), String> {
            Ok(())
        }
        fn prepare(_: FixtureOptions) -> Result<Self::Prepared, String> {
            Ok(super::super::rule_executor::PreparedAsyncSvg(
                std::sync::Arc::new(|_, _, _| {
                    Box::pin(async { crate::rules::CheckResult::default() })
                }),
            ))
        }
    }

    #[test]
    fn builtin_policies_use_captured_rule_ids() {
        use crate::execution::run_results::{Completion, Gate, RunReport};
        use crate::finding_management::{FindingMode, Presentation, baseline::Baseline};
        use crate::severity::Severity;
        let registry =
            crate::rule_definition::Registry::new([crate::rule_definition::Descriptor::of::<
                VisualPolicy,
            >()])
            .unwrap();
        let directory = tempfile::tempdir().unwrap();
        let config_path = directory.path().join("omnicaliber.json");
        std::fs::write(&config_path, serde_json::json!({
            "rules": {"omnicaliber/test-visual-policy": {"severity": "error", "confidence_threshold": 0.8}}
        }).to_string()).unwrap();
        let host = Host::load(&registry, &config_path).unwrap();
        let config = host
            .file_settings(Some(&directory.path().join("input.md")))
            .unwrap();
        let policy = config.finding_policy(&registry);
        let finding = crate::execution::Finding {
            rule_id: crate::rule_id::RuleId::from_static("omnicaliber/test-visual-policy"),
            finding_code: None,
            structured: None,
            message: "overlap".into(),
            span: 0..1,
            related: vec![],
            frequency: None,
            confidence: Some(0.7),
            fix: None,
        };
        let document = policy.finalize(
            [(
                &finding,
                finding.rule_id.as_str(),
                finding.confidence,
                false,
            )],
            Presentation {
                min_severity: Severity::Info,
                show_low_confidence: false,
            },
            Completion::Complete,
            FindingMode::Report,
        );
        let diagnostic =
            super::super::capture::diagnostic("x", &finding, policy.severity(&finding.rule_id))
                .unwrap();
        let mut capture =
            ArtifactAccumulator::new("input.svg".into(), "test", vec![diagnostic.rule_id.clone()])
                .with_finding_policy(config.finding_policy(&registry));
        capture.record(
            &crate::rule_id::RuleId::from_static("omnicaliber/test-visual-policy"),
            [Ok(diagnostic)],
        );
        let mut report = RunReport::new(vec![capture.finish()], false);
        assert_eq!(report.gate(), document.gate);
        assert_eq!(report.gate(), Gate::Clean);
        Baseline::from_report(&report)
            .unwrap()
            .apply(&mut report)
            .unwrap();
        assert!(!report.artifacts()[0].findings()[0].accepted());
    }

    fn declared(edits: &[(u64, u64, &str)]) -> Fix {
        Fix {
            safety: FixSafety::Safe,
            edits: edits
                .iter()
                .map(|&(start, end, replacement)| Edit {
                    span: Span { end, start },
                    replacement: replacement.into(),
                })
                .collect(),
        }
    }

    /// "ab" and "cd" map byte-for-byte; the entity is a two-char non-literal
    /// fragment backed by source bytes 2..7.
    fn prose() -> ProseView {
        let mut builder = ProseBuilder::new("ab&amp;cd");
        builder.push("ab", 0..2).unwrap();
        builder.push("XY", 2..7).unwrap();
        builder.push("cd", 7..9).unwrap();
        builder.finish()
    }

    #[test]
    fn maps_a_worker_insertion_to_a_source_point() {
        let fix = Host::map_fix(&prose(), Some(declared(&[(0, 0, "Z")])))
            .unwrap()
            .unwrap();
        assert_eq!(
            fix.edits,
            vec![fix::Edit {
                span: 0..0,
                replacement: "Z".into()
            }]
        );
    }

    #[test]
    fn maps_a_literal_replacement_to_its_source_span() {
        let fix = Host::map_fix(&prose(), Some(declared(&[(0, 2, "AB")])))
            .unwrap()
            .unwrap();
        assert_eq!(
            fix.edits,
            vec![fix::Edit {
                span: 0..2,
                replacement: "AB".into()
            }]
        );
    }

    #[test]
    fn drops_a_fix_landing_inside_a_non_literal_fragment() {
        // Prose range 2..3 covers only "X" of the two-char entity, so the edit has
        // no byte-exact source target and the fix is dropped, keeping the finding.
        assert_eq!(
            Host::map_fix(&prose(), Some(declared(&[(2, 3, "z")]))).unwrap(),
            None
        );
    }

    #[test]
    fn one_unmappable_edit_drops_the_whole_atomic_fix() {
        assert_eq!(
            Host::map_fix(&prose(), Some(declared(&[(0, 2, "AB"), (2, 3, "z")]))).unwrap(),
            None
        );
    }
}
