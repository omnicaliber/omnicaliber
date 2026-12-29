//! The stages that run before a file's view: linked-source rules, then rules over
//! the text of the file as written.
use omnicaliber_core::{
    cancellation::Cancellation,
    decisions::OpenRouter,
    execution::{Services, input::unreadable, lint_source_text, run_results::RunReport},
    formats::{Format, View},
    rules::{Rule, catalog::Analysis},
};

use super::{InputKind, Runner, SkippedRule, linked};

/// The results of the stages that ran, held until the file's view has run.
#[derive(Default)]
pub(super) struct Stage {
    report: Option<RunReport>,
    rules: Vec<Rule>,
    skipped: Vec<SkippedRule>,
}

/// Run the stages without a host service, and return the rules for the file's
/// view, which know the directives that the stages used.
pub(super) fn run(
    format: Format,
    source: &str,
    rules: &[Rule],
    options: &super::RunOptions,
) -> (Stage, Vec<Rule>) {
    let (linked, others) = linked::run(format, source, rules, options);
    linked.then_text(format, source, &others, false)
}

/// [`run`] for linked-source rules that may await `services`.
pub(super) async fn run_with(
    format: Format,
    source: &str,
    rules: &[Rule],
    options: &super::RunOptions,
    services: Services<'_>,
    cancel: &Cancellation,
) -> (Stage, Vec<Rule>) {
    let (linked, others) = linked::run_with(format, source, rules, options, services, cancel).await;
    let planning = services.provider.is_some_and(OpenRouter::planning);
    linked.then_text(format, source, &others, planning)
}

impl Stage {
    pub(super) fn new(report: Option<RunReport>, rules: Vec<Rule>) -> Self {
        Self {
            report,
            rules,
            skipped: Vec::new(),
        }
    }

    /// Run the source-text rules among `rules` after this stage, and return the
    /// others.
    fn then_text(
        mut self,
        format: Format,
        source: &str,
        rules: &[Rule],
        planning: bool,
    ) -> (Self, Vec<Rule>) {
        let (report, others) = lint_source_text(format, source, rules, planning);
        let selected = rules
            .iter()
            .filter(|rule| rule.metadata().analysis() == Analysis::SourceText);
        self.rules.extend(selected.cloned());
        self.report = match (self.report, report) {
            (Some(linked), Some(text)) => Some(linked.combine(text)),
            (linked, text) => linked.or(text),
        };
        let others = match format {
            Format::Text => {
                let (kept, skipped) = super::skip_unrequested(
                    others,
                    Runner::asynchronous(InputKind::Prose),
                    false,
                    false,
                );
                self.skipped = skipped;
                kept
            }
            Format::Code(_) => others
                .into_iter()
                .filter(|rule| {
                    if rule.unrequested() && !rule.metadata().supports_comment_bodies {
                        self.skipped.push(SkippedRule {
                            rule: rule.id().to_owned(),
                            reason: "does not check code comments".into(),
                        });
                        return false;
                    }
                    true
                })
                .collect(),
            _ => others,
        };
        (self, others)
    }

    /// Whether no rule ran.
    fn is_empty(&self) -> bool {
        self.report.is_none()
    }

    /// Fold the results into the view's `report`, and the rules into `evaluated`.
    pub(super) fn combine(self, report: RunReport, evaluated: &mut Vec<Rule>) -> RunReport {
        evaluated.extend(self.rules);
        let mut combined = match self.report {
            Some(stage) => report.combine(stage),
            None => report,
        };
        combined.record_skipped(super::UNNAMED, self.skipped);
        combined
    }

    /// The report for a file that its view can't read, which fails `unread`. As
    /// in the CLI, the results of these stages don't depend on the view.
    ///
    /// # Errors
    /// Returns `message` when no rule ran before the view.
    pub(super) fn unreadable(
        self,
        source: &str,
        unread: &mut Vec<Rule>,
        message: String,
    ) -> Result<RunReport, String> {
        if self.is_empty() {
            return Err(message);
        }
        let report = unreadable(Some(source.as_bytes()), unread, &message);
        Ok(self.combine(report, unread))
    }
}

/// The format whose comment syntax holds the file's directives. A path that names
/// no text format is Markdown. The local text entry points also read the body of a
/// TOML or record file as Markdown, so hosts send records to `lint_records`.
pub(super) fn format(options: &super::RunOptions, rules: &[Rule]) -> Format {
    if linked::exact_text(rules, options) {
        return Format::Text;
    }
    options
        .path
        .as_deref()
        .and_then(Format::from_path)
        .filter(|format| format.views().contains(&View::SourceText))
        .unwrap_or(Format::Markdown)
}
