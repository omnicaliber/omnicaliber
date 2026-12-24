//! Check document claims against an explicit checkout inventory.
use omnicaliber_core::{
    execution::{linked_source::MAX_LINKED_FILES, rule_executor::PreparedAsyncLinkedSource},
    formats::Format,
    rule_definition::{Metadata, RuleDefinition, SourceRequirements},
    rule_id::RuleId,
    rule_services::{RuleService, RuleServices},
    rules::{
        Locality,
        catalog::{Analysis, RuleDoc},
    },
    severity::Severity,
};

const ID: &str = "omnicaliber/fact-check-with-approved-sources";

#[derive(Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {
    /// Markdown and plain text paths relative to the checkout root.
    references: Vec<String>,
    /// Shared applicability, such as product, plan and period.
    scope: String,
    /// Select sentences containing any of these strings, ignoring case.
    #[serde(default)]
    claim_contains: Vec<String>,
    /// First matching sentences to consider, in document order.
    #[serde(default = "default_limit")]
    #[schemars(range(min = 1, max = 128))]
    max_claims: usize,
    /// Optional audience, project or company priorities for the selection model only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    salience_context: Option<String>,
    /// Minimum importance score for retrieval. Zero keeps every suitable candidate.
    #[serde(default)]
    #[schemars(range(min = 0, max = 1))]
    salience_floor: f64,
}

fn default_limit() -> usize {
    16
}

pub(crate) struct Definition;
omnicaliber_core::rule_definition!(Definition);
impl RuleDefinition for Definition {
    const STABLE: bool = true;
    const GUIDANCE: Option<&'static str> =
        Some("Check factual promises against the approved documents for the same scope.");
    const SOURCE_REQUIREMENTS: SourceRequirements = SourceRequirements::Document;
    type Options = Options;
    type Prepared = PreparedAsyncLinkedSource;

    fn metadata() -> Metadata {
        Metadata {
            id: RuleId::from_static(ID),
            docs: RuleDoc {
                summary: "Reports claims that contradict approved documents and flags disagreements among the references.",
                rationale: "A proposal can promise a service that its contract limits to a different plan or time of day.",
                fix: "Compare the cited passages, check the scope and correct the promise or the approved policy.",
                limitations: &[
                    "Select Markdown or plain text files and name each reference relative to the checkout root. Only selected sentences are checked. An unresolved comparison is not a contradiction.",
                    "Use `salience_context` to describe what matters to readers. Only the selection model receives this context. The linter ranks passages in approved documents locally, without a model request.",
                    "Requires a budget for OpenRouter decisions and GPT-4.1 Mini. Use `--plan` to estimate selection before sending content. Executed JSON reports include approved text.",
                ],
            },
            analysis: Analysis::LinkedSource,
            services: RuleServices::of(&[RuleService::DecisionModel, RuleService::DocumentReview]),
            fix_safety: None,
            severity: Severity::Error,
            locality: Locality::Project,
            confidence_threshold: None,
            supports_confidence_threshold: false,
            available_in_browser: false,
            supports_comment_bodies: false,
            on_by_default: false,
            semantics: "2".into(),
        }
    }

    fn validate(options: &mut Options) -> Result<(), String> {
        if !(1..=MAX_LINKED_FILES).contains(&options.references.len()) {
            return Err(format!("supply 1 to {MAX_LINKED_FILES} references"));
        }
        if options.scope.trim().is_empty()
            || options.claim_contains.iter().any(|s| s.trim().is_empty())
        {
            return Err("scope and claim filters must contain text".into());
        }
        if !(0.0..=1.0).contains(&options.salience_floor) {
            return Err("salience_floor must be finite and in [0, 1]".into());
        }
        let mut seen = std::collections::HashSet::new();
        for path in &options.references {
            if !seen.insert(path)
                || path
                    .rsplit_once('/')
                    .is_some_and(|(dir, _)| dir.contains('*'))
                || (path.contains('*')
                    && !matches!(
                        path.rsplit('/').next(),
                        Some("*.md" | "*.markdown" | "*.txt")
                    ))
                || path.contains(['\\', ':', '?', '[', ']', '\0'])
                || path.split('/').any(|part| matches!(part, "" | "." | ".."))
                || !matches!(
                    Format::from_path(path),
                    Some(Format::Markdown | Format::Text)
                )
            {
                return Err(format!(
                    "expected a distinct checkout-relative Markdown or text file: {path}"
                ));
            }
        }
        Ok(())
    }

