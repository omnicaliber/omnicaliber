//! Native rules over managed inputs, with shared grounding and completion.
pub mod structured;
use super::run_results::{ArtifactAccumulator, Failure, RunReport, TargetOutcome};
use crate::artifacts::evidence::Snapshot;
use crate::plugins::facts::{FactDiagnostic, PreparedFacts};
use crate::plugins::{Cancellation, FactCache, Host};
use std::{collections::BTreeMap, path::Path, sync::Arc};

/// An evidence reference issued by one prepared input. Fields cannot be forged.
#[derive(Clone, Debug)]
pub struct EvidenceRef {
    input: String,
    identity: String,
    fact: String,
    invocation: Arc<()>,
}

/// One mapped passage and its supporting evidence.
#[derive(Clone, Debug)]
pub struct Segment {
    text: String,
    confidence: Option<f64>,
    evidence: EvidenceRef,
}
impl Segment {
    /// Text in the captured analysis representation.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }
    /// Extractor confidence; absent means unassessed.
    #[must_use]
    pub fn confidence(&self) -> Option<f64> {
        self.confidence
    }
    /// Retain this reference when reporting a finding.
    #[must_use]
    pub fn evidence(&self) -> EvidenceRef {
        self.evidence.clone()
    }
}

/// An immutable named mapped-prose input. Extraction gaps remain in the report.
pub struct ProseInput {
    segments: Vec<Segment>,
    snapshot: Snapshot,
    identity: String,
    format: String,
    complete: bool,
}
impl ProseInput {
    /// Original captured byte identity, separate from the derived representation.
    #[must_use]
    pub fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }
    /// Digest of the projection, extraction configuration, and source binding.
    #[must_use]
    pub fn identity(&self) -> &str {
        &self.identity
    }
    /// Source format, with audio extensions grouped as `audio`.
    #[must_use]
    pub fn format(&self) -> &str {
        &self.format
    }
    /// Whether extraction reported no gaps. This does not establish policy success.
    #[must_use]
    pub fn complete(&self) -> bool {
        self.complete
    }
    /// Ordered passages with original evidence mappings.
    #[must_use]
    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    fn new(
        name: &str,
        facts: &PreparedFacts,
        invocation: &Arc<()>,
        snapshot: Snapshot,
    ) -> Result<Self, String> {
        let (format, passages) = facts.prose()?;
        let segments = passages
            .iter()
            .map(|passage| Segment {
                text: passage.text.clone(),
                confidence: passage.confidence,
                evidence: EvidenceRef {
                    input: name.into(),
                    identity: facts.identity().into(),
                    fact: passage.id.clone(),
                    invocation: Arc::clone(invocation),
                },
            })
            .collect();
        Ok(Self {
            segments,
            snapshot,
            identity: facts.identity().into(),
            format: format.into(),
            complete: facts.complete(),
        })
    }
}

/// One native rule evaluation. Finalization preserves findings alongside failures.
pub struct NativeCheck<I> {
    inputs: BTreeMap<String, I>,
    facts: BTreeMap<String, Arc<PreparedFacts>>,
    report: ArtifactAccumulator,
    cancellation: Cancellation,
    invocation: Arc<()>,
    evidence_bytes: usize,
}
/// A native check over mapped prose.
pub type ProseCheck = NativeCheck<ProseInput>;

impl Host {
    /// Capture named prose requests using configured source roles and extractors.
    /// Requests map rule-local input names to policy source roles, including `primary`.
    /// Preparation failures stay in the returned check; successful siblings remain usable.
    ///
    /// # Errors
    /// Rejects invalid rule/input names, empty requests, or more than 32 inputs.
    pub async fn prepare_prose_check(
        &self,
        rule: &str,
        path: &Path,
        requests: &BTreeMap<String, String>,
        cancellation: &Cancellation,
    ) -> Result<ProseCheck, String> {
        let requests = requests
            .iter()
            .map(|(name, role)| {
                (
                    name.clone(),
                    crate::config::plugins::FactInput {
                        records: None,
                        graph: None,
                        capability: "omnicaliber/mapped-prose@1".into(),
                        source: role.clone(),
                        fields: BTreeMap::new(),
                    },
                )
            })
            .collect();
        self.prepare_native_check(rule, path, &requests, cancellation, ProseInput::new)
            .await
    }

