//! Capability-specific extraction with shared snapshot and evidence validation.
use super::{Cancellation, Host, local_name, protocol};
use crate::artifacts::{
    email_addresses::{EmailAddressArtifact, EmailAddressFacts},
    evidence::Snapshot,
    headings::{HeadingArtifact, HeadingLocation},
    structured::{Document, FieldSelector, Input, RecordLocation, Selection, StructuredData},
};
use crate::execution::run_results::OutcomeStatus;
use crate::formats::Format;
use serde_json::{Value, json};
use std::{collections::BTreeMap, ops::Range, path::Path, sync::Arc};

#[derive(Clone)]
pub(crate) struct FactEvidence {
    pub span: Range<usize>,
    pub mapped: Option<Arc<super::mapped::MappedInput>>,
    pub source: Option<Arc<super::CapturedSource>>,
    pub role: String,
    pub structured: Option<RecordLocation>,
}

mod prepared;
pub(crate) use prepared::PreparedFacts;

/// Owned by one source evaluation; failures are cached as failures too.
#[derive(Default)]
pub(crate) struct FactCache {
    pub adapter_dependencies: Option<protocol::DependencyDeclaration>,
    pub comments: BTreeMap<String, Result<protocol::ExtractedComments, String>>,
    pub comment_bytes: usize,
    pub memory: Option<Arc<tokio::sync::Semaphore>>,
    pub outcomes: Vec<crate::execution::run_results::TargetOutcome>,
    entries: BTreeMap<String, Result<Arc<PreparedFacts>, String>>,
    pub sources: super::SourceCache,
    pub dependencies:
        BTreeMap<String, BTreeMap<String, crate::execution::run_results::InputSource>>,
    bytes: usize,
}
impl FactCache {
    /// Start from captured sources. Mapped prose can use what they leave.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn with_sources(sources: super::SourceCache) -> Self {
        Self {
            sources,
            ..Self::default()
        }
    }
    fn capture_inputs(
        &mut self,
        host: &Host,
        id: &str,
        path: &Path,
        source: Option<&str>,
        inputs: &BTreeMap<String, crate::config::plugins::FactInput>,
    ) -> Result<BTreeMap<String, Result<Arc<super::CapturedSource>, String>>, String> {
        let mut resolved = BTreeMap::new();
        let mut dependencies = BTreeMap::new();
        for (name, input) in inputs {
            let input_path = host.source_path(path, &input.source)?;
            let captured = if input.source == "primary" {
                self.sources.primary(&input_path, source)
            } else {
                self.sources.capture(&input_path)
            };
            dependencies.insert(
                name.clone(),
                crate::execution::run_results::InputSource {
                    evaluation: Some(json!({"request":input,"state":"requested","inventory_consistency":"observed-set","reuse":"disabled"})),
                    source: input.source.clone(),
                    path: captured.as_ref().map_or_else(
                        |_| input_path.display().to_string(),
                        |c| c.path.display().to_string(),
                    ),
                    snapshot: captured.as_ref().ok().map(|c| c.snapshot.clone()),
                    error: captured.as_ref().err().cloned(),
                },
            );
            resolved.insert(name.clone(), captured);
        }
        self.dependencies.insert(id.into(), dependencies);
        Ok(resolved)
    }
    fn source_memory(&mut self) -> Arc<tokio::sync::Semaphore> {
        Arc::clone(self.memory.get_or_insert_with(|| {
            Arc::new(tokio::sync::Semaphore::new(
                self.sources.remaining_mib() as usize
            ))
        }))
    }
    fn record_planning(
        &mut self,
        id: &str,
        path: &Path,
        source: Option<&str>,
        options: &Value,
    ) -> Result<Arc<super::CapturedSource>, String> {
        let captured = self.sources.primary(path, source);
        self.dependencies.entry(id.into()).or_default().insert(
            "planning".into(),
            crate::execution::run_results::InputSource {
                source: "primary".into(),
                path: path.display().to_string(),
                snapshot: captured
                    .as_ref()
                    .ok()
                    .map(|capture| capture.snapshot.clone()),
                error: captured.as_ref().err().cloned(),
                evaluation: Some(
                    json!({"state":"planning-unresolved","options":options,"reuse":"disabled"}),
                ),
            },
        );
        captured
    }
    fn record_preparation(
        &mut self,
        id: &str,
        name: &str,
        input: &crate::config::plugins::FactInput,
        plan: Option<&str>,
        facts: Result<Arc<PreparedFacts>, String>,
        producer: (Result<String, String>, Result<String, String>),
    ) -> Result<Arc<PreparedFacts>, String> {
        let verified = producer.0.and_then(|before| {
            producer.1.and_then(|after| {
                if before == after {
                    Ok(before)
                } else {
                    Err("input producer changed during extraction; refresh required".into())
                }
            })
        });
        let facts = verified.and_then(|producer| facts.map(|facts| (facts, producer)));
        if let Some(dependency) = self
            .dependencies
            .get_mut(id)
            .and_then(|inputs| inputs.get_mut(name))
        {
            match &facts {
                Ok((facts, producer)) => {
                    let mut record = dependency_record(input, plan, facts);
                    record["producer_revision"] = json!(producer);
                    dependency.evaluation = Some(record);
                }
                Err(error) => dependency.error = Some(error.clone()),
            }
        }
        facts
            .map(|(facts, _)| facts)
            .map_err(|error| format!("{name}: {error}"))
    }
    fn record_input_error(&mut self, id: &str, name: &str, error: &str) {
        if let Some(dependency) = self
            .dependencies
            .get_mut(id)
            .and_then(|inputs| inputs.get_mut(name))
        {
            dependency.error = Some(error.into());
        }
    }
    fn record_outcomes(
        &mut self,
        id: &str,
        name: &str,
        facts: &PreparedFacts,
    ) -> Result<(), String> {
        let rule = crate::rule_id::RuleId::new(id)?;
        for outcome in facts.outcomes() {
            self.outcomes
                .push(crate::execution::run_results::TargetOutcome {
                    rule: rule.clone(),
                    input: name.into(),
                    target: outcome.target.clone(),
                    status: match outcome.status {
                        protocol::ExtractionOutcomeStatus::Failed => OutcomeStatus::Failed,
                        protocol::ExtractionOutcomeStatus::Inconclusive => {
                            OutcomeStatus::Inconclusive
                        }
                    },
                    reason: outcome.reason.clone(),
                });
        }
        Ok(())
    }
    pub(crate) fn get_or_prepare(
        &mut self,
        key: String,
        prepare: impl FnOnce() -> Result<PreparedFacts, String>,
    ) -> &Result<Arc<PreparedFacts>, String> {
        self.entries.entry(key).or_insert_with(|| {
            let facts = prepare()?;
            let bytes = facts.serialized_bytes();
            if bytes > (16 * 1_048_576_usize).saturating_sub(self.bytes) {
                return Err("evaluation fact cache exceeds 16 MiB of serialized payloads".into());
            }
            self.bytes += bytes;
            Ok(Arc::new(facts))
        })
    }
}

