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
    artifacts::{
        evidence::{RepresentationKind, Snapshot},
        html, markdown,
        text::TextSource,
    },
    cancellation::Cancellation,
    config::{Config, WorkerRule},
    extractors::ConfiguredPrograms,
    finding_management::{
        suppressions::{DirectiveError, Suppressions},
        unused_suppression::OtherStage,
    },
    formats::Format,
    plugins::{Admission, FactCache, Host, resolved_path},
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
    /// List the rules as planned and start no worker.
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
enum Directives<'a> {
    /// Directives that cover the whole document.
    Document(Box<dyn TextSource + 'a>, Suppressions),
    /// Directives in each comment body, which cover only that body.
    Bodies(Vec<Body>),
}

struct Body {
    text: String,
    mappings: Vec<(Range<usize>, Range<usize>)>,
    suppressions: Suppressions,
}

impl Directives<'_> {
    /// The position at which a directive hides a finding on `span`, if one does.
    fn hidden(&self, rule: &str, span: &Range<usize>) -> Option<usize> {
        match self {
            Self::Document(document, suppressions) => suppressions
                .suppressed(document.as_ref(), rule, span.start)
                .then_some(span.start),
            // Evidence for a whole comment starts at its marker, so use the
            // first body text that the finding covers. A block comment's opening
            // line can be blank.
            Self::Bodies(bodies) => bodies.iter().find_map(|body| {
                let (derived, source) = body.mappings.iter().find(|(derived, source)| {
                    source.end > span.start
                        && source.start < span.end
                        && !body.text[derived.clone()].trim().is_empty()
                })?;
                let offset = span.start.max(source.start);
                body.suppressions
                    .suppressed(
                        body.text.as_str(),
                        rule,
                        derived.start + (offset - source.start),
                    )
                    .then_some(offset)
            }),
        }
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
        let path = inputs.path.unwrap_or_else(|| Path::new("-"));
        let config = self
            .file_settings(inputs.path)?
            .with_rules(|id| inputs.rules.iter().any(|rule| rule.id().as_str() == id));
        if inputs.planning {
            let artifact = self.stage_artifact(path, &config, cancel)?;
            return Ok(StageResult {
                report: RunReport::new(vec![artifact.finish()], true),
                directives: OtherStage::default(),
            });
        }
        if let ConfiguredPrograms::Blocked { hint } = self.programs() {
            return self.blocked(path, &config, hint, cancel);
        }
        let mut artifact = self.stage_artifact(path, &config, cancel)?;
        artifact.capture_snapshot(Snapshot::new(bytes));
        let admission = match admission {
            Some(admission) => admission,
            None => {
                self.admit(path, Some(bytes.len() as u64), inputs.rules, cancel)
                    .await
            }
        };
        let (sources, _reservation) = admission.capture(path, bytes)?;
        let before = self.implementation_revisions(path, &config, cancel);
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
                None => {
                    self.check_fact_rule(id, settings, (path, source), &mut facts, cancel)
                        .await
                }
            };
            results.push((id.clone(), result));
        }
        Self::localize(path, &mut results);
        let suppressed = match self
            .suppress(
                path,
                format,
                source,
                &mut results,
                views,
                &mut facts,
                cancel,
            )
            .await
        {
            Ok((suppressed, invalid)) => {
                if let Some(source) = source {
                    let text = super::linked_source::Text::new(source);
                    let mut sink = super::capture::CheckSink::new(&text, &mut artifact);
                    for error in super::capture::directive_errors(source, invalid) {
                        sink.error(error);
                    }
                }
                suppressed
            }
            Err(error) => {
                artifact.fail(Failure::stage(FailureSubject::Comments, error));
                Vec::new()
            }
        };
        if let (Some(source), Some(Ok((view, _)))) = (source, &prose) {
            super::capture::unread(&mut artifact, source, view.unread());
        }
        collect_results(&mut artifact, results);
        let after = self.implementation_revisions(path, &config, cancel);
        let report = finish_artifact(artifact, facts, &before, &after);
        let (completed, failed) = config.rules.keys().cloned().partition(|id| {
            report
                .completed()
                .iter()
                .any(|completed| completed.as_str() == id)
        });
        Ok(StageResult {
            report: RunReport::new(vec![report], false),
            directives: OtherStage {
                completed,
                failed,
                suppressed,
            },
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
            .flatten()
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
    /// rule and position, and the invalid directives that no view reports.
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
        views: ViewDirectives,
        facts: &mut FactCache,
        cancel: &Cancellation,
    ) -> Result<(Vec<(String, usize)>, Vec<DirectiveError>), String> {
        let found = results
            .iter()
            .any(|(_, result)| result.as_ref().is_ok_and(|found| !found.is_empty()));
        let Some(source) = source.filter(|_| found || views == ViewDirectives::Unread) else {
            return Ok(Default::default());
        };
        let Some(directives) = self.directives(path, format, source, facts, cancel).await? else {
            return Ok(Default::default());
        };
        let invalid = match &directives {
            Directives::Bodies(bodies) if views == ViewDirectives::Unread => {
                let known = self.known_rules();
                bodies
                    .iter()
                    .flat_map(|body| {
                        let errors = body.suppressions.errors(Some(&known));
                        errors.into_iter().map(|error| {
                            let span =
                                crate::artifacts::text::original_span(&body.mappings, error.span)?;
                            Ok(DirectiveError { span, ..error })
                        })
                    })
                    .collect::<Result<_, String>>()?
            }
            // `lint_file` reports a document's.
            _ => Vec::new(),
        };
        let mut suppressed = Vec::new();
        for (id, result) in results {
            let Ok(findings) = result else { continue };
            findings.retain(|finding| {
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
        Ok((suppressed, invalid))
    }

    async fn directives<'a>(
        &self,
        path: &Path,
        format: Format,
        source: &'a str,
        facts: &mut FactCache,
        cancel: &Cancellation,
    ) -> Result<Option<Directives<'a>>, String> {
        if self.comment_adapter(path)? {
            let extraction = self.cached_comments(path, source, facts, cancel).await?;
            let bodies = extraction
                .comments
                .iter()
                .map(|comment| {
                    let (text, mappings) = super::comments::body(source, comment)?;
                    let suppressions = Suppressions::new(&markdown::Document::parse(&text));
                    Ok(Body {
                        text,
                        mappings,
                        suppressions,
                    })
                })
                .collect::<Result<_, String>>()?;
            return Ok(Some(Directives::Bodies(bodies)));
        }
        Ok(match format {
            Format::Markdown => {
                let document = markdown::Document::parse(source);
                let suppressions = Suppressions::new(&document);
                Some(Directives::Document(Box::new(document), suppressions))
            }
            Format::Mdx => {
                // The view reports malformed MDX.
                let Ok(document) = markdown::Document::parse_mdx(source) else {
                    return Ok(None);
                };
                let suppressions = Suppressions::new(&document);
                Some(Directives::Document(Box::new(document), suppressions))
            }
            Format::Html => {
                // The view reports malformed HTML.
                let Ok(document) = html::Document::parse(source) else {
                    return Ok(None);
                };
                let suppressions =
                    Suppressions::from_comments(&document, document.structure().comments());
                Some(Directives::Document(Box::new(document), suppressions))
            }
            _ => None,
        })
    }
}
