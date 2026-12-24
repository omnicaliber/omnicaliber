//! Linked-source rules over the other files the browser host loaded (ADR 0052).
use omnicaliber_core::{
    cancellation::Cancellation,
    execution::{
        Services,
        linked_source::{
            Linked, LinkedFiles, LinkedInputs, has_source_facts, linked_file, lint_linked_source,
            lint_linked_source_async,
        },
    },
    formats::Format,
    rules::{Rule, catalog::Analysis},
};

use super::stages::Stage;

/// The host's other loaded files, keyed by slash-separated path relative to
/// the playground's root.
struct Loaded<'a>(&'a super::RunOptions);

impl LinkedFiles for Loaded<'_> {
    fn checks_separately(
        &self,
        path: &str,
        _rule: &str,
        _matches: &dyn Fn(&serde_json::Value) -> bool,
    ) -> bool {
        self.0.checked_peers.contains(path)
    }

    fn read(&self, path: &str) -> Linked {
        match self.0.files.get(path) {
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

/// Split rules into those that read links and the others.
pub(super) fn split(rules: &[Rule]) -> (Vec<Rule>, Vec<Rule>) {
    rules
        .iter()
        .cloned()
        .partition(|rule| rule.metadata().analysis() == Analysis::LinkedSource)
}

/// Run the linked-source rules among `rules`, and return the others. Rules run
/// only when a first-party provider reads the file's comments; other files are
/// outside their scope, so the rules stay out of the file's coverage.
pub(super) fn run(
    format: Format,
    source: &str,
    rules: &[Rule],
    options: &super::RunOptions,
) -> (Stage, Vec<Rule>) {
    let (linked, others) = split(rules);
    let path = checked_path(options);
    if !has_source_facts(path) {
        return (Stage::default(), others);
    }
    let files = Loaded(options);
    let inputs = LinkedInputs {
        path,
        files: &files,
    };
    let (report, others) = lint_linked_source(format, source, rules, inputs);
    (Stage::new(report, linked), others)
}

/// [`run`] for linked rules that may await `services`, such as a decision
/// provider or issue lookups.
pub(super) async fn run_with(
    format: Format,
    source: &str,
    rules: &[Rule],
    options: &super::RunOptions,
    services: Services<'_>,
    cancel: &Cancellation,
) -> (Stage, Vec<Rule>) {
    let (linked, others) = split(rules);
    let path = checked_path(options);
    if !has_source_facts(path) {
        return (Stage::default(), others);
    }
    let files = Loaded(options);
    let inputs = LinkedInputs {
        path,
        files: &files,
    };
    let (report, others) =
        lint_linked_source_async(format, source, rules, inputs, services, cancel).await;
    (Stage::new(report, linked), others)
}

fn checked_path(options: &super::RunOptions) -> &str {
    options
        .path
        .as_deref()
        .unwrap_or("<input>")
        .trim_start_matches('/')
}