pub(crate) struct PreparedInputs {
    target: String,
    pub(crate) inputs: BTreeMap<String, Arc<PreparedFacts>>,
    plan: Option<String>,
}

/// Findings or their errors, with the targets that the worker couldn't judge.
pub(crate) type FactResults<T> = (
    super::WorkerResult<T>,
    Vec<crate::execution::run_results::TargetOutcome>,
);

pub(crate) struct FactDiagnostic {
    pub code: Option<String>,
    pub message: String,
    pub evidence: Vec<FactEvidence>,
}

impl PreparedInputs {
    fn wire_inputs(
        &self,
    ) -> Result<BTreeMap<String, protocol::InputCheckRequestInputsValue>, String> {
        // Count repeated bindings before JSON construction duplicates their values.
        if self
            .inputs
            .values()
            .map(|facts| facts.serialized_bytes())
            .sum::<usize>()
            > 8 * 1_048_576
        {
            return Err("fact inputs exceed 8 MiB".into());
        }
        self.inputs
            .iter()
            .map(|(name, facts)| Ok((name.clone(), facts.to_protocol()?)))
            .collect()
    }

    pub(crate) fn extraction_errors(&self) -> Vec<String> {
        let mut errors = Vec::new();
        for (name, facts) in &self.inputs {
            if matches!(
                facts.capability(),
                protocol::InputIdentityCapability::OmnicaliberStructuredRecords1
            ) {
                for error in facts.errors() {
                    errors.push(format!("{name}: {error}"));
                }
            }
            for outcome in facts.outcomes() {
                errors.push(format!(
                    "{name}/{}: {}: {}",
                    outcome.target, outcome.status, outcome.reason
                ));
            }
            if !facts.complete() {
                errors.push("input extraction is incomplete".into());
            }
        }
        errors
    }
    fn validate_response(&self, result: &protocol::InputsChecked) -> Result<(), String> {
        if result.plan != self.plan {
            return Err("resolved plan identity mismatch".into());
        }
        if result.inputs.len() != self.inputs.len() {
            return Err("input set mismatch".into());
        }
        for (name, facts) in &self.inputs {
            let echoed = result
                .inputs
                .get(name)
                .ok_or_else(|| format!("missing input {name}"))?;
            if echoed.identity != facts.identity()
                || &echoed.capability != facts.capability()
                || &echoed.snapshot != facts.snapshot()
            {
                return Err(format!(
                    "{name}: input identity/capability/snapshot mismatch"
                ));
            }
        }
        Ok(())
    }
}

/// A rule that compares files reads only the documents of its sets.
fn validate_sets(rule: &crate::config::plugins::Rule, name: &str) -> Result<(), String> {
    if !rule.requires.is_empty() || !rule.inputs.is_empty() || !rule.configurable_inputs.is_empty()
    {
        return Err(format!(
            "{name}: a rule with sets takes no top-level requires or inputs"
        ));
    }
    if !rule.services.is_empty() {
        return Err(format!(
            "{name}: host-managed decisions are not supported for a rule with sets"
        ));
    }
    for (set, input) in &rule.sets {
        crate::config::plugins::identity(set)
            .map_err(|error| format!("{name}: sets.{set}: {error}"))?;
        if input.view.is_some() && input.requires.is_empty() {
            continue;
        }
        if input.view.is_some()
            || crate::config::plugins::DocumentInputs::parse_set(&input.requires).is_none()
        {
            return Err(format!(
                "{name}: sets.{set}: requires must list any of prose, source, front_matter, data, references, and declarations, with markdown_tree@1 available alongside source without data"
            ));
        }
    }
    Ok(())
}

