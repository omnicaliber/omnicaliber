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
    config::{Config, plugins::DocumentInputs},
    plugins::{Cancellation, Host, protocol},
};
use serde_json::Value;
use std::{collections::BTreeMap, ops::Range, path::Path};
// An envelope failure invalidates the response; item failures preserve siblings.
pub(super) type RuleFindings = Result<crate::plugins::WorkerResult<Diagnostic>, String>;
/// A file's prose for worker rules, with the extraction errors beside it.
pub(super) type WorkerProse = Result<(ProseView, Vec<String>), String>;

#[derive(Default)]
pub(super) struct ParsedInputs {
    tree: Option<Result<Vec<protocol::MarkdownNode>, String>>,
    front_matter: Option<Result<protocol::FrontMatter, String>>,
    data: Option<Result<protocol::ParsedData, String>>,
}

fn with_extraction_errors(result: RuleFindings, errors: Option<&Vec<String>>) -> RuleFindings {
    let Some(errors) = errors.filter(|errors| !errors.is_empty()) else {
        return result;
    };
    let mut result = result.unwrap_or_else(|error| crate::plugins::WorkerResult {
        findings: vec![Err(error)],
        dependencies: None,
        targets_examined: None,
    });
    result.findings.extend(errors.iter().cloned().map(Err));
    Ok(result)
}

fn requested<T>(required: bool, input: Option<&Result<T, String>>) -> Result<Option<&T>, &String> {
    input.filter(|_| required).map(Result::as_ref).transpose()
}

fn markdown_tree(
    host: &Host,
    path: &Path,
    source: &str,
) -> Result<Vec<protocol::MarkdownNode>, String> {
    use crate::{
        artifacts::markdown::{Document, LinkKind, NodeKind as N},
        formats::Format,
    };
    use protocol::MarkdownNodeKind as K;

    if !matches!(
        Format::from_extension(&host.extension(path)),
        Some(Format::Markdown)
    ) {
        return Err("markdown_tree@1 requires Markdown".into());
    }
    let document = Document::parse_with_front_matter(source).map_err(|error| error.to_string())?;
    document
        .nodes()
        .iter()
        .enumerate()
        .map(|(id, node)| {
            let mut level = None;
            let kind = match node.kind() {
                N::Document => K::Document,
                N::Paragraph => K::Paragraph,
                N::Heading(value) => {
                    level = std::num::NonZeroU64::new(u64::from(*value));
                    K::Heading
                }
                N::Table => K::Table,
                N::TableHead => K::TableHead,
                N::TableRow => K::TableRow,
                N::TableCell => K::TableCell,
                N::BlockQuote => K::BlockQuote,
                N::List(_) => K::List,
                N::Item => K::Item,
                N::CodeBlock(Some(_)) => K::FencedCode,
                N::CodeBlock(None) => K::IndentedCode,
                N::HtmlBlock => K::HtmlBlock,
                N::FootnoteDefinition(_) => K::FootnoteDefinition,
                N::Emphasis => K::Emphasis,
                N::Strong => K::Strong,
                N::Link(_) => K::Link,
                N::Image(_) => K::Image,
                N::Text(_) => K::Text,
                N::Code(_) => K::InlineCode,
                N::Html(_) => K::Html,
                N::InlineHtml(_) => K::InlineHtml,
                N::FootnoteReference(_) => K::FootnoteReference,
                N::SoftBreak => K::SoftBreak,
                N::HardBreak => K::HardBreak,
                N::ThematicBreak => K::ThematicBreak,
                N::JsxBlock(_)
                | N::InlineJsx(_)
                | N::ExpressionBlock(_)
                | N::InlineExpression(_)
                | N::Esm(_) => return Err("unexpected MDX node in Markdown".into()),
            };
            let (destination, link_kind) = match node.kind() {
                N::Link(link) | N::Image(link) => {
                    use protocol::MarkdownNodeLinkKind as L;
                    let syntax = match link.kind {
                        LinkKind::Inline => L::Inline,
                        LinkKind::Reference => L::Reference,
                        LinkKind::Collapsed => L::Collapsed,
                        LinkKind::Shortcut => L::Shortcut,
                        LinkKind::Autolink => L::Autolink,
                        LinkKind::Email => L::Email,
                    };
                    (Some(link.destination.to_string()), Some(syntax))
                }
                _ => (None, None),
            };
            let span = node.span();
            Ok(protocol::MarkdownNode {
                destination,
                link_kind,
                definition_span: document
                    .definition_spans
                    .get(&id)
                    .map(|span| protocol::Span {
                        start: span.start as u64,
                        end: span.end as u64,
                    }),
                kind,
                level,
                parent: node.parent().map(|index| index as u64),
                span: protocol::Span {
                    start: span.start as u64,
                    end: span.end as u64,
                },
            })
        })
        .collect()
}

