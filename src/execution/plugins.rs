//! Plugin check sequencing, evidence grounding, and completion ownership.
use super::run_results::{
    ArtifactAccumulator, ArtifactReport, Diagnostic, Failure, Fragment, RunReport,
};
use crate::execution::fix;
use crate::{
    artifacts::{
        evidence::{self},
        prose::ProseView,
    },
    plugins::{Cancellation, Host, protocol},
};
use futures_util::{StreamExt, stream};
use serde_json::Value;
use std::path::{Path, PathBuf};
// An envelope failure invalidates the response; item failures preserve siblings.
type RuleFindings = Result<Vec<Result<Diagnostic, String>>, String>;

/// Result of applying a rule's fixes to one artifact to a fixed point (ADR 0019).
/// The source is never written here; the caller decides whether to write it or
/// present it as a dry-run diff.
#[derive(Debug)]
pub struct FixOutcome {
    /// Input path the fixes were computed against.
    pub path: PathBuf,
    /// Source before any fix was applied.
    pub original: String,
    /// Source after fixes reached a fixed point.
    pub fixed: String,
    /// Number of passes that changed the text.
    pub passes: usize,
    /// Why the fixed-point loop stopped.
    pub stop: fix::Stop,
    /// Findings surviving on the final (fixed) source; these still gate the run.
    pub report: ArtifactReport,
}

impl FixOutcome {
    /// Whether applying fixes changed the source.
    #[must_use]
    pub fn changed(&self) -> bool {
        self.original != self.fixed
    }
}

impl Host {
    /// Evaluate a fully preflighted selection, retaining independent successes.
    /// Planning reads neither artifacts nor worker code.
    ///
    /// # Errors
    /// Returns configuration/applicability failures before reading any input.
    /// Runtime failures are recorded in the returned report with an error gate.
    pub async fn run(
        &self,
        paths: &[PathBuf],
        selected: &[String],
        planning: bool,
        cancellation: &Cancellation,
    ) -> Result<RunReport, String> {
        self.inspect(paths, selected)?;
        let shared_sources = if planning {
            crate::plugins::SourceCache::default()
        } else {
            self.capture_references()
        };
        let memory = std::sync::Arc::new(tokio::sync::Semaphore::new(
            shared_sources.remaining_mib() as usize,
        ));
        let artifacts = stream::iter(paths)
            .map(|path| {
                self.run_artifact(
                    path,
                    selected,
                    planning,
                    &shared_sources,
                    &memory,
                    cancellation,
                )
            })
            .buffered(self.jobs())
            .collect::<Vec<_>>()
            .await
            .into_iter()
            .collect::<Result<Vec<_>, _>>()?;
        Ok(super::run_results::RunReport::new(artifacts, planning))
    }
    #[allow(clippy::too_many_arguments, reason = "shared run context")]
    async fn run_artifact(
        &self,
        path: &Path,
        selected: &[String],
        planning: bool,
        shared_sources: &crate::plugins::SourceCache,
        memory: &std::sync::Arc<tokio::sync::Semaphore>,
        cancellation: &Cancellation,
    ) -> Result<ArtifactReport, String> {
        let rules = self.effective(path, selected)?;
        let identity = if planning {
            Ok(String::new())
        } else {
            self.implementation_revision(&[path.to_path_buf()], selected, cancellation)
        };
        let mut artifact = self
            .artifact_accumulator(path, &rules, &identity)?
            .with_finding_policy(self.builtin_finding_policy(&rules)?);
        if planning {
            return Ok(artifact.finish());
        }
        if cancellation.cancelled() {
            fail(&mut artifact, "input", "cancelled".into());
            return Ok(artifact.finish());
        }
        let mut facts = crate::plugins::FactCache::default();
        facts.sources = shared_sources.clone();
        facts.memory = Some(std::sync::Arc::clone(memory));
        let (reservation, maximum) = match facts
            .sources
            .reserve_primary(path, memory, cancellation)
            .await
        {
            Ok(reservation) => reservation,
            Err(error) => {
                fail(&mut artifact, "input", error);
                return Ok(artifact.finish());
            }
        };
        match facts.sources.capture_bounded(path, maximum) {
            Err(error) => fail(&mut artifact, "input", error),
            Ok(captured) => {
                artifact.capture_snapshot(captured.snapshot.clone());
                let results = self
                    .check_rules(path, captured.text().ok(), &rules, &mut facts, cancellation)
                    .await;
                collect_results(&mut artifact, results);
            }
        }
        let report = finish_artifact(
            artifact,
            facts,
            &identity,
            &self.implementation_revision(&[path.to_path_buf()], selected, cancellation),
        );
        drop(reservation);
        Ok(report)
    }