impl Host {
    pub(crate) fn validate_fact_requirements(
        rule: &crate::config::plugins::Rule,
        name: &str,
    ) -> Result<(), String> {
        if rule.compares_files() {
            return validate_sets(rule, name);
        }
        let services = crate::rule_services::RuleServices::of_worker(&rule.services)
            .map_err(|error| format!("{name}: {error}"))?;
        if services.contains(crate::rule_services::RuleService::DecisionModel)
            && rule.document().is_some()
        {
            return Err(format!("{name}: decisions@1 requires named fact inputs"));
        }
        match rule.requires.as_slice() {
            [capability] if capability == "omnicaliber/fact-inputs@1" => {
                super::planning::validate_inputs(&rule.inputs)?;
                let mut names = std::collections::BTreeSet::new();
                for input in &rule.configurable_inputs {
                    if !names.insert(input)
                        || !rule.inputs.get(input).is_some_and(|input| {
                            input.capability == "omnicaliber/structured-fields@1"
                        })
                    {
                        return Err(format!(
                            "{name}: configurable inputs must name unique scalar inputs"
                        ));
                    }
                }
            }
            requires if rule.document().is_some() || requires == ["omnicaliber/plan-inputs@1"] => {
                if !rule.inputs.is_empty() || !rule.configurable_inputs.is_empty() {
                    return Err(format!(
                        "{name}: fixed inputs require omnicaliber/fact-inputs@1"
                    ));
                }
            }
            _ => {
                return Err(format!(
                    "{name}: unsupported capability requirements; expected any of prose, source (optionally with comment_spans or markdown_tree@1 without data), front_matter, and data, or [omnicaliber/fact-inputs@1], or [omnicaliber/plan-inputs@1]; provider access is unsupported"
                ));
            }
        }
        Ok(())
    }

    pub(crate) fn rule_definition(
        &self,
        id: &str,
    ) -> Result<&crate::config::plugins::Rule, String> {
        self.plugins.rule(id)
    }

    pub(crate) async fn prepare_rule_facts(
        &self,
        id: &str,
        path: &Path,
        source: Option<&str>,
        cache: &mut FactCache,
        settings: &crate::config::RuleConfig,
        cancel: &Cancellation,
    ) -> Result<PreparedInputs, String> {
        let options = settings.effective_options();
        let rule = self.rule_definition(id)?;
        let (inputs, plan) = if rule.requires == ["omnicaliber/plan-inputs@1"] {
            let primary = cache.record_planning(id, path, source, options)?;
            let (inputs, plan) = self
                .plan_inputs(id, options, path, &primary.snapshot, cancel)
                .await?;
            (inputs, Some(plan))
        } else {
            let projections = settings.projections.as_ref();
            (self.plugins.resolve_inputs(id, projections)?, None)
        };
        self.prepare_declared_inputs(id, path, source, cache, (inputs, plan), cancel)
            .await
    }

    pub(crate) async fn prepare_declared_inputs(
        &self,
        id: &str,
        path: &Path,
        source: Option<&str>,
        cache: &mut FactCache,
        request: (
            BTreeMap<String, crate::config::plugins::FactInput>,
            Option<String>,
        ),
        cancel: &Cancellation,
    ) -> Result<PreparedInputs, String> {
        let (inputs, plan) = request;
        let mut resolved = cache.capture_inputs(self, id, path, source, &inputs)?;
        let mut prepared = BTreeMap::new();
        for (name, input) in &inputs {
            if cancel.cancelled() {
                return Err("cancelled".into());
            }
            let captured = resolved
                .remove(name)
                .ok_or("missing capture")?
                .map_err(|e| format!("{name}: {e}"))?;
            let input_path = self.source_path(path, &input.source)?;
            let producer =
                self.input_implementation_revision(&input_path, &input.capability, cancel);
            let key = super::planning::digest(
                &json!({"input": input, "path": captured.path, "format": self.format(&input_path)?, "snapshot": captured.snapshot, "producer": producer.as_ref().ok()}),
            )?;
            let mapped = if input.capability == "omnicaliber/mapped-prose@1"
                && !cache.entries.contains_key(&key)
            {
                Some(self.prepare_mapped_capture(&captured, cache, cancel).await)
            } else {
                None
            };
            let comments = if input.capability == "omnicaliber/code-comments@1" {
                let text = captured
                    .text()
                    .inspect_err(|error| cache.record_input_error(id, name, error))?;
                Some(
                    self.cached_comments(&input_path, text, cache, cancel)
                        .await
                        .inspect_err(|error| cache.record_input_error(id, name, error))?,
                )
            } else {
                None
            };
            let dependencies = if cache.entries.contains_key(&key) {
                None
            } else {
                self.prepare_code_input(&input.capability, &input_path, &captured, cache, cancel)
                    .await
            };
            let facts = cache
                .get_or_prepare(key, || {
                    let facts = if let Some(dependencies) = dependencies {
                        dependencies?
                    } else if let Some(mapped) = mapped {
                        mapped?
                    } else if let Some(comments) = &comments {
                        prepare_comments(captured.text()?, comments)?
                    } else if let Some(records) = &input.records {
                        prepare_records(
                            &self.format(&input_path)?,
                            captured.text()?,
                            records,
                            &input.fields,
                            &captured.snapshot,
                        )?
                    } else if let Some(request) = &input.graph {
                        prepare_graph(
                            captured.text()?,
                            &captured.snapshot,
                            request,
                            &self.settings().relationship_declarations,
                            cancel,
                        )?
                    } else {
                        self.prepare_facts(
                            &input.capability,
                            &input.fields,
                            &input_path,
                            captured.text()?,
                            &captured.snapshot,
                        )?
                    };
                    facts.bind_source(&input.source, &captured)
                })
                .clone();
            let current =
                self.input_implementation_revision(&input_path, &input.capability, cancel);
            let facts = cache.record_preparation(
                id,
                name,
                input,
                plan.as_deref(),
                facts,
                (producer, current),
            )?;
            cache.record_outcomes(id, name, &facts)?;
            prepared.insert(name.clone(), facts);
        }
        Ok(PreparedInputs {
            target: path.display().to_string(),
            inputs: prepared,
            plan,
        })
    }

