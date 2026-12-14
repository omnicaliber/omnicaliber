//! Runs rules over the text of a file as written, whatever its format.
//!
//! The stage runs before the file's views. A parse error therefore doesn't hide
//! its findings, and the views can count the directives that it used when they
//! judge unused ones.
//!
//! [`super::views::lint_file`] runs the stage for hosts with plugins. A host that
//! runs a file's other rules itself, such as the browser, calls
//! [`lint_source_text`].
use std::sync::Arc;

#[cfg(not(target_arch = "wasm32"))]
use super::views::{FileInput, HostServices};
use super::{
    capture::{self, CheckSink},
    input::{InputDocument, parse_text},
    linked_source::{self, Text, format_facts},
    rule_executor::{Executor, attribute, distinct, other_stage},
    run_results::{Failure, FailureSubject, RunReport},
};
use crate::{
    artifacts::{
        markdown,
        text::{ProseArtifact, SourceComment},
    },
    finding_management::{suppressions::Suppressions, unused_suppression::OtherStage},
    formats::Format,
    plugins::{comments::span, protocol::ExtractedComments},
    rule_id::KnownRules,
    rules::{CheckResult, Rule, catalog::Analysis},
};
#[cfg(not(target_arch = "wasm32"))]
use crate::{
    cancellation::Cancellation, decisions::OpenRouter, formats::View, plugins::AdaptedView,
};

/// What a stage that runs before the views leaves for them and the final report.
pub(super) struct StageResult {
    pub report: RunReport,
    pub directives: OtherStage,
}

/// Let the built-in suppression finalizer count what the stage did, beside the
/// stages that it already knows about.
pub(super) fn share_directives(
    rules: &[crate::rules::Rule],
    directives: OtherStage,
) -> Vec<crate::rules::Rule> {
    let mut all = other_stage(rules).cloned().unwrap_or_default();
    all.extend(directives);
    let directives = Arc::new(all);
    rules
        .iter()
        .map(|rule| rule.clone().with_other_stage(&directives))
        .collect()
}

/// Run the source-text rules among `rules`. Returns their report, which is
/// absent when there are none, and the other rules. The caller runs those on the
/// file's view and combines both reports.
///
/// The returned rules know which directives this stage used. When there are
/// none, no view reads the file's directives, so the report has their mistakes.
#[must_use]
pub fn lint_source_text(
    format: Format,
    source: &str,
    rules: &[Rule],
    planning: bool,
) -> (Option<RunReport>, Vec<Rule>) {
    let (selected, others): (Vec<_>, Vec<_>) = rules.iter().cloned().partition(reads);
    if selected.is_empty() {
        return (None, others);
    }
    let text = Text::new(source);
    let results = check(&text, &selected);
    let comments = found(&results).then(|| native_comments(format, source));
    let stage = finish(
        format,
        &text,
        &selected,
        results,
        comments,
        !others.is_empty(),
        planning,
    );
    let mut report = stage.report;
    if others.is_empty()
        && let Some(mistakes) = directive_mistakes(
            format,
            source,
            crate::rule_definition::known_rules(&selected),
        )
    {
        report = report.combine(mistakes);
    }
    (Some(report), share_directives(&others, stage.directives))
}

/// The file's text, and the rules that this stage runs on it. `None` leaves
/// every rule to the views, which report input that isn't text.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn select<'a>(
    format: Format,
    input: FileInput<'a>,
    rules: &[Rule],
) -> Option<(&'a str, Vec<Rule>)> {
    let FileInput::Bytes(bytes) = input else {
        return None;
    };
    if !format.views().contains(&View::SourceText) {
        return None;
    }
    let selected: Vec<_> = rules.iter().filter(|rule| reads(rule)).cloned().collect();
    if selected.is_empty() {
        return None;
    }
    Some((std::str::from_utf8(bytes).ok()?, selected))
}