    fn artifact_accumulator(
        &self,
        path: &Path,
        rules: &std::collections::BTreeMap<String, Value>,
        identity: &Result<String, String>,
    ) -> Result<ArtifactAccumulator, String> {
        Ok(ArtifactAccumulator::new(
            path.display().to_string(),
            self.evaluation_revision(rules, identity.as_deref().unwrap_or("unidentified"))?,
            rules.keys().cloned().collect(),
        ))
    }

    fn builtin_finding_policy(
        &self,
        rules: &std::collections::BTreeMap<String, Value>,
    ) -> Result<crate::finding_management::FindingPolicy, String> {
        Ok(self
            .combined_builtin_config(rules)?
            .map(|config| config.finding_policy(&self.registry))
            .unwrap_or_default())
    }

    // Evaluate built-ins together so suppression consumption is shared.
    fn combined_builtin_config(
        &self,
        rules: &std::collections::BTreeMap<String, Value>,
    ) -> Result<Option<crate::config::Config>, String> {
        let mut combined: Option<crate::config::Config> = None;
        for (id, options) in rules
            .iter()
            .filter(|(id, _)| id.starts_with("omnicaliber/"))
        {
            let config = self.builtin_config(id, options)?;
            let target = combined.get_or_insert_with(|| crate::config::Config {
                rules: std::collections::BTreeMap::default(),
                structured: config.structured.clone(),
                ..Default::default()
            });
            target.rules.extend(config.rules);
        }
        Ok(combined)
    }

    #[allow(clippy::too_many_arguments, reason = "shared execution inputs")]
    async fn check_native(
        &self,
        path: &Path,
        source: &str,
        format: &str,
        config: &crate::config::Config,
        provider: Option<&crate::decisions::OpenRouter>,
        facts: &mut crate::plugins::FactCache,
        cancellation: &Cancellation,
    ) -> Result<RunReport, String> {
        if self.comment_adapter(path)? {
            match self
                .cached_comments(path, source, facts, cancellation)
                .await
            {
                Ok(extraction) => {
                    let mut report = super::comments::lint(
                        &self.registry,
                        source,
                        &extraction,
                        config,
                        super::Services {
                            provider,
                            #[cfg(not(target_arch = "wasm32"))]
                            urls: self.urls.as_deref(),
                        },
                        None,
                        cancellation,
                    )
                    .await?;
                    report.apply_policy(&config.finding_policy(&self.registry));
                    Ok(report)
                }
                Err(error) => Err(error),
            }
        } else {
            super::builtin::check(
                &self.registry,
                format,
                source,
                config,
                super::Services {
                    provider,
                    #[cfg(not(target_arch = "wasm32"))]
                    urls: self.urls.as_deref(),
                },
                cancellation,
            )
            .await
        }
    }

