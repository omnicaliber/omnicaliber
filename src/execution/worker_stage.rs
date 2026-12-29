//! Runs a file's worker rules beside its built-in views (ADR 0058).
//!
//! The stage reads the bytes that the views read. It runs before them, because
//! a directive that hides only a worker finding is still in use, and the views
//! judge unused directives when they finish.
use super::{
    plugins::{RuleFindings, WorkerProse, collect_results, finish_artifact},
    run_results::{Failure, FailureSubject, RunReport},
    source_text::StageResult,
};
use crate::{
    artifacts::evidence::{RepresentationKind, Snapshot},
    cancellation::Cancellation,
    config::{Config, WorkerRule},
    extractors::ConfiguredPrograms,
    finding_management::{
        suppressions::{FORBIDDEN, Suppressions},
        unused_suppression::OtherStage,
    },
    formats::Format,
    plugins::{Admission, FactCache, Host, no_path, resolved_path},
    rule_id::RuleId,
};
use std::{ops::Range, path::Path};

/// The worker rules to run on one file.
pub struct WorkerInputs<'a> {
    /// Enabled rules that can check the file.
    pub rules: &'a [WorkerRule],
    /// The file, absolute or relative to the process directory. Absent for
    /// standard input, which path overrides never match.
    pub path: Option<&'a Path>,
    /// Memory reserved before the host read the file. Without it, the stage
    /// reserves memory for the bytes that it receives.
    pub admission: Option<Admission>,
    /// Prepare inputs for model rules without asking for judgments.
    pub planning: bool,
}

/// How the file's built-in view treats directives.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ViewDirectives {
    /// The view reports invalid ones.
    Checked,
    /// No built-in rule opens the view, so the stage reports them.
    Unread,
}

impl StageResult {
    /// Every rule failed for the same reason.
    pub(super) fn failed(rules: &[WorkerRule], reason: &str) -> Self {
        Self {
            report: RunReport::not_run(
                "<input>",
                rules.iter().map(|rule| rule.id().clone()),
                reason,
            ),
            directives: OtherStage {
                failed: rules.iter().map(|rule| rule.id().to_string()).collect(),
                ..OtherStage::default()
            },
        }
    }
}

/// The file's directives, as its built-in view reads them.
struct Directives<'a> {
    text: super::linked_source::Text<'a>,
    suppressions: Suppressions,
    comments: Vec<(Range<usize>, usize)>,
}

impl Directives<'_> {
    fn hidden(&self, rule: &str, span: &Range<usize>) -> Option<usize> {
        // A whole-comment fact can start on an empty opening line.
        let offset = self
            .comments
            .binary_search_by_key(&span.start, |(range, _)| range.start)
            .ok()
            .map(|index| &self.comments[index])
            .filter(|(range, _)| range == span)
            .map_or(span.start, |(_, first)| *first);
        self.suppressions
            .suppressed(&self.text, rule, offset)
            .then_some(offset)
    }
}

impl Host {
    /// Run `inputs` on `bytes`. Every failure is recorded against the rules that
    /// it affects.
    pub(super) async fn run_stage(
        &self,
        format: Format,
        bytes: &[u8],
        mut inputs: WorkerInputs<'_>,
        views: ViewDirectives,
        cancel: &Cancellation,
    ) -> StageResult {
        let rules = inputs.rules;
        let admission = inputs.admission.take();
        self.stage(format, bytes, &inputs, admission, views, cancel)
            .await
            .unwrap_or_else(|error| StageResult::failed(rules, &error))
    }