/// Whether `rule` reads a file's text as written.
pub(super) fn reads(rule: &Rule) -> bool {
    rule.metadata().analysis() == Analysis::SourceText
}

/// Run `rules` on `source`, reading a configured format's comments through its
/// adapter. See [`finish`] for `comments_read`.
#[cfg(not(target_arch = "wasm32"))]
pub(super) async fn run(
    format: Format,
    source: &str,
    rules: &[Rule],
    comments_read: bool,
    services: HostServices<'_>,
    cancel: &Cancellation,
) -> StageResult {
    let text = Text::new(source);
    let results = check(&text, rules);
    let comments = if found(&results) {
        Some(comments(format, source, services, cancel).await)
    } else {
        None
    };
    let planning = services.provider.is_some_and(OpenRouter::planning);
    finish(
        format,
        &text,
        rules,
        results,
        comments,
        comments_read,
        planning,
    )
}

fn check<'a>(text: &Text<'_>, rules: &'a [Rule]) -> Vec<(&'a Rule, CheckResult)> {
    distinct(rules)
        .filter_map(|rule| match rule.executor() {
            Executor::SourceText(check) => Some((rule, check(text))),
            _ => None,
        })
        .collect()
}

/// Whether there is a finding that a directive can hide. Otherwise the stage
/// doesn't read the comments, because an adapter is slow to start.
fn found(results: &[(&Rule, CheckResult)]) -> bool {
    results
        .iter()
        .any(|(_, result)| !result.findings.is_empty())
}

/// Apply the directives in `comments`, if they were read, and capture the
/// results. `comments_read` says whether another rule reads each comment of
/// source code as Markdown, and so reports the invalid directives there.
fn finish(
    format: Format,
    text: &Text<'_>,
    rules: &[Rule],
    mut results: Vec<(&Rule, CheckResult)>,
    comments: Option<Result<Comments, String>>,
    comments_read: bool,
    planning: bool,
) -> StageResult {
    let mut artifact = capture::begin(text, &crate::rules::rule_ids(rules))
        .with_finding_policy(capture::rule_policy(rules))
        .with_identities(super::evaluation_identities(rules));
    let mut hidden = Vec::new();
    match comments {
        Some(Ok(comments)) => {
            let suppressions = Suppressions::from_comments(text, comments.all());
            for (rule, result) in &mut results {
                result.findings.retain(|finding| {
                    !suppressions.suppressed(text, rule.id(), finding.span.start)
                });
            }
            hidden = suppressions.hidden();
            let unreported = if view_reads_directives(format) || comments_read {
                Suppressions::from_comments(text, comments.plain)
            } else {
                suppressions
            };
            let mistakes = capture::mistakes_for(text, &unreported, rules);
            let mut sink = CheckSink::new(text, &mut artifact);
            for error in mistakes {
                sink.error(error);
            }
        }
        Some(Err(error)) => artifact.fail(Failure::stage(FailureSubject::Comments, error)),
        None => {}
    }
    let mut sink = CheckSink::new(text, &mut artifact);
    for (rule, result) in results {
        sink.append(attribute(result, text, rule.id()));
    }
    StageResult {
        report: capture::finish(artifact, planning),
        directives: linked_source::directives(
            format,
            rules.iter().map(|rule| rule.id().to_owned()).collect(),
            Vec::new(),
            hidden,
        ),
    }
}

/// Whether the format's document view reads the same directives over the whole
/// file, so that it reports invalid and unused ones.
pub(super) fn view_reads_directives(format: Format) -> bool {
    matches!(
        format,
        Format::Markdown | Format::Mdx | Format::Html | Format::Svg
    )
}

/// Comments that can hold directives.
#[derive(Default)]
pub(super) struct Comments {
    /// Comments that the format's view also reads: those of a document, and
    /// HTML comments inside a code comment, which the view reads as Markdown.
    viewed: Vec<SourceComment>,
    /// The text of code, YAML, and TOML comments, which no view reads for
    /// directives. Rules of the linked-source stage accept them too.
    plain: Vec<SourceComment>,
}