    async fn check_rules(
        &self,
        path: &Path,
        source: Option<&str>,
        rules: &std::collections::BTreeMap<String, Value>,
        facts: &mut crate::plugins::FactCache,
        cancellation: &Cancellation,
    ) -> (Vec<(String, RuleFindings)>, Option<RunReport>) {
        let mut prose = None;
        let mut results = Vec::new();
        let native_config = match self.combined_builtin_config(rules) {
            Ok(config) => config,
            Err(error) => {
                return (
                    rules
                        .keys()
                        .map(|id| (id.clone(), Err(error.clone())))
                        .collect(),
                    None,
                );
            }
        };
        let provider = source.and_then(|source| self.builtin_provider(path, source, cancellation));
        let native = if cancellation.cancelled() {
            Err("cancelled".to_owned())
        } else if native_config.is_some() && source.is_none() {
            Err("built-in checks require UTF-8".into())
        } else if let (Some(config), Some(source)) = (native_config, source) {
            match self.format(path) {
                Ok(format) => {
                    self.check_native(
                        path,
                        source,
                        &format,
                        &config,
                        provider.as_ref(),
                        facts,
                        cancellation,
                    )
                    .await
                }
                Err(error) => Err(error),
            }
        } else {
            Ok(RunReport::new(Vec::new(), false))
        };
        for (id, options) in rules {
            let result = if id.starts_with("omnicaliber/") {
                if let Some(source) = source {
                    record_primary(facts, id, path, source);
                }
                native
                    .as_ref()
                    .map(|native| super::builtin::for_rule(native, id))
                    .map_err(Clone::clone)
            } else if cancellation.cancelled() {
                Err("cancelled".into())
            } else {
                match self
                    .prepare_rule_facts(id, path, source, facts, options, cancellation)
                    .await
                {
                    Err(error) => Err(error),
                    Ok(Some(prepared)) => self
                        .check_fact_inputs(id, options, &prepared, cancellation)
                        .await
                        .map(|(findings, outcomes)| {
                            facts.outcomes.extend(outcomes);
                            findings
                                .into_iter()
                                .map(|finding| {
                                    finding.and_then(|finding| {
                                        fact_diagnostic(id, finding, self.rule_producer(id)?)
                                    })
                                })
                                .collect()
                        }),
                    Ok(None) if source.is_none() => Err("prose checks require UTF-8".into()),
                    Ok(None) => {
                        let source = source.unwrap_or_default();
                        record_primary(facts, id, path, source);
                        if prose.is_none() {
                            prose =
                                Some(self.worker_prose(path, source, facts, cancellation).await);
                        }
                        match &prose {
                            Some(Ok((prose, errors))) => self
                                .check(id, options, source, prose, cancellation)
                                .await
                                .map(|findings| {
                                    findings
                                        .into_iter()
                                        .map(Ok)
                                        .chain(errors.iter().cloned().map(Err))
                                        .collect()
                                }),
                            Some(Err(error)) => Err(error.clone()),
                            None => Err("prose extraction was not attempted".into()),
                        }
                    }
                }
            };
            results.push((id.clone(), result));
        }
        (results, native.ok())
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
                    .map(|span| super::capture::fragment(source, span))
                    .collect::<Result<Vec<_>, String>>()?;
                let fix = Self::map_fix(prose, finding.fix)?;
                Ok(Diagnostic {
                    producer: self.rule_producer(id)?,
                    rule_id: id.into(),
                    check_id: None,
                    severity: crate::severity::Severity::Error,
                    confidence: None,
                    accepted: false,
                    low_confidence: false,
                    origin: None,
                    related: Vec::new(),
                    frequency: None,
                    message: finding.message,
                    fragments,
                    fix,
                })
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

    /// Run the selected rules over an in-memory source string and return their
    /// diagnostics. Mirrors [`Self::run`]'s per-rule loop for one artifact, but
    /// against a caller-held source so the fix loop can re-check edited text
    /// without touching disk.
    async fn check_source(
        &self,
        path: &Path,
        source: &str,
        selected: &[String],
        cancellation: &Cancellation,
    ) -> Result<ArtifactReport, String> {
        let rules = self.effective(path, selected)?;
        let identity = self.implementation_revision(&[path.to_path_buf()], selected, cancellation);
        let mut artifact = self
            .artifact_accumulator(path, &rules, &identity)?
            .with_finding_policy(self.builtin_finding_policy(&rules)?);
        artifact.capture_snapshot(evidence::Snapshot::new(source.as_bytes()));
        let mut facts = crate::plugins::FactCache::default();
        facts.sources = self.capture_references();
        facts.sources.set_primary(path, source)?;
        let results = self
            .check_rules(path, Some(source), &rules, &mut facts, cancellation)
            .await;
        collect_results(&mut artifact, results);
        Ok(finish_artifact(
            artifact,
            facts,
            &identity,
            &self.implementation_revision(&[path.to_path_buf()], selected, cancellation),
        ))
    }

    /// Apply the selected rules' fixes to one artifact to a fixed point at the
    /// requested tier (ADR 0019). Re-checks the edited text after each pass so the
    /// validation oracle is re-analysis, and reports the findings that survive.
    /// Never writes to disk; the caller writes [`FixOutcome::fixed`] or shows it.
    ///
    /// # Errors
    /// Returns preflight, input, adapter, or rule-execution failures.
    pub async fn fix(
        &self,
        path: &Path,
        selected: &[String],
        tier: fix::Tier,
        cancellation: &Cancellation,
    ) -> Result<FixOutcome, String> {
        self.inspect(std::slice::from_ref(&path.to_path_buf()), selected)?;
        let original = self.capture_references().capture(path)?.text()?.to_owned();
        let mut source = original.clone();
        let mut session = fix::Session::new(&source);
        let (report, stop) = loop {
            let report = self
                .check_source(path, &source, selected, cancellation)
                .await?;
            if !report.failures().is_empty() {
                break (report, fix::Stop::Incomplete);
            }
            let fixes: Vec<fix::Fix> = report
                .findings()
                .iter()
                .filter_map(|d| d.fix.clone())
                .collect();
            match session.step(&source, &fixes, tier) {
                fix::Step::Applied(next) => source = next,
                fix::Step::Done(stop) => break (report, stop),
            }
        };
        Ok(FixOutcome {
            path: path.to_path_buf(),
            original,
            fixed: source,
            passes: session.passes(),
            stop,
            report,
        })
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
                context_occurrences: crate::artifacts::text::normalized_occurrences(
                    source,
                    &source[fact.span.clone()],
                ),
                context_span: 0..fact.span.len(),
                span: fact.span,
                line: position.line,
                column: position.column,
            })
        })
        .collect::<Result<_, String>>()?;
    Ok(Diagnostic {
        producer,
        rule_id: id.into(),
        check_id: None,
        severity: crate::severity::Severity::Error,
        confidence: None,
        accepted: false,
        low_confidence: false,
        origin: None,
        related: Vec::new(),
        frequency: None,
        message: finding.message,
        fragments,
        fix: None,
    })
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