    async fn stage(
        &self,
        format: Format,
        bytes: &[u8],
        inputs: &WorkerInputs<'_>,
        admission: Option<Admission>,
        views: ViewDirectives,
        cancel: &Cancellation,
    ) -> Result<StageResult, String> {
        let path = inputs.path.unwrap_or(no_path());
        let config = self
            .file_settings(inputs.path)?
            .with_rules(|id| inputs.rules.iter().any(|rule| rule.id().as_str() == id));
        if let ConfiguredPrograms::Blocked { hint } = self.programs() {
            return self.blocked(path, &config, hint, cancel);
        }
        let admission = match admission {
            Some(admission) => admission,
            None => {
                self.admit(path, Some(bytes.len() as u64), inputs.rules, cancel)
                    .await
            }
        };
        let (sources, _reservation) = admission.capture(path, bytes)?;
        let before = self.implementation_revisions(path, &config, cancel);
        let mut artifact = self.stage_artifact(path, &config, cancel)?;
        artifact.capture_snapshot(Snapshot::new(bytes));
        let mut facts = FactCache::with_sources(sources);
        let source = std::str::from_utf8(bytes).ok();
        let mut prose: Option<WorkerProse> = None;
        let mut checked = self
            .check_document_rules(&config, (path, source), &mut facts, &mut prose, cancel)
            .await;
        let mut results = Vec::new();
        for (id, settings) in &config.rules {
            let result = match checked.remove(id) {
                Some(result) => result,
                None if inputs.planning && !self.rule_definition(id)?.services.is_empty() => {
                    // Later questions can depend on earlier answers. Leave the
                    // rule selected and unpriced even when its inputs are ready.
                    match self
                        .prepare_rule_facts(id, path, source, &mut facts, settings, cancel)
                        .await
                    {
                        Ok(prepared) => {
                            let errors = prepared.extraction_errors();
                            if errors.is_empty() {
                                continue;
                            }
                            Err(errors.join("; "))
                        }
                        Err(error) => Err(error),
                    }
                }
                None => {
                    self.check_fact_rule(
                        id,
                        settings,
                        (path, source),
                        &mut facts,
                        &mut artifact,
                        cancel,
                    )
                    .await
                }
            };
            results.push((id.clone(), result));
        }
        Self::localize(path, &mut results);
        let mut directives = match self
            .suppress(
                path,
                format,
                source,
                &mut results,
                &config,
                &mut artifact,
                views,
                &mut facts,
                cancel,
            )
            .await
        {
            Ok(stage) => stage,
            Err(error) => {
                artifact.fail(Failure::stage(FailureSubject::Comments, error));
                OtherStage::default()
            }
        };
        if let (Some(source), Some(Ok((view, _)))) = (source, &prose) {
            super::capture::unread(&mut artifact, source, view.unread());
        }
        collect_results(&mut artifact, results);
        let after = self.implementation_revisions(path, &config, cancel);
        let report = finish_artifact(artifact, facts, &before, &after);
        (directives.completed, directives.failed) = config.rules.keys().cloned().partition(|id| {
            report
                .completed()
                .iter()
                .any(|completed| completed.as_str() == id)
        });
        Ok(StageResult {
            report: RunReport::new(vec![report], inputs.planning),
            directives,
        })
    }

    fn stage_artifact(
        &self,
        path: &Path,
        config: &Config,
        cancel: &Cancellation,
    ) -> Result<super::run_results::ArtifactAccumulator, String> {
        Ok(self
            .artifact_accumulator("<input>".into(), path, config, cancel)?
            .with_finding_policy(config.finding_policy(&self.registry)))
    }

    /// Fail each rule because this host can't start the program it names.
    fn blocked(
        &self,
        path: &Path,
        config: &Config,
        hint: &str,
        cancel: &Cancellation,
    ) -> Result<StageResult, String> {
        let mut artifact = self.stage_artifact(path, config, cancel)?;
        for id in config.rules.keys() {
            artifact.fail(Failure::rule(
                RuleId::new(id)?,
                self.blocked_rule(id, hint)?,
            ));
        }
        Ok(StageResult {
            report: RunReport::new(vec![artifact.finish()], false),
            directives: OtherStage {
                failed: config.rules.keys().cloned().collect(),
                ..OtherStage::default()
            },
        })
    }

    /// Anchor evidence from the checked file to the report's artifact. Evidence
    /// from a named source keeps that file's path.
    fn localize(path: &Path, results: &mut [(String, RuleFindings)]) {
        let Ok(resolved) = resolved_path(path) else {
            return;
        };
        for finding in results
            .iter_mut()
            .filter_map(|(_, result)| result.as_mut().ok())
            .flat_map(|result| &mut result.findings)
            .flatten()
        {
            for fragment in finding.fragments_mut() {
                if fragment.path.as_deref().map(Path::new) == Some(resolved.as_path()) {
                    fragment.path = None;
                }
            }
        }
    }