impl Comments {
    /// Every comment in source order, so that a region can start in one form and
    /// end in the other.
    pub(super) fn all(&self) -> Vec<SourceComment> {
        let mut all = [self.viewed.as_slice(), &self.plain].concat();
        all.sort_by_key(|comment| comment.start);
        all
    }
}

/// The file's comments, read through its adapter if the format is configured.
#[cfg(not(target_arch = "wasm32"))]
pub(super) async fn comments(
    format: Format,
    source: &str,
    services: HostServices<'_>,
    cancel: &Cancellation,
) -> Result<Comments, String> {
    let Format::Configured(id) = format else {
        return native_comments(format, source);
    };
    if !id.comments {
        return Ok(Comments::default());
    }
    let plugins = services.plugins.ok_or("the host runs no plugins")?;
    match plugins.read_format(id, source, cancel).await? {
        AdaptedView::Comments(extraction) => code_comments(source, &extraction),
        AdaptedView::Prose(_) => Ok(Comments::default()),
    }
}

/// The file's comments, for formats that core reads itself. Malformed documents
/// have none, and their view reports the error. JSON, CSV, email, and plain text
/// have no comment syntax.
fn native_comments(format: Format, source: &str) -> Result<Comments, String> {
    match format {
        Format::Code(language) => {
            code_comments(source, &super::comments::extract(source, language))
        }
        Format::Configured(_) => Err("the host runs no plugins".into()),
        Format::Yaml | Format::Toml => Ok(Comments {
            plain: format_facts(format, source)?.map_or_else(Vec::new, |facts| facts.comments),
            ..Comments::default()
        }),
        _ => Ok(Comments {
            viewed: document_comments(format, source),
            ..Comments::default()
        }),
    }
}

/// The mistakes in a document's suppression comments, for a host that runs no
/// rule on the document's view. Otherwise that view reports them.
pub(super) fn directive_mistakes(
    format: Format,
    source: &str,
    known: Option<&KnownRules>,
) -> Option<RunReport> {
    let comments = document_comments(format, source);
    if comments.is_empty() {
        return None;
    }
    let mistakes = Suppressions::from_comments(source, comments).errors(known);
    if mistakes.is_empty() {
        return None;
    }
    let mut artifact = capture::begin(source, &[]);
    let text = Text::new(source);
    let mut sink = CheckSink::new(&text, &mut artifact);
    for error in capture::directive_errors(source, mistakes) {
        sink.error(error);
    }
    Some(capture::finish(artifact, false))
}

/// The comments of a document whose view reads directives over the whole file.
/// Other formats and malformed documents have none.
fn document_comments(format: Format, source: &str) -> Vec<SourceComment> {
    if !view_reads_directives(format) {
        return Vec::new();
    }
    match parse_text(format, source, &[]) {
        Ok(InputDocument::Markdown(document)) => document.comments(),
        Ok(InputDocument::Html(document)) => document.structure().comments().into_iter().collect(),
        Ok(InputDocument::Svg(document)) => document.comments(),
        _ => Vec::new(),
    }
}

fn code_comments(source: &str, extraction: &ExtractedComments) -> Result<Comments, String> {
    let mut comments = Comments::default();
    for comment in &extraction.comments {
        for fragment in &comment.fragments {
            comments.plain.push(SourceComment {
                start: span(source, &fragment.span)?.start,
                text: fragment.text.clone(),
            });
        }
        let (body, mappings) = super::comments::body(source, comment)?;
        if !body.contains("<!--") {
            continue;
        }
        for embedded in markdown::Document::parse(&body).comments() {
            let start = embedded.start..embedded.start + 1;
            comments.viewed.push(SourceComment {
                start: crate::artifacts::text::original_span(&mappings, start)?.start,
                text: embedded.text,
            });
        }
    }
    Ok(comments)
}