    async fn prepare_mapped_capture(
        &self,
        captured: &Arc<super::CapturedSource>,
        cache: &mut FactCache,
        cancellation: &Cancellation,
    ) -> Result<PreparedFacts, String> {
        let memory = cache.source_memory();
        let mapped = self
            .mapped_input(
                captured,
                &memory,
                cache.sources.remaining_mib(),
                cancellation,
            )
            .await?;
        prepare_mapped(&captured.snapshot, &mapped, cancellation)
    }

    fn prepare_facts(
        &self,
        capability: &str,
        fields: &BTreeMap<String, String>,
        path: &Path,
        source: &str,
        snapshot: &Snapshot,
    ) -> Result<PreparedFacts, String> {
        let format = self.format(path)?;
        match capability {
            "omnicaliber/source-text@1" => {
                if !self.supports_fact(path, capability)? {
                    return Err("source-text@1 requires a text file".into());
                }
                PreparedFacts::new(
                    json!({"capability": capability, "snapshot": snapshot,
                        "complete": true, "text": source}),
                    BTreeMap::from([(
                        "document".into(),
                        FactEvidence {
                            span: 0..source.len(),
                            source: None,
                            mapped: None,
                            role: "primary".into(),
                            structured: None,
                        },
                    )]),
                )
            }
            "omnicaliber/headings@1" => {
                let facts = match Format::from_extension(&format) {
                    Some(Format::Markdown) => {
                        crate::artifacts::markdown::Document::parse_with_front_matter(source)
                            .map_err(|error| error.to_string())?
                            .heading_facts()
                    }
                    Some(Format::Mdx) => crate::artifacts::markdown::Document::parse_mdx(source)
                        .map_err(|e| e.to_string())?
                        .heading_facts(),
                    Some(Format::Html) => crate::artifacts::html::Document::parse(source)
                        .map_err(|e| e.to_string())?
                        .heading_facts(),
                    _ => return Err("adapter lacks required capability headings@1".into()),
                }
                .map_err(|e| e.to_string())?;
                if facts.snapshot() != &Snapshot::new(source.as_bytes()) {
                    return Err("heading snapshot mismatch".into());
                }
                let mut evidence = BTreeMap::new();
                let mut headings = Vec::new();
                for heading in facts.headings() {
                    let HeadingLocation::Text(span) = &heading.location else {
                        return Err("headings@1 requires original UTF-8 envelopes".into());
                    };
                    validate_span(source, span)?;
                    headings.push(json!({"id": heading.id, "scope": heading.scope,
                        "text": heading.text, "top_level": heading.top_level,
                        "level": heading.level.get(), "span": {"start": span.start, "end": span.end}}));
                    evidence.insert(
                        heading.id.clone(),
                        FactEvidence {
                            span: span.clone(),
                            source: None,
                            mapped: None,
                            role: "primary".into(),
                            structured: None,
                        },
                    );
                }
                PreparedFacts::new(
                    json!({"capability": "omnicaliber/headings@1",
                    "snapshot": facts.snapshot(), "complete": true, "headings": headings}),
                    evidence,
                )
            }
            "omnicaliber/email-addresses@1" => {
                let facts = match Format::from_extension(&format) {
                    Some(Format::Markdown) => {
                        crate::artifacts::markdown::Document::parse(source).email_addresses()
                    }
                    Some(Format::Mdx) => crate::artifacts::markdown::Document::parse_mdx(source)
                        .map_err(|e| e.to_string())?
                        .email_addresses(),
                    Some(Format::Html) => crate::artifacts::html::Document::parse(source)
                        .map_err(|e| e.to_string())?
                        .email_addresses(),
                    _ => return Err("adapter lacks required capability email-addresses@1".into()),
                };
                prepare_email_addresses(source, &facts)
            }
            "omnicaliber/structured-fields@1" => prepare_fields(&format, source, fields, snapshot),
            capability => Err(format!("unsupported fact capability {capability}")),
        }
    }

