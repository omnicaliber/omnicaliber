//! Linked-source rules over the other files the browser host loaded (ADR 0052).
use std::collections::BTreeMap;

use omnicaliber_core::{
    config::Config,
    execution::{
        linked_source::{
            Limited, Linked, LinkedFiles, SourceFile, linked_file, lint_linked_source,
            lint_linked_source_async, source_facts,
        },
        run_results::RunReport,
    },
    rules::{Rule, catalog::Analysis},
};

/// The host's other loaded files, keyed by slash-separated path relative to
/// the playground's root.
struct Loaded<'a>(&'a BTreeMap<String, String>);

impl LinkedFiles for Loaded<'_> {
    fn read(&self, path: &str) -> Linked {
        match self.0.get(path) {
            // The playground holds only the files a person loaded, so an
            // absent name says nothing about the repository.
            None => Linked::Unreadable(
                "not loaded in the playground; load it with the checked file".into(),
            ),
            Some(text) if text.len() > super::MAX_BYTES => {
                Linked::Unreadable("larger than the 256 KiB UTF-8 limit".into())
            }
            Some(text) => linked_file(path, text),
        }
    }
}

/// Split rules into those the source stage runs and those a format runner runs.
pub(super) fn split(rules: &[Rule]) -> (Vec<Rule>, Vec<Rule>) {
    rules
        .iter()
        .cloned()
        .partition(|rule| rule.metadata().analysis() == Analysis::LinkedSource)
}

/// `config` without the source stage's rules, for format runners that select
/// rules from configuration.
pub(super) fn without(config: &Config, linked: &[Rule]) -> Config {
    let mut config = config.clone();
    config
        .rules
        .retain(|id, _| !linked.iter().any(|rule| rule.id() == id));
    config
}

/// Run deterministic `linked` rules over the checked file and fold their
/// results into the format runner's `report`. Rules join `evaluated` only when
/// a first-party provider reads the file's comments; other files are outside
/// their scope.
///
/// # Errors
/// Reports malformed MDX, which no rule can check.
pub(super) fn combine(
    report: RunReport,
    source: &str,
    linked: Vec<Rule>,
    evaluated: &mut Vec<Rule>,
    options: &super::RunOptions,
) -> Result<RunReport, String> {
    if linked.is_empty() {
        return Ok(report);
    }
    let path = checked_path(options);
    // Like the CLI's `Checkout::lint`, a file no first-party provider reads is
    // outside the rules' scope, so they stay out of its coverage.
    let Some(facts) = source_facts(path, source)? else {
        return Ok(report);
    };
    let files = Loaded(&options.files);
    let stage = lint_linked_source(
        &SourceFile {
            path,
            source,
            facts: &facts,
        },
        &linked,
        &Limited::new(&files),
    );
    Ok(merge(report, stage, linked, evaluated))
}

/// [`combine`] for a run whose linked rules may await `services`, such as a
/// decision provider or issue lookups.
///
/// # Errors
/// Reports malformed MDX, which no rule can check.
pub(super) async fn combine_with(
    report: RunReport,
    source: &str,
    linked: Vec<Rule>,
    evaluated: &mut Vec<Rule>,
    options: &super::RunOptions,
    services: omnicaliber_core::execution::Services<'_>,
    cancel: &omnicaliber_core::cancellation::Cancellation,
) -> Result<RunReport, String> {
    let path = checked_path(options);
    if linked.is_empty() {
        return Ok(report);
    }
    let Some(facts) = source_facts(path, source)? else {
        return Ok(report);
    };
    let files = Loaded(&options.files);
    let stage = lint_linked_source_async(
        &SourceFile {
            path,
            source,
            facts: &facts,
        },
        &linked,
        &Limited::new(&files),
        services,
        cancel,
    )
    .await;
    Ok(merge(report, stage, linked, evaluated))
}

fn checked_path(options: &super::RunOptions) -> &str {
    options
        .path
        .as_deref()
        .unwrap_or("<input>")
        .trim_start_matches('/')
}

fn merge(
    report: RunReport,
    stage: RunReport,
    linked: Vec<Rule>,
    evaluated: &mut Vec<Rule>,
) -> RunReport {
    evaluated.extend(linked);
    report.combine(stage)
}
