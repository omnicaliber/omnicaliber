//! Runs rules over the text of a file as written, whatever its format.
//!
//! The stage runs before the file's views. A parse error therefore doesn't hide
//! its findings, and the views can count the directives that it used when they
//! judge unused ones.
use super::{
    capture::{self, CheckSink},
    input::InputDocument,
    linked_source::{Text, format_facts},
    rule_executor::{Executor, attribute, distinct},
    run_results::{Failure, FailureSubject},
    views::{FileInput, HostServices, parse_text},
    worker_stage::StageResult,
};
use crate::{
    artifacts::{
        markdown,
        text::{ProseArtifact, SourceComment},
    },
    cancellation::Cancellation,
    decisions::OpenRouter,
    finding_management::{suppressions::Suppressions, unused_suppression::OtherStage},
    formats::{Format, View},
    plugins::{AdaptedView, comments::span, protocol::ExtractedComments},
    rules::{Rule, catalog::Analysis},
};

/// The file's text, and the rules that this stage runs on it. `None` leaves
/// every rule to the views, which report input that isn't text.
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

/// Run `rules` on `source`. `comments_read` says whether another rule reads each
/// comment of source code as Markdown, and so reports the invalid directives there.
pub(super) async fn run(
    format: Format,
    source: &str,
    rules: &[Rule],
    comments_read: bool,
    services: HostServices<'_>,
    cancel: &Cancellation,
) -> StageResult {
    let text = Text::new(source);
    let mut artifact = capture::begin(&text, &crate::rules::rule_ids(rules))
        .with_finding_policy(capture::rule_policy(rules))
        .with_identities(super::evaluation_identities(rules));
    let mut results: Vec<_> = distinct(rules)
        .filter_map(|rule| match rule.executor() {
            Executor::SourceText(check) => Some((rule, check(&text))),
            _ => None,
        })
        .collect();
    let mut hidden = Vec::new();
    // Directives matter only to a finding, and an adapter is slow to start.
    if results
        .iter()
        .any(|(_, result)| !result.findings.is_empty())
    {
        match comments(format, source, services, cancel).await {
            Ok(comments) => {
                let suppressions = Suppressions::from_comments(&text, comments.all());
                for (rule, result) in &mut results {
                    result.findings.retain(|finding| {
                        let start = finding.span.start;
                        let hides = suppressions.suppressed(&text, rule.id(), start);
                        if hides {
                            hidden.push((rule.id().to_owned(), start));
                        }
                        !hides
                    });
                }
                let unreported = if view_reads_directives(format) || comments_read {
                    Suppressions::from_comments(&text, comments.plain)
                } else {
                    suppressions
                };
                for error in unreported.errors() {
                    artifact.fail(Failure::stage(FailureSubject::Comments, error.clone()));
                }
            }
            Err(error) => artifact.fail(Failure::stage(FailureSubject::Comments, error)),
        }
    }
    let mut sink = CheckSink::new(&text, &mut artifact);
    for (rule, result) in results {
        sink.append(attribute(result, &text, rule.id()));
    }
    StageResult {
        report: capture::finish(
            artifact,
            services.provider.is_some_and(OpenRouter::planning),
        ),
        directives: if view_reads_directives(format) {
            OtherStage {
                completed: rules.iter().map(|rule| rule.id().to_owned()).collect(),
                suppressed: hidden,
                ..OtherStage::default()
            }
        } else {
            // Here a directive covers the rest of the file, but the view judges
            // it against its own comment. Leave a bare one that was used alone.
            OtherStage {
                failed: hidden.into_iter().map(|(rule, _)| rule).collect(),
                ..OtherStage::default()
            }
        },
    }
}

/// Whether the format's document view reads the same directives over the whole
/// file, so that it reports invalid and unused ones.
fn view_reads_directives(format: Format) -> bool {
    matches!(
        format,
        Format::Markdown | Format::Mdx | Format::Html | Format::Svg
    )
}

/// Comments that can hold directives.
#[derive(Default)]
struct Comments {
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
    fn all(&self) -> Vec<SourceComment> {
        let mut all = [self.viewed.as_slice(), &self.plain].concat();
        all.sort_by_key(|comment| comment.start);
        all
    }
}

/// The file's comments. Malformed documents have none, and their view reports
/// the error. JSON, CSV, email, and plain text have no comment syntax.
async fn comments(
    format: Format,
    source: &str,
    services: HostServices<'_>,
    cancel: &Cancellation,
) -> Result<Comments, String> {
    let viewed = match format {
        Format::Markdown | Format::Mdx | Format::Html | Format::Svg => {
            match parse_text(format, source, &[]) {
                Ok(InputDocument::Markdown(document)) => document.comments(),
                Ok(InputDocument::Html(document)) => {
                    document.structure().comments().into_iter().collect()
                }
                Ok(InputDocument::Svg(document)) => document.comments(),
                _ => Vec::new(),
            }
        }
        Format::Code(language) => {
            return code_comments(source, &super::comments::extract(source, language));
        }
        Format::Configured(id) if id.comments => {
            let plugins = services.plugins.ok_or("the host runs no plugins")?;
            return match plugins.read_format(id, source, cancel).await? {
                AdaptedView::Comments(extraction) => code_comments(source, &extraction),
                AdaptedView::Prose(_) => Ok(Comments::default()),
            };
        }
        Format::Yaml | Format::Toml => {
            return Ok(Comments {
                plain: format_facts(format, source)?.map_or_else(Vec::new, |facts| facts.comments),
                ..Comments::default()
            });
        }
        _ => Vec::new(),
    };
    Ok(Comments {
        viewed,
        ..Comments::default()
    })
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
                start: super::comments::map(&mappings, start)?.start,
                text: embedded.text,
            });
        }
    }
    Ok(comments)
}