type ParsedViews<'a> = (
    Option<&'a protocol::FrontMatter>,
    Option<&'a protocol::ParsedData>,
    Option<&'a [protocol::MarkdownNode]>,
);

impl ParsedInputs {
    fn requested_tree(
        tree: &mut Option<Result<Vec<protocol::MarkdownNode>, String>>,
        required: bool,
        parse: impl FnOnce() -> Result<Vec<protocol::MarkdownNode>, String>,
    ) -> Result<Option<&[protocol::MarkdownNode]>, String> {
        required
            .then(|| tree.get_or_insert_with(parse).as_deref())
            .transpose()
            .map_err(Clone::clone)
    }

    pub(super) fn get(
        &mut self,
        host: &Host,
        inputs: DocumentInputs,
        path: &Path,
        source: &str,
    ) -> Result<ParsedViews<'_>, String> {
        let fields = inputs
            .front_matter
            .then(|| {
                self.front_matter
                    .get_or_insert_with(|| crate::plugins::front_matter(source))
                    .as_ref()
            })
            .transpose()
            .map_err(Clone::clone)?;
        let data = inputs
            .data
            .then(|| {
                self.data
                    .get_or_insert_with(|| host.data(path, source))
                    .as_ref()
            })
            .transpose()
            .map_err(Clone::clone)?;
        let tree = Self::requested_tree(&mut self.tree, inputs.markdown_tree, || {
            markdown_tree(host, path, source)
        })?;
        Ok((fields, data, tree))
    }
}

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

    /// Run the rules that check the document itself. A plugin receives the
    /// document once for all its rules that read the same inputs. `prose` keeps
    /// the file's prose view for the caller.
    pub(super) async fn check_document_rules(
        &self,
        config: &Config,
        (path, source): (&Path, Option<&str>),
        facts: &mut crate::plugins::FactCache,
        prose: &mut Option<WorkerProse>,
        cancellation: &Cancellation,
    ) -> BTreeMap<String, RuleFindings> {
        let mut results = BTreeMap::new();
        let mut snapshot = None;
        let mut groups: BTreeMap<_, Vec<(&str, &Value)>> = BTreeMap::new();
        for (id, settings) in &config.rules {
            let inputs = match self.rule_definition(id) {
                Ok(rule) => rule.document(),
                Err(error) => {
                    results.insert(id.clone(), Err(error));
                    continue;
                }
            };
            let Some(inputs) = inputs else { continue };
            let Some(source) = source else {
                let needs = if inputs.source {
                    "source"
                } else if inputs.prose {
                    "prose"
                } else if inputs.data {
                    "data"
                } else {
                    "front_matter"
                };
                results.insert(id.clone(), Err(format!("{needs} checks require UTF-8")));
                continue;
            };
            let snapshot =
                snapshot.get_or_insert_with(|| evidence::Snapshot::new(source.as_bytes()));
            record_primary(facts, id, path, snapshot);
            let plugin = id.split_once('/').map_or(id.as_str(), |(plugin, _)| plugin);
            groups
                .entry((plugin, inputs))
                .or_default()
                .push((id, settings.effective_options()));
        }
        let Some(source) = source else { return results };
        let captured = super::capture::Fragments::new(source);
        let mut parsed = ParsedInputs::default();
        let comments = if groups.keys().any(|(_, inputs)| inputs.comment_spans) {
            Some(
                self.document_comments(path, source, facts, cancellation)
                    .await,
            )
        } else {
            None
        };
        for ((_, inputs), rules) in groups {
            if inputs.prose && prose.is_none() {
                *prose = Some(self.worker_prose(path, source, facts, cancellation).await);
            }
            let prose = requested(inputs.prose, prose.as_ref());
            let spans = requested(inputs.comment_spans, comments.as_ref());
            let parsed_inputs = parsed.get(self, inputs, path, source);
            let (prose, spans, fields, data, tree) = match (prose, spans, &parsed_inputs) {
                (Ok(view), Ok(spans), Ok((fields, data, tree))) => {
                    (view, spans, *fields, *data, *tree)
                }
                (Err(error), _, _) | (_, Err(error), _) | (_, _, Err(error)) => {
                    results.extend(
                        rules
                            .iter()
                            .map(|(id, _)| ((*id).into(), Err(error.clone()))),
                    );
                    continue;
                }
            };
            let view = prose.map(|(view, _)| view);
            // Prose and ranges share the same parser diagnostics.
            let errors = prose
                .map(|(_, errors)| errors)
                .or_else(|| spans.map(|comments| &comments.errors));
            let sent = (view, fields, data, spans, tree);
            let checked = self
                .check_document(&rules, (path, source), sent, cancellation, |id, finding| {
                    self.ground(id, finding, source, &captured, view, inputs)
                })
                .await;
            let producer = self.document_producer(path, inputs, facts);
            for ((id, _), result) in rules.into_iter().zip(checked) {
                let result = result.inspect(|result| {
                    if let Some(primary) = facts
                        .dependencies
                        .get_mut(id)
                        .and_then(|map| map.get_mut("primary"))
                    {
                        primary.evaluation = Some(serde_json::json!({
                            "document_rule": result.dependencies,
                            "producer": producer,
                        }));
                    }
                });
                results.insert(id.into(), with_extraction_errors(result, errors));
            }
        }
        results
    }

    fn document_producer(
        &self,
        path: &Path,
        inputs: DocumentInputs,
        facts: &crate::plugins::FactCache,
    ) -> Value {
        let adapter = if inputs.prose || inputs.comment_spans {
            self.settings().formats.get(&self.extension(path))
        } else {
            None
        };
        adapter.map_or_else(
            || serde_json::json!("host"),
            |selection| {
                serde_json::json!({
                    "id": selection.id,
                    "dependencies": facts.adapter_dependencies,
                })
            },
        )
    }

    /// Run one rule that reads declared or planned facts.
    pub(super) async fn check_fact_rule(
        &self,
        id: &str,
        settings: &crate::config::RuleConfig,
        (path, source): (&Path, Option<&str>),
        facts: &mut crate::plugins::FactCache,
        artifact: &mut ArtifactAccumulator,
        cancellation: &Cancellation,
    ) -> RuleFindings {
        if cancellation.cancelled() {
            return Err("cancelled".into());
        }
        let prepared = self
            .prepare_rule_facts(id, path, source, facts, settings, cancellation)
            .await?;
        let (findings, outcomes) = self
            .check_fact_inputs(
                id,
                settings.effective_options(),
                &prepared,
                cancellation,
                |finding| fact_diagnostic(id, finding, self.rule_producer(id)?),
            )
            .await?;
        for outcome in outcomes {
            let message = format!("{}: {}: {}", outcome.target, outcome.status, outcome.reason);
            artifact.fail(Failure {
                status: outcome.status,
                ..Failure::rule(outcome.rule.clone(), message)
            });
            facts.outcomes.push(outcome);
        }
        Ok(findings)
    }

    /// Anchor a document rule's finding to the file's bytes.
    #[allow(
        clippy::too_many_arguments,
        reason = "a finding is checked against everything that its rule was sent"
    )]
    fn ground(
        &self,
        id: &str,
        finding: protocol::Finding,
        source: &str,
        captured: &super::capture::Fragments<'_>,
        prose: Option<&ProseView>,
        inputs: DocumentInputs,
    ) -> Result<Diagnostic, String> {
        let whole_file = matches!(finding.location, protocol::FindingLocation::FileLocation(_));
        let mut separators = Vec::new();
        let (spans, fix) = match finding.location {
            protocol::FindingLocation::ProseLocation(location) => {
                let (prose, spans) = prose_spans(&location, prose, &mut separators)?;
                (spans, map_fix(finding.fix, |span| prose.edit_target(span))?)
            }
            protocol::FindingLocation::SourceLocation(location) => (
                vec![source_span(&location, source, inputs).map_err(|error| {
                    format!("{error}; use a file location for a problem that no text shows")
                })?],
                map_fix(finding.fix, |span| source_edit(source, span))?,
            ),
            // The evidence for a whole file is the empty span at its start.
            protocol::FindingLocation::FileLocation(_) => (
                std::iter::once(0..0).collect(),
                map_fix(finding.fix, |span| source_edit(source, span))?,
            ),
        };
        let fragments = if whole_file {
            vec![whole_file_fragment(captured)?]
        } else {
            spans
                .into_iter()
                .map(|span| captured.capture(span))
                .collect::<Result<Vec<_>, String>>()?
        };
        let mut diagnostic = Diagnostic::new(
            self.rule_producer(id)?,
            crate::rule_id::RuleId::new(id)?,
            finding.message,
            fragments,
        )?;
        diagnostic.finding_code = finding.code;
        diagnostic.fix = fix;
        diagnostic.whole_file = whole_file;
        diagnostic.prose_separators = separators;
        Ok(diagnostic)
    }
}