    /// Remove the findings that the file's directives hide. Return each one's
    /// rule and position. Report invalid directives that no view reads.
    #[allow(
        clippy::too_many_arguments,
        reason = "the file, its results, and the run's state stay explicit"
    )]
    async fn suppress(
        &self,
        path: &Path,
        format: Format,
        source: Option<&str>,
        results: &mut [(String, RuleFindings)],
        config: &Config,
        artifact: &mut super::run_results::ArtifactAccumulator,
        views: ViewDirectives,
        facts: &mut FactCache,
        cancel: &Cancellation,
    ) -> Result<OtherStage, String> {
        let found = results.iter().any(|(_, result)| {
            result
                .as_ref()
                .is_ok_and(|found| !found.findings.is_empty())
        });
        let mut protected = config
            .rules
            .iter()
            .filter(|(_, settings)| !settings.allow_inline_suppression)
            .map(|(id, _)| id.as_str())
            .peekable();
        let Some(source) = source.filter(|text| {
            found
                || views == ViewDirectives::Unread
                || (protected.peek().is_some() && text.contains("omnicaliber-disable"))
        }) else {
            return Ok(OtherStage::default());
        };
        let Some(mut directives) = self.directives(path, format, source, facts, cancel).await?
        else {
            return Ok(OtherStage::default());
        };
        directives.suppressions = directives.suppressions.protect(protected);
        let mut sink = super::capture::CheckSink::new(&directives.text, artifact);
        let reported = sink.forbidden(&directives.suppressions);
        if views == ViewDirectives::Unread
            && matches!(
                format,
                Format::Code(_) | Format::Configured(_) | Format::Yaml | Format::Toml
            )
        {
            let invalid = directives.suppressions.errors(Some(&self.known_rules()));
            for error in super::capture::directive_errors(source, invalid) {
                sink.error(error);
            }
        }
        if reported {
            artifact.mark_returned(&RuleId::from_static(FORBIDDEN));
        }
        let mut suppressed = Vec::new();
        for (id, result) in results {
            let Ok(result) = result else { continue };
            result.findings.retain(|finding| {
                let Ok(finding) = finding else { return true };
                let primary = finding.primary();
                if primary.path.is_some()
                    || primary.evidence.representation().kind() != RepresentationKind::Source
                {
                    return true;
                }
                let hidden = directives.hidden(id, &primary.span);
                suppressed.extend(hidden.map(|offset| (id.clone(), offset)));
                hidden.is_none()
            });
        }
        Ok(OtherStage {
            protected: directives.suppressions.into_protected(),
            suppressed,
            ..OtherStage::default()
        })
    }

    async fn directives<'a>(
        &self,
        path: &Path,
        format: Format,
        source: &'a str,
        facts: &mut FactCache,
        cancel: &Cancellation,
    ) -> Result<Option<Directives<'a>>, String> {
        let mut starts = Vec::new();
        let comments = if matches!(format, Format::Code(_) | Format::Configured(_)) {
            let extraction = match format {
                Format::Code(language) => super::comments::extract(source, language),
                _ if self.comment_adapter(path)? => {
                    self.cached_comments(path, source, facts, cancel).await?
                }
                _ => return Ok(None),
            };
            for comment in &extraction.comments {
                if let Some(first) = comment
                    .fragments
                    .iter()
                    .find(|part| !part.text.trim().is_empty())
                {
                    let span = crate::plugins::comments::span;
                    starts.push((
                        span(source, &comment.span)?,
                        span(source, &first.span)?.start,
                    ));
                }
            }
            super::source_text::code_comments(source, &extraction)?
        } else if matches!(
            format,
            Format::Yaml | Format::Toml | Format::Markdown | Format::Mdx | Format::Html
        ) {
            super::source_text::native_comments(format, source)?
        } else {
            return Ok(None);
        };
        let text = super::linked_source::Text::new(source);
        let suppressions = Suppressions::from_comments(&text, comments.all());
        Ok(Some(Directives {
            text,
            suppressions,
            comments: starts,
        }))
    }
}