    /// Run a rule on its prepared facts and `ground` each returned finding.
    pub(crate) async fn check_fact_inputs<T>(
        &self,
        id: &str,
        options: &Value,
        prepared: &PreparedInputs,
        cancellation: &Cancellation,
        ground: impl Fn(FactDiagnostic) -> Result<T, String>,
    ) -> Result<FactResults<T>, String> {
        let worker = self.plugins.rule_worker(id)?;
        let inputs = &prepared.inputs;
        let request = protocol::InputCheckRequest {
            operation: protocol::InputCheckRequestOperation::CheckInputs1,
            protocol: worker.manifest.protocol.into(),
            request: super::requests::UNNUMBERED,
            export: local_name(id)?.into(),
            options: super::requests::object(options)?,
            inputs: prepared.wire_inputs()?,
            plan: prepared.plan.clone(),
        };
        let mut response = self
            .call(worker, request, cancellation, Some(&prepared.target))
            .await?;
        let findings = response
            .get_mut("findings")
            .and_then(Value::as_array_mut)
            .map(std::mem::take)
            .ok_or("input result requires a findings array")?;
        let outcomes = response
            .as_object_mut()
            .ok_or("invalid input result")?
            .remove("outcomes")
            .unwrap_or_else(|| json!([]));
        let mut count_errors = Vec::new();
        let targets_examined = super::adapters::take_count(&mut response, &mut count_errors);
        let result: protocol::InputsChecked =
            serde_json::from_value(response).map_err(|e| format!("invalid input result: {e}"))?;
        prepared.validate_response(&result)?;
        let mut evidence_bytes = 0_usize;
        let mut checked = super::adapters::check_each(findings, |value| {
            let finding: protocol::InputFinding =
                serde_json::from_value(value).map_err(|e| e.to_string())?;
            if finding.facts.is_empty() {
                return Err("finding requires fact evidence".into());
            }
            let evidence = finding
                .facts
                .iter()
                .map(|reference| {
                    let facts = inputs
                        .get(&reference.input)
                        .ok_or("unknown input reference")?;
                    if reference.identity != facts.identity() {
                        return Err("input projection identity mismatch".to_owned());
                    }
                    let evidence = facts
                        .evidence()
                        .get(&reference.fact)
                        .ok_or_else(|| "unknown or absent fact evidence".to_owned())?;
                    let mut evidence = evidence.clone();
                    if let Some(span) = &reference.span {
                        let start = usize::try_from(span.start).map_err(|e| e.to_string())?;
                        let end = usize::try_from(span.end).map_err(|e| e.to_string())?;
                        if evidence.mapped.is_none()
                            || start < evidence.span.start
                            || end > evidence.span.end
                            || start >= end
                        {
                            return Err("invalid mapped fact range".into());
                        }
                        evidence.span = start..end;
                    }
                    evidence_bytes = evidence_bytes.saturating_add(evidence.span.len());
                    if evidence_bytes > 8 * 1_048_576 {
                        return Err("rule evidence excerpts exceed 8 MiB".into());
                    }
                    Ok(evidence)
                })
                .collect::<Result<_, String>>()?;
            ground(FactDiagnostic {
                code: finding.code,
                message: finding.message,
                evidence,
            })
        });
        let (errors, outcomes) =
            validate_outcomes(&crate::rule_id::RuleId::new(id)?, inputs, &outcomes);
        checked.extend(
            result
                .errors
                .into_iter()
                .chain(errors)
                .chain(count_errors)
                .chain(prepared.extraction_errors())
                .map(Err),
        );
        Ok((
            super::WorkerResult {
                findings: checked,
                dependencies: None,
                targets_examined,
            },
            outcomes,
        ))
    }
}

fn prepare_email_addresses(
    source: &str,
    facts: &EmailAddressFacts,
) -> Result<PreparedFacts, String> {
    let mut evidence = BTreeMap::new();
    let mut addresses = Vec::new();
    for address in facts.addresses() {
        let span = &address.span;
        validate_span(source, span)?;
        addresses.push(json!({"id": address.id, "address": address.address,
            "form": address.form.id(), "context": address.context.id(), "valid": address.valid,
            "span": {"start": span.start, "end": span.end}}));
        evidence.insert(
            address.id.clone(),
            FactEvidence {
                span: span.clone(),
                source: None,
                mapped: None,
                role: "primary".into(),
                structured: None,
            },
        );
    }
    let index = crate::artifacts::text::SourceIndex::default();
    let outcomes = facts
        .gaps()
        .iter()
        .map(|gap| {
            let position = index
                .position(source, gap.span.start)
                .ok_or("unread email address has no source position")?;
            Ok(
                json!({"target": format!("{}:{}", position.line, position.column),
                "status": "inconclusive", "reason": gap.reason}),
            )
        })
        .collect::<Result<Vec<_>, String>>()?;
    PreparedFacts::new(
        json!({"capability": "omnicaliber/email-addresses@1", "snapshot": facts.snapshot(),
            "complete": facts.gaps().is_empty(), "addresses": addresses, "outcomes": outcomes}),
        evidence,
    )
}

fn validate_outcomes(
    rule: &crate::rule_id::RuleId,
    inputs: &BTreeMap<String, Arc<PreparedFacts>>,
    supplied: &Value,
) -> (
    Vec<String>,
    Vec<crate::execution::run_results::TargetOutcome>,
) {
    let mut errors = Vec::new();
    let mut outcomes = Vec::new();
    let Some(supplied) = supplied.as_array() else {
        return (vec!["target outcomes must be an array".into()], Vec::new());
    };
    for value in supplied {
        let outcome: protocol::TargetOutcome = match serde_json::from_value(value.clone()) {
            Ok(outcome) => outcome,
            Err(error) => {
                errors.push(format!("invalid target outcome: {error}"));
                continue;
            }
        };
        let valid = inputs.get(&outcome.input).is_some_and(|facts| {
            outcome.identity == facts.identity()
                && (facts
                    .outcomes()
                    .iter()
                    .any(|item| item.target == outcome.target)
                    || facts.evidence().contains_key(&outcome.target)
                    || facts.has_target(&outcome.target))
        });
        if !valid || outcome.reason.trim().is_empty() {
            errors.push("invalid target outcome attribution or reason".into());
            continue;
        }
        outcomes.push(crate::execution::run_results::TargetOutcome {
            rule: rule.clone(),
            input: outcome.input,
            target: outcome.target,
            status: match outcome.status {
                protocol::TargetOutcomeStatus::Failed => OutcomeStatus::Failed,
                protocol::TargetOutcomeStatus::Inconclusive => OutcomeStatus::Inconclusive,
            },
            reason: outcome.reason,
        });
    }
    (errors, outcomes)
}