/// Map a location in the prose to the file's bytes.
pub(super) fn prose_spans<'a>(
    location: &protocol::ProseLocation,
    prose: Option<&'a ProseView>,
    separators: &mut Vec<usize>,
) -> Result<(&'a ProseView, Vec<Range<usize>>), String> {
    let prose = prose.ok_or("a prose location requires the prose input")?;
    let spans = prose
        .occurrence_with_separators(offsets(&location.span)?, |i| separators.push(i))
        .map_err(|e| e.to_string())?
        .spans;
    Ok((prose, spans))
}

/// Check a location in the file's own text.
pub(super) fn source_span(
    location: &protocol::SourceLocation,
    source: &str,
    inputs: DocumentInputs,
) -> Result<Range<usize>, String> {
    if !inputs.source && !inputs.front_matter && !inputs.data && !inputs.references {
        return Err("a source location requires source, front_matter, data or references".into());
    }
    let span = offsets(&location.span)?;
    if span.is_empty() || source.get(span.clone()).is_none() {
        return Err(format!(
            "source span {}..{} must cover whole characters of the file",
            span.start, span.end
        ));
    }
    Ok(span)
}

/// The evidence for a whole file: the empty span at its start, without the text there.
pub(super) fn whole_file_fragment(
    captured: &super::capture::Fragments<'_>,
) -> Result<Fragment, String> {
    let mut fragment = captured.capture(0..0)?;
    fragment.context.clear();
    fragment.context_occurrences = 1;
    Ok(fragment)
}