    fn prepare(options: Options) -> Result<Self::Prepared, String> {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = options;
            Err("approved document review requires a native host".into())
        }
        #[cfg(not(target_arch = "wasm32"))]
        Ok(PreparedAsyncLinkedSource(std::sync::Arc::new(
            move |file, files, services, cancel, suppressions| {
                let options = options.clone();
                Box::pin(async move {
                    native::check(file, files, services, cancel, suppressions, options)
                        .await
                        .unwrap_or_else(|error| omnicaliber_core::rules::CheckResult {
                            errors: vec![error.into()],
                            ..Default::default()
                        })
                })
            },
        )))
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use super::{Format, ID, Options, RuleId};
    use omnicaliber_core::{
        cancellation::Cancellation,
        document_review::{Evaluation, Policy, review_with_suppressions},
        execution::{
            ExecutionError, Finding, Services,
            linked_source::{Linked, LinkedFile, LinkedFiles, SourceFile},
        },
        finding_management::suppressions::Suppressions,
        retrieval::{Corpus, Source},
        rules::CheckResult,
    };
    use std::sync::Arc;

    pub(super) async fn check(
        file: &SourceFile<'_>,
        files: &dyn LinkedFiles,
        services: Services<'_>,
        cancel: &Cancellation,
        suppressions: &Suppressions,
        options: Options,
    ) -> Result<CheckResult, String> {
        let decisions = services.provider.ok_or("missing decision model")?;
        let (format, generator) = files
            .review_context()
            .ok_or("missing budgeted document review service")?;
        if !matches!(format, Format::Text | Format::Markdown) {
            return Err("expected Markdown or plain text".into());
        }
        let target = Source {
            path: file.path.to_owned(),
            text: file.source.to_owned(),
            markdown: format == Format::Markdown,
            authority: "review target".into(),
            scope: options.scope,
        };
        let mut references = Vec::new();
        let mut linked = Vec::new();
        let mut errors = Vec::new();
        let mut remaining = 8 * 1024 * 1024;
        for path in files.approved_paths(&options.references)? {
            match files.read(&path) {
                Linked::Found(source) if source.text.len() <= remaining => {
                    remaining -= source.text.len();
                    references.push(Source {
                        markdown: Format::from_path(&path) == Some(Format::Markdown),
                        path,
                        text: source.text.to_string(),
                        authority: "caller-approved reference".into(),
                        scope: target.scope.clone(),
                    });
                    linked.push(source);
                }
                Linked::Found(_) => errors.push(format!("{path}: corpus exceeds 8 MiB")),
                other => errors.push(format!(
                    "{path}: approved reference unavailable ({other:?})"
                )),
            }
        }
        if !errors.is_empty() {
            return Ok(CheckResult {
                errors: errors.into_iter().map(Into::into).collect(),
                ..Default::default()
            });
        }
        let policy = Policy {
            suppression_rule: Some(RuleId::from_static(ID)),
            max_claims: options.max_claims,
            salience_context: options.salience_context,
            salience_floor: options.salience_floor,
            claim_contains: options.claim_contains,
            ..Policy::default()
        };
        let report = review_with_suppressions(
            &target,
            &Corpus::new(references)?,
            &policy,
            generator,
            decisions,
            cancel,
            Some(suppressions),
        )
        .await?;
        let mut result = CheckResult::default();
        result
            .errors
            .extend(report.errors.iter().cloned().map(ExecutionError::from));
        for evaluation in &report.evaluations {
            capture(evaluation, &linked, &mut result);
        }
        files.reviewed(report);
        Ok(result)
    }

    fn capture(evaluation: &Evaluation, linked: &[Arc<LinkedFile>], result: &mut CheckResult) {
        let span = evaluation.spans[0].clone();
        if evaluation.status == "failed" {
            result
                .errors
                .push(ExecutionError::from(evaluation.reason.clone()).at(span));
            return;
        }
        if let Some(error) = evaluation
            .coherence_warning
            .as_ref()
            .and_then(|warning| warning.error.as_ref())
        {
            result
                .errors
                .push(ExecutionError::from(error.clone()).at(span.clone()));
        }
        if !matches!(
            evaluation.status.as_str(),
            "contradiction" | "coherence_failure"
        ) {
            return;
        }
        let mut related = Vec::new();
        for evidence in &evaluation.evidence {
            for passage in &evidence.passages {
                related.push(linked[evidence.id].cited(passage.span.clone()));
            }
        }
        let paths = evaluation
            .evidence
            .iter()
            .map(|source| source.path.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        result.findings.push(Finding {
            rule_id: RuleId::from_static(ID),
            finding_code: Some(evaluation.status.clone().into()),
            reference_type: None,
            structured: None,
            message: format!("{} ({paths})", evaluation.reason),
            span,
            related,
            frequency: None,
            confidence: evaluation.scores.get("contradiction").copied(),
            fix: None,
        });
    }
}