fn collect_results(
    artifact: &mut ArtifactAccumulator,
    (results, native): (Vec<(String, RuleFindings)>, Option<RunReport>),
) {
    if let Some(native) = native {
        for captured in native.artifacts() {
            artifact.extend_execution_errors(captured.execution_errors().iter().cloned());
            artifact.extend_claim_analyses(captured.claim_analyses().iter().cloned());
        }
    }
    for (id, result) in results {
        match result {
            Ok(findings) => {
                artifact.record(&id, findings);
            }
            Err(error) => fail(artifact, &id, error),
        }
    }
}

fn finish_artifact(
    mut artifact: ArtifactAccumulator,
    facts: crate::plugins::FactCache,
    before: &Result<String, String>,
    after: &Result<String, String>,
) -> ArtifactReport {
    if let Some(error) = implementation_failure(before, after) {
        fail(&mut artifact, "implementation", error);
    }
    artifact.set_dependencies(
        facts.producer_semantics(artifact.semantics()),
        facts.dependencies,
        facts.outcomes,
    );
    artifact.finish()
}

fn implementation_failure(
    before: &Result<String, String>,
    after: &Result<String, String>,
) -> Option<String> {
    match (before, after) {
        (Err(error), _) | (_, Err(error)) => Some(error.clone()),
        (Ok(before), Ok(after)) if before != after => Some(
            "worker or extractor changed during evaluation; reload and refresh required".into(),
        ),
        _ => None,
    }
}

fn fail(artifact: &mut ArtifactAccumulator, extension: &str, message: String) {
    artifact.fail(Failure {
        extension: extension.into(),
        message,
    });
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
        use crate::execution::run_results::{Completion, Gate};
        use crate::finding_management::{FindingMode, Presentation, baseline::Baseline};
        use crate::severity::Severity;
        let registry =
            crate::rule_definition::Registry::new([crate::rule_definition::Descriptor::of::<
                VisualPolicy,
            >()])
            .unwrap();
        let directory = tempfile::tempdir().unwrap();
        let config_path = directory.path().join("policy.json");
        std::fs::write(&config_path, serde_json::json!({
            "protocol": 1,
            "rules": {"omnicaliber/test-visual-policy": {"severity": "error", "confidence_threshold": 0.8}}
        }).to_string()).unwrap();
        let host = Host::load(&registry, &config_path).unwrap();
        let rules = host
            .effective(&directory.path().join("input.md"), &[])
            .unwrap();
        let policy = host
            .combined_builtin_config(&rules)
            .unwrap()
            .unwrap()
            .finding_policy(&registry);
        let finding = crate::execution::Finding {
            rule_id: crate::rule_id::RuleId::from_static("omnicaliber/test-visual-policy"),
            check_id: None,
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
        let mut capture = ArtifactAccumulator::new(
            "input.svg".into(),
            "test".into(),
            vec![diagnostic.rule_id.clone()],
        )
        .with_finding_policy(host.builtin_finding_policy(&rules).unwrap());
        capture.record("omnicaliber/test-visual-policy", [Ok(diagnostic)]);
        let mut report = RunReport::new(vec![capture.finish()], false);
        assert_eq!(report.gate(), document.gate);
        assert_eq!(report.gate(), Gate::Clean);
        Baseline::from_report(&report)
            .unwrap()
            .apply(&mut report)
            .unwrap();
        assert!(!report.artifacts()[0].findings()[0].accepted);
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