fn validate_span(source: &str, span: &Range<usize>) -> Result<(), String> {
    if source.get(span.clone()).is_none() {
        return Err("invalid original fact location".into());
    }
    Ok(())
}

fn prepare_mapped(
    snapshot: &Snapshot,
    mapped: &Arc<super::mapped::MappedInput>,
    cancellation: &Cancellation,
) -> Result<PreparedFacts, String> {
    let mut evidence = BTreeMap::new();
    let mut segments = Vec::new();
    for (index, (span, confidence)) in mapped.segments.iter().enumerate() {
        if cancellation.cancelled() {
            return Err("cancelled".into());
        }
        let id = format!("segment-{index}");
        let native = mapped.artifact.resolve_evidence(span.clone())?;
        if native.representation().original() != snapshot {
            return Err("mapped input original identity mismatch".into());
        }
        let mut segment = json!({"id":id, "text":mapped.artifact.source()[span.clone()], "span":{"start":span.start,"end":span.end}});
        if let Some(confidence) = confidence {
            segment["confidence"] = json!(confidence);
        }
        segments.push(segment);
        evidence.insert(
            id,
            FactEvidence {
                span: span.clone(),
                mapped: Some(Arc::clone(mapped)),
                source: None,
                role: "primary".into(),
                structured: None,
            },
        );
    }
    PreparedFacts::new(
        json!({"capability":"omnicaliber/mapped-prose@1","snapshot":snapshot,
        "representation":mapped.snapshot(),"extraction":mapped.extraction,"format":mapped.format,"provider":mapped.provider,"complete":mapped.outcomes.is_empty(),
        "segments":segments,"outcomes":mapped.outcomes}),
        evidence,
    )
}

fn prepare_graph(
    source: &str,
    snapshot: &Snapshot,
    request: &crate::relationships::inventory::Request,
    declarations: &[crate::relationships::inventory::Declaration],
    cancellation: &Cancellation,
) -> Result<PreparedFacts, String> {
    let projection =
        crate::relationships::inventory::project(source, request, &|| cancellation.cancelled())?;
    let registered = crate::relationships::inventory::declarations(declarations)?;
    for (kind, declaration) in projection.wire["declarations"]
        .as_object()
        .ok_or("missing declarations")?
    {
        if registered.get(kind).map(|d| json!(d)).as_ref() != Some(declaration) {
            return Err(format!(
                "unregistered or conflicting producer declaration for {kind}"
            ));
        }
    }
    let input = Input::from_document(Document::parse_json(source)?);
    let selection = Selection::default().compile()?;
    let records = input.records(&selection)?;
    let record = records.first().ok_or("missing inventory root")?;
    let mut evidence = BTreeMap::new();
    for (id, selector) in projection.selectors {
        if cancellation.cancelled() {
            return Err("cancelled".into());
        }
        if record.value().pointer(&selector).is_none() {
            return Err("missing inventory evidence".into());
        }
        let span = record.location(&selector);
        validate_span(source, &span)?;
        evidence.insert(
            id,
            FactEvidence {
                span,
                source: None,
                mapped: None,
                role: "primary".into(),
                structured: Some(record.address(selector, false)),
            },
        );
    }
    let mut wire = projection.wire;
    wire["snapshot"] = json!(snapshot);
    PreparedFacts::new(wire, evidence)
}

fn prepare_records(
    format: &str,
    source: &str,
    selector: &str,
    fields: &BTreeMap<String, String>,
    snapshot: &Snapshot,
) -> Result<PreparedFacts, String> {
    let projection =
        crate::artifacts::structured::projection::project(format, source, selector, fields)?;
    let evidence = projection
        .evidence
        .into_iter()
        .map(|(id, (span, address))| {
            (
                id,
                FactEvidence {
                    span,
                    structured: Some(address),
                    source: None,
                    mapped: None,
                    role: "primary".into(),
                },
            )
        })
        .collect();
    let mut wire = projection.wire;
    wire["capability"] = json!("omnicaliber/structured-records@1");
    wire["snapshot"] = json!(snapshot);
    PreparedFacts::new(wire, evidence)
}

fn prepare_fields(
    format: &str,
    source: &str,
    selectors: &BTreeMap<String, String>,
    snapshot: &Snapshot,
) -> Result<PreparedFacts, String> {
    let document = match Format::from_name(format) {
        Some(Format::Json) => Document::parse_json(source),
        Some(Format::Yaml) => Document::parse_yaml(source),
        _ => return Err("adapter lacks required capability structured-fields@1".into()),
    }?;
    let input = Input::from_document(document);
    let selection = Selection::default().compile()?;
    let records = input.records(&selection)?;
    let record = records.first().ok_or("missing structured root record")?;
    let mut fields = Vec::new();
    let mut evidence = BTreeMap::new();
    let mut selected_bytes = 0_usize;
    for (id, selector) in selectors {
        let selected = FieldSelector::new(selector)
            .map_err(|e| e.to_string())?
            .select(record)
            .map_err(|e| e.to_string())?;
        let Some(cell) = selected else {
            fields.push(json!({"id": id, "selector": selector, "value": {"kind": "missing"}}));
            continue;
        };
        let span = cell.span();
        selected_bytes = selected_bytes.saturating_add(span.len());
        if selected_bytes > 1_048_576 {
            return Err("scalar projection exceeds 1 MiB of selected source bytes".into());
        }
        validate_span(source, &span)?;
        let value = match cell.value() {
            Value::Null => json!({"kind": "null"}),
            Value::Bool(value) => json!({"kind": "boolean", "value": value}),
            Value::String(value) => json!({"kind": "string", "value": value}),
            Value::Number(_) => {
                cell.decimal(false).map_err(|e| e.to_string())?;
                json!({"kind": "decimal", "value": &source[span.clone()]})
            }
            _ => return Err("selected field is not a scalar".into()),
        };
        fields.push(json!({"id": id, "selector": selector, "value": value,
            "location": {"pointer": cell.address().field_pointer, "coarse": cell.address().coarse,
                "span": {"start": span.start, "end": span.end}}}));
        evidence.insert(
            id.clone(),
            FactEvidence {
                span,
                source: None,
                mapped: None,
                role: "primary".into(),
                structured: Some(cell.address().clone()),
            },
        );
    }
    PreparedFacts::new(
        json!({"capability": "omnicaliber/structured-fields@1",
        "snapshot": snapshot, "complete": true, "fields": fields}),
        evidence,
    )
}