fn offsets(span: &protocol::Span) -> Result<Range<usize>, String> {
    let offset = |value| usize::try_from(value).map_err(|_| "span offset overflow");
    Ok(offset(span.start)?..offset(span.end)?)
}

/// An edit must fall on character boundaries of the file. It may be an insertion.
fn source_edit(source: &str, span: Range<usize>) -> Option<Range<usize>> {
    source.get(span.clone()).map(|_| span)
}

/// Map a worker-declared fix to source spans (ADR 0019). `target` maps one edit,
/// including a zero-width insertion, to a byte-exact source range or nothing. A
/// fix is dropped (returns `Ok(None)`) when any edit has no such target, since an
/// edit must address source bytes and must not overwrite more than the worker
/// intended. Only a span-offset overflow is a hard error.
fn map_fix(
    declared: Option<protocol::Fix>,
    target: impl Fn(Range<usize>) -> Option<Range<usize>>,
) -> Result<Option<fix::Fix>, String> {
    let Some(declared) = declared else {
        return Ok(None);
    };
    let mut edits = Vec::with_capacity(declared.edits.len());
    for edit in declared.edits {
        let Some(span) = target(offsets(&edit.span)?) else {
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
    let mut diagnostic = Diagnostic::new(
        producer,
        crate::rule_id::RuleId::new(id)?,
        finding.message,
        fragments,
    )?;
    diagnostic.finding_code = finding.code;
    Ok(diagnostic)
}

fn record_primary(
    facts: &mut crate::plugins::FactCache,
    id: &str,
    path: &Path,
    snapshot: &evidence::Snapshot,
) {
    facts.dependencies.entry(id.into()).or_default().insert(
        "primary".into(),
        super::run_results::InputSource {
            evaluation: None,
            source: "primary".into(),
            path: path.display().to_string(),
            snapshot: Some(snapshot.clone()),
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
            Ok(result) => {
                if let Some(count) = result.targets_examined {
                    artifact.worker_targets.insert(id.clone(), count);
                }
                artifact.record(&id, result.findings);
            }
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

    #[test]
    fn markdown_tree_parses_once_per_snapshot_even_on_failure() {
        for count in [0, 1, 4] {
            for success in [true, false] {
                let mut cache = ParsedInputs::default();
                let mut parses = 0;
                for index in 0..5 {
                    let tree = ParsedInputs::requested_tree(&mut cache.tree, index < count, || {
                        parses += 1;
                        if success {
                            Ok(Vec::new())
                        } else {
                            Err("invalid frontmatter".into())
                        }
                    });
                    if index >= count {
                        assert!(matches!(tree, Ok(None)));
                    } else {
                        assert_eq!(tree.is_ok(), success);
                    }
                }
                assert_eq!(parses, usize::from(count > 0));
            }
        }
    }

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
                services: crate::rule_services::RuleServices::of(&[
                    crate::rule_services::RuleService::DecisionModel,
                ]),
                severity: crate::severity::Severity::Warning,
                locality: crate::rules::Locality::Document,
                fix_safety: None,
                confidence_threshold: Some(0.8),
                supports_confidence_threshold: true,
                available_in_browser: false,
                supports_comment_bodies: false,
                on_by_default: false,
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

    #[tokio::test]
    async fn worker_identity_and_imports_refresh_after_admission() {
        use super::super::worker_stage::{ViewDirectives, WorkerInputs};
        use crate::formats::Format;
        use futures_util::FutureExt as _;
        use serde_json::json;
        use std::fs;

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let path = root.join("input.md");
        let helper = root.join("helper.py");
        let sibling = root.join("sibling.py");
        fs::write(&helper, "value = 'old'").unwrap();
        fs::write(&sibling, "").unwrap();
        fs::write(
            root.join("worker.py"),
            r"import helper, json, sys
for line in sys.stdin:
    request = json.loads(line)
    result = {'findings': [{'message': helper.value, 'location': {'kind': 'file'}}]}
    print(json.dumps(dict(protocol=2, id='demo', version='1.0.0', export='check',
                          request=request['request'], result=result)), flush=True)
",
        )
        .unwrap();
        fs::write(root.join("plugin.json"), json!({
            "protocol": 2, "id": "demo", "version": "1.0.0",
            "command": ["python3", "./worker.py"],
            "rules": {
                "check": {"requires": ["source"], "options_schema": {}, "implementation_files": ["helper.py"]},
                "sibling": {"requires": ["source"], "options_schema": {}, "implementation_files": ["sibling.py"]}
            }
        }).to_string()).unwrap();
        let policy = root.join("policy.json");
        fs::write(
            &policy,
            json!({
                "source_memory_mib": 1,
                "plugins": [{"manifest": "plugin.json", "version": "1.0.0"}],
                "rules": {"demo/check": {}}
            })
            .to_string(),
        )
        .unwrap();
        let host = Host::load(crate::test_registry(), &policy).unwrap();
        let rules = host
            .configuration()
            .select(Some(&path), &[])
            .unwrap()
            .workers;
        let cancel = Cancellation::default();
        let check = || {
            host.run_stage(
                Format::Markdown,
                b"text",
                WorkerInputs {
                    rules: &rules,
                    path: Some(&path),
                    admission: None,
                    planning: false,
                },
                ViewDirectives::Checked,
                &cancel,
            )
        };
        let first = check().await.report;
        assert_eq!(first.artifacts()[0].findings()[0].message, "old");
        let permit = host.admit(&path, Some(4), &rules, &cancel).await;
        let mut waiting = std::pin::pin!(check());
        assert!(waiting.as_mut().now_or_never().is_none());
        fs::write(&helper, "value = 'updated'").unwrap();
        drop(permit);
        let updated = waiting.await.report;
        assert_eq!(updated.artifacts()[0].findings()[0].message, "updated");
        assert_ne!(
            first.artifacts()[0].evaluation_identities(),
            updated.artifacts()[0].evaluation_identities()
        );
        fs::remove_file(&sibling).unwrap();
        for value in ["missing sibling", "still missing sibling"] {
            fs::write(&helper, format!("value = '{value}'")).unwrap();
            let report = check().await.report;
            assert_eq!(report.artifacts()[0].findings()[0].message, value);
        }
        fs::write(&sibling, "").unwrap();
        fs::write(&helper, "value = 'restored'").unwrap();
        assert_eq!(
            check().await.report.artifacts()[0].findings()[0].message,
            "restored"
        );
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
            reference_type: None,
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
        let fix = map_fix(Some(declared(&[(0, 0, "Z")])), |span| {
            prose().edit_target(span)
        })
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
        let fix = map_fix(Some(declared(&[(0, 2, "AB")])), |span| {
            prose().edit_target(span)
        })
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
            map_fix(Some(declared(&[(2, 3, "z")])), |span| prose()
                .edit_target(span))
            .unwrap(),
            None
        );
    }

    #[test]
    fn one_unmappable_edit_drops_the_whole_atomic_fix() {
        assert_eq!(
            map_fix(Some(declared(&[(0, 2, "AB"), (2, 3, "z")])), |span| prose()
                .edit_target(span))
            .unwrap(),
            None
        );
    }
}