    async fn prepare_native_check<I>(
        &self,
        rule: &str,
        path: &Path,
        requests: &BTreeMap<String, crate::config::plugins::FactInput>,
        cancellation: &Cancellation,
        convert: impl Fn(&str, &PreparedFacts, &Arc<()>, Snapshot) -> Result<I, String>,
    ) -> Result<NativeCheck<I>, String> {
        let (owner, name) = rule
            .split_once('/')
            .ok_or("native rule requires owner/name")?;
        crate::config::plugins::identity(owner)?;
        crate::config::plugins::identity(name)?;
        if requests.is_empty() || requests.len() > 32 {
            return Err("native check requires 1 to 32 named inputs".into());
        }
        for (name, input) in requests {
            crate::config::plugins::identity(name)?;
            crate::config::plugins::identity(&input.source)?;
            self.source_path(path, &input.source)?;
        }
        let mut check = NativeCheck::new(rule, path, cancellation);
        if cancellation.cancelled() {
            check.fail("cancelled");
            return Ok(check);
        }
        let mut cache = FactCache::default();
        cache.sources = self.capture_references();
        // Reserve all original buffers before derived inputs share the remainder.
        if requests.values().any(|input| input.source == "primary") {
            let _ = cache.sources.primary(path, None);
        }
        let mut dependencies = BTreeMap::new();
        let mut input_bytes = 0_usize;
        for (name, input) in requests {
            let prepared = self
                .prepare_declared_inputs(
                    rule,
                    path,
                    None,
                    &mut cache,
                    (BTreeMap::from([(name.clone(), input.clone())]), None),
                    cancellation,
                )
                .await;
            if let Some(current) = cache.dependencies.remove(rule) {
                dependencies.extend(current);
            }
            if input.records.is_some()
                && let Ok(prepared) = &prepared
            {
                for error in prepared
                    .extraction_errors()
                    .into_iter()
                    .filter_map(Result::err)
                {
                    check.fail(error);
                }
            }
            match prepared.and_then(|prepared| {
                let facts = prepared.inputs.get(name).ok_or("missing prepared input")?;
                input_bytes = input_bytes.saturating_add(facts.serialized_bytes());
                if input_bytes > 8 * 1_048_576 {
                    return Err("native inputs exceed 8 MiB".into());
                }
                check.facts.insert(name.clone(), Arc::clone(facts));
                convert(
                    name,
                    facts,
                    &check.invocation,
                    dependencies
                        .get(name)
                        .and_then(|input| input.snapshot.clone())
                        .ok_or("missing captured snapshot")?,
                )
            }) {
                Ok(input) => {
                    check.inputs.insert(name.clone(), input);
                }
                Err(error) => {
                    if let Some(dependency) = dependencies.get_mut(name) {
                        dependency.error = Some(error.clone());
                    }
                    check.fail(format!("{name}: {error}"));
                }
            }
        }
        if let Some(snapshot) = dependencies
            .values()
            .find(|input| input.source == "primary")
            .and_then(|input| input.snapshot.clone())
        {
            check.report.capture_snapshot(snapshot);
        }
        check.report.set_dependencies(
            rule.into(),
            BTreeMap::from([(rule.into(), dependencies)]),
            cache.outcomes,
        );
        Ok(check)
    }
}
impl<I> NativeCheck<I> {
    fn new(rule: &str, path: &Path, cancellation: &Cancellation) -> Self {
        Self {
            facts: BTreeMap::new(),
            inputs: BTreeMap::new(),
            cancellation: cancellation.clone(),
            invocation: Arc::new(()),
            evidence_bytes: 0,
            report: ArtifactAccumulator::new(
                path.display().to_string(),
                rule.into(),
                vec![rule.into()],
            ),
        }
    }