fn prepare_comments(
    source: &str,
    result: &protocol::ExtractedComments,
) -> Result<PreparedFacts, String> {
    let mut evidence = BTreeMap::new();
    let mut comments = Vec::new();
    for (index, comment) in result.comments.iter().enumerate() {
        let id = format!("comment-{index}");
        let mut add = |id: String, range: &protocol::Span| -> Result<(), String> {
            evidence.insert(
                id,
                FactEvidence {
                    span: super::comments::span(source, range)?,
                    source: None,
                    mapped: None,
                    role: "primary".into(),
                    structured: None,
                },
            );
            Ok(())
        };
        add(id.clone(), &comment.span)?;
        let context_id = comment.context.as_ref().map(|_| format!("context-{index}"));
        let context = if let Some(range) = &comment.context {
            add(format!("context-{index}"), range)?;
            &source[super::comments::span(source, range)?]
        } else {
            ""
        };
        let text = comment
            .fragments
            .iter()
            .map(|part| part.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let mut fact = json!({"id":id,"text":text,"context_id":context_id,"context":context,
            "context_complete":comment.context_complete,"documentation":comment.documentation});
        if context_id.is_none() {
            fact.as_object_mut()
                .ok_or("invalid comment fact")?
                .remove("context_id");
        }
        comments.push(fact);
    }
    PreparedFacts::new(
        json!({"capability":"omnicaliber/code-comments@1", "snapshot":result.snapshot,
        "complete":result.errors.is_empty(), "errors":result.errors, "comments":comments}),
        evidence,
    )
}

fn dependency_record(
    input: &crate::config::plugins::FactInput,
    plan: Option<&str>,
    facts: &PreparedFacts,
) -> Value {
    let wire = facts.to_wire();
    let metadata: serde_json::Map<String, Value> = [
        "identity",
        "capability",
        "representation",
        "selection",
        "complete",
        "declarations",
        "outcomes",
        "extraction",
        "provider",
        "format",
        "errors",
        "coverage",
    ]
    .into_iter()
    .filter_map(|key| wire.get(key).map(|value| (key.into(), value.clone())))
    .collect();
    let targets: Vec<_> = wire["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|node| json!({"id":node["id"],"absence_complete":node["absence_complete"]}))
        .collect();
    let evidence: Vec<_> = facts.evidence().iter().map(|(id, evidence)| json!({"id":id,"range":{"start":evidence.span.start,"end":evidence.span.end}})).collect();
    let missing: Vec<_> = wire["fields"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|field| field["value"]["kind"] == "missing")
        .map(|field| json!({"id":field["id"],"selector":field["selector"]}))
        .collect();
    let contexts: Vec<_> = wire["comments"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|comment| json!({"id":comment["id"],"context_complete":comment["context_complete"]}))
        .collect();
    json!({"request":input,"plan":plan,"state":"prepared","inventory_consistency":"observed-set","reuse":"disabled","metadata":metadata,"targets":targets,"evidence":evidence,"negative_lookups":missing,"contexts":contexts,"external_dependencies":"untracked"})
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test fixtures")]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn graph_identity_includes_empty_selection() {
        let mut inventory: Value = serde_json::from_str(include_str!(
            "../../examples/plugins/coverage-inventory.json"
        ))
        .unwrap();
        inventory["links"] = json!([]);
        let mut other = inventory["declarations"][0].clone();
        other["kind"] = json!("acme.other");
        inventory["declarations"]
            .as_array_mut()
            .unwrap()
            .push(other);
        let declarations: Vec<crate::relationships::inventory::Declaration> =
            serde_json::from_value(inventory["declarations"].clone()).unwrap();
        let source = inventory.to_string();
        let snapshot = Snapshot::new(source.as_bytes());
        let project = |kind: &str| {
            prepare_graph(
                &source,
                &snapshot,
                &crate::relationships::inventory::Request {
                    scope: "requirements".into(),
                    kinds: vec![kind.into()],
                },
                &declarations,
                &Cancellation::default(),
            )
            .unwrap()
        };
        let first = project("acme.verifies");
        let second = project("acme.other");
        assert_eq!(first.to_wire()["edges"], second.to_wire()["edges"]);
        assert_ne!(first.to_wire()["identity"], second.to_wire()["identity"]);
    }

    #[tokio::test]
    async fn resolved_projections_share_cache_across_names_and_exports() {
        let mut host = Host::load(
            crate::test_registry(),
            Path::new("examples/plugins/sale-price-policy.json"),
        )
        .unwrap();
        let worker = Arc::make_mut(&mut host.plugins)
            .workers
            .values_mut()
            .next()
            .unwrap();
        let rule = worker.manifest.rules.get_mut("sale-price").unwrap();
        let input = rule.inputs["regular"].clone();
        rule.inputs.insert("sale".into(), input.clone());
        let other = worker.manifest.rules.get_mut("date-interval").unwrap();
        other.inputs = BTreeMap::from([("dates".into(), input)]);
        for source in [
            r#"{"pricing":{"regular":24.99}}"#,
            r#"{"pricing":{"regular":[]}}"#,
        ] {
            let mut cache = FactCache::default();
            let named = host
                .prepare_rule_facts(
                    "facts/sale-price",
                    Path::new("input.json"),
                    Some(source),
                    &mut cache,
                    &crate::config::RuleConfig::default(),
                    &Cancellation::default(),
                )
                .await;
            let other = host
                .prepare_rule_facts(
                    "facts/date-interval",
                    Path::new("input.json"),
                    Some(source),
                    &mut cache,
                    &crate::config::RuleConfig::default(),
                    &Cancellation::default(),
                )
                .await;
            assert_eq!(cache.entries.len(), 1);
            assert_eq!(named.is_ok(), other.is_ok());
            if let Ok(prepared) = named {
                let inputs = prepared.inputs;
                assert_eq!(inputs["regular"].to_wire(), inputs["sale"].to_wire());
                assert!(Arc::ptr_eq(&inputs["regular"], &inputs["sale"]));
                let other = other.unwrap().inputs;
                assert_eq!(
                    inputs["regular"].to_wire()["identity"],
                    other["dates"].to_wire()["identity"]
                );
            }
        }
    }

    #[tokio::test]
    async fn code_written_rules_share_planned_extractions_and_failures() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let examples = root.join("examples/plugins");
        let directory = tempfile::tempdir().unwrap();
        for file in ["code-first.json", "code_first.py"] {
            std::fs::copy(examples.join(file), directory.path().join(file)).unwrap();
        }
        let package = directory.path().join("omnicaliber_worker");
        std::fs::create_dir(&package).unwrap();
        for file in [
            "__init__.py",
            "_channel.py",
            "_limits.py",
            "document.py",
            "file_sets.py",
            "prose.py",
        ] {
            std::fs::copy(
                root.join("python/omnicaliber_worker").join(file),
                package.join(file),
            )
            .unwrap();
        }
        for (case, file, expected) in [
            ("deployment", "release.json", 3),
            ("commerce", "marketplace.json", 2),
            ("supplier", "suppliers.json", 3),
        ] {
            let policy = format!("code-first-{case}-policy.json");
            std::fs::copy(examples.join(&policy), directory.path().join(&policy)).unwrap();
            let host = Host::load(crate::test_registry(), &directory.path().join(&policy)).unwrap();
            let source = std::fs::read_to_string(examples.join(file)).unwrap();
            let config: Value =
                serde_json::from_str(&std::fs::read_to_string(examples.join(&policy)).unwrap())
                    .unwrap();
            let mut cache = FactCache::default();
            let mut identities = None;
            for (id, settings) in config["rules"].as_object().unwrap() {
                let settings = serde_json::from_value(settings.clone()).unwrap();
                let prepared = host
                    .prepare_rule_facts(
                        id,
                        Path::new(file),
                        Some(&source),
                        &mut cache,
                        &settings,
                        &Cancellation::default(),
                    )
                    .await
                    .unwrap();
                let current: BTreeMap<_, _> = prepared
                    .inputs
                    .iter()
                    .map(|(name, facts)| (name.clone(), facts.to_wire()["identity"].clone()))
                    .collect();
                if let Some(previous) = &identities {
                    assert_eq!(&current, previous);
                }
                identities = Some(current);
                // The second independent predicate adds no extraction requests.
                assert_eq!(cache.entries.len(), expected);
            }
            if case == "supplier" {
                let mut broken: Value = serde_json::from_str(&source).unwrap();
                broken["suppliers"]["south"]["coverage"] = json!([]);
                let mut failures = FactCache::default();
                for (id, settings) in config["rules"].as_object().unwrap() {
                    let settings = serde_json::from_value(settings.clone()).unwrap();
                    assert!(
                        host.prepare_rule_facts(
                            id,
                            Path::new(file),
                            Some(&broken.to_string()),
                            &mut failures,
                            &settings,
                            &Cancellation::default()
                        )
                        .await
                        .is_err()
                    );
                    assert_eq!(failures.entries.len(), expected);
                    assert_eq!(
                        failures
                            .entries
                            .values()
                            .filter(|result| result.is_err())
                            .count(),
                        1
                    );
                }
            }
        }
    }

    #[test]
    fn one_snapshot_reuses_requested_extractions_and_failures_only() {
        let calls = Cell::new(0);
        let prepare = || {
            calls.set(calls.get() + 1);
            Err("incomplete extraction".to_owned())
        };
        let mut cache = FactCache::default();
        assert_eq!(calls.get(), 0);
        for _ in 0..2 {
            assert_eq!(
                cache
                    .get_or_prepare("omnicaliber/headings@1".into(), prepare)
                    .as_ref()
                    .err()
                    .unwrap(),
                "incomplete extraction"
            );
        }
        assert_eq!(calls.get(), 1);
        let _ = cache.get_or_prepare("different projection".into(), prepare);
        assert_eq!(calls.get(), 2);
        let mut next_snapshot = FactCache::default();
        let _ = next_snapshot.get_or_prepare("omnicaliber/headings@1".into(), prepare);
        assert_eq!(calls.get(), 3);
    }
}