    /// Retrieve a successfully prepared input.
    /// # Errors
    /// Missing or failed inputs cannot be treated as empty data.
    pub fn input(&self, name: &str) -> Result<&I, String> {
        self.inputs
            .get(name)
            .ok_or_else(|| format!("unavailable native input {name}"))
    }
    /// Extraction and evaluation gaps retained so far.
    #[must_use]
    pub fn outcomes(&self) -> &[TargetOutcome] {
        self.report.outcomes()
    }
    /// Record a failed operation without discarding findings already reported.
    pub fn fail(&mut self, message: impl Into<String>) {
        let message = message.into();
        if !self
            .report
            .failures()
            .iter()
            .any(|failure| failure.message == message)
        {
            self.report.fail(Failure {
                extension: self.report.selected()[0].clone(),
                message,
            });
        }
    }
    fn resolve(
        &self,
        reference: &EvidenceRef,
    ) -> Result<crate::plugins::facts::FactEvidence, String> {
        if !Arc::ptr_eq(&self.invocation, &reference.invocation) {
            return Err("evidence belongs to another invocation".into());
        }
        let input = self
            .facts
            .get(&reference.input)
            .ok_or("unavailable evidence input")?;
        if input.identity() != reference.identity {
            return Err("input projection identity mismatch".into());
        }
        input
            .evidence()
            .get(&reference.fact)
            .cloned()
            .ok_or_else(|| "unknown or absent fact evidence".into())
    }
    /// Ground a positive finding. Invalid references become failures in the report.
    /// Partial inputs may support positive findings about observed facts.
    pub fn finding(&mut self, message: impl Into<String>, references: &[EvidenceRef]) {
        let result = (|| {
            if references.is_empty() {
                return Err("finding requires evidence".into());
            }
            let evidence = references
                .iter()
                .map(|reference| self.resolve(reference))
                .collect::<Result<Vec<_>, String>>()?;
            self.evidence_bytes = self
                .evidence_bytes
                .saturating_add(evidence.iter().map(|fact| fact.span.len()).sum::<usize>());
            if self.evidence_bytes > 8 * 1_048_576 {
                return Err("rule evidence excerpts exceed 8 MiB".into());
            }
            super::plugins::fact_diagnostic(
                &self.report.selected()[0],
                FactDiagnostic {
                    message: message.into(),
                    evidence,
                },
                super::run_results::Producer::Native,
            )
        })();
        match result {
            Ok(finding) => {
                let id = self.report.selected()[0].clone();
                self.report.push_finding(&id, finding);
            }
            Err(error) => self.fail(error),
        }
    }
    /// Report absence only for an evidenced target and complete declared inputs.
    /// Every requested input is conservatively part of this check's dependency scope.
    pub fn absence(&mut self, message: impl Into<String>, target: &EvidenceRef) {
        if self.report.failures().is_empty()
            && self.report.outcomes().is_empty()
            && self.facts.values().all(|input| input.complete())
        {
            self.finding(message, std::slice::from_ref(target));
        } else {
            self.inconclusive(target, "absence requires complete declared inputs");
        }
    }
    /// Retain an inconclusive judgment for a registered fact.
    pub fn inconclusive(&mut self, target: &EvidenceRef, reason: impl Into<String>) {
        let reason = reason.into();
        if let Err(error) = self.resolve(target) {
            self.fail(error);
            return;
        }
        if reason.trim().is_empty() {
            self.fail("outcome requires a reason");
            return;
        }
        self.report.record_outcome(TargetOutcome {
            rule: self.report.selected()[0].clone(),
            input: target.input.clone(),
            target: target.fact.clone(),
            status: "inconclusive".into(),
            reason,
        });
    }
    /// Use the host's existing metered decision provider with captured dependencies.
    /// # Errors
    /// Missing services, cancellation, budget/provider failures, and planning remain errors.
    pub async fn decide(
        &mut self,
        host: &Host,
        state: serde_json::Value,
        questions: &BTreeMap<String, crate::decisions::NoulQuestion>,
    ) -> Result<BTreeMap<String, f64>, String> {
        let result: Result<BTreeMap<String, f64>, String> = async {
            if self.cancellation.cancelled() {
                return Err("cancelled".into());
            }
            let models = host
                .models
                .as_ref()
                .ok_or("native check requires host model services")?;
            let mut context = crate::accounting::RequestContext::new(
                self.report.path(),
                &self.report.selected()[0],
            );
            for (name, input) in &self.report.inputs()[&self.report.selected()[0]] {
                let snapshot = input
                    .snapshot
                    .as_ref()
                    .ok_or("model dependency was not captured")?;
                context.sources.insert(
                    name.clone(),
                    crate::accounting::context::SourceSnapshot {
                        role: input.source.clone(),
                        path: input.path.clone(),
                        digest: snapshot.digest().into(),
                        byte_length: snapshot.byte_length() as u64,
                    },
                );
            }
            let provider = models
                .provider
                .clone()
                .with_cancellation(self.cancellation.clone());
            match provider
                .decide_with_context(&context, state, questions)
                .await
                .map_err(|e| e.to_string())?
            {
                crate::decisions::DecisionOutcome::Evaluated(answers) => Ok(answers),
                crate::decisions::DecisionOutcome::Planned => {
                    Err("native decision was not evaluated".into())
                }
            }
        }
        .await;
        if let Err(error) = &result {
            self.fail(error.clone());
        }
        result
    }
    /// Finalize rule execution through the shared report and gate contract.
    /// Pass the rule function's result so an early failure cannot appear clean.
    #[must_use]
    pub fn finish(mut self, result: Result<(), String>) -> RunReport {
        if let Err(error) = result {
            self.fail(error);
        }
        if self.cancellation.cancelled() {
            self.fail("cancelled");
        }
        let id = self.report.selected()[0].clone();
        self.report.mark_returned(&id);
        super::run_results::RunReport::new(vec![self.report.finish()], false)
    }
}
