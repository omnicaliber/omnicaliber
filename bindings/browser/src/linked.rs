//! Linked-source rules over the other files the browser host loaded (ADR 0052).
use omnicaliber_core::{
    cancellation::Cancellation,
    execution::{
        Services,
        linked_source::{
            Linked, LinkedFiles, LinkedInputs, has_source_facts, linked_file, linked_text,
            lint_linked_source, lint_linked_source_async,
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
    fn members(&self, pattern: &str, limit: usize) -> Result<Vec<String>, String> {
        use omnicaliber_core::execution::linked_source::{comparison_overflow, matches_member};
        let checked = checked_path(self.0);
        let paths = self
            .0
            .files
            .keys()
            .map(String::as_str)
            .filter(|path| *path != checked)
            .chain([checked])
            .filter(|path| matches_member(pattern, path))
            .take(limit + 1)
            .collect::<std::collections::BTreeSet<_>>();
        if paths.len() > limit {
            return Err(comparison_overflow(pattern, limit, "files"));
        }
        if paths.is_empty() {
            return Err(format!("no loaded files matching {pattern}"));
        }
        Ok(paths.into_iter().map(str::to_owned).collect())
    }

    fn checks_separately(
        &self,
        path: &str,
        _rule: &str,
        _matches: &dyn Fn(&serde_json::Value) -> bool,
    ) -> bool {
        self.0.checked_peers.contains(path)
    }

    fn read(&self, path: &str) -> Linked {
        self.load(path, linked_file)
    }

    fn read_document(&self, path: &str) -> Linked {
        self.load(path, linked_text)
    }
}

impl Loaded<'_> {
    fn load(&self, path: &str, read: fn(&str, &str) -> Linked) -> Linked {
        match self.0.files.get(path) {
            // The playground holds only the files a person loaded, so an
            // absent name says nothing about the repository.
            None => Linked::Unreadable(
                "not loaded in the playground; load it with the checked file".into(),
            ),
            Some(text) if text.len() > super::MAX_BYTES => {
                Linked::Unreadable("larger than the 256 KiB UTF-8 limit".into())
            }
            Some(text) => read(path, text),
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

pub(super) fn exact_text(rules: &[Rule], options: &super::RunOptions) -> bool {
    let path = checked_path(options);
    options.path.is_some()
        && Format::from_path(path).is_none()
        && rules
            .iter()
            .any(|rule| rule.text_inputs().iter().any(|input| input == path))
}

fn for_path(rules: &[Rule], options: &super::RunOptions) -> Vec<Rule> {
    let path = checked_path(options);
    let fallback = exact_text(rules, options);
    let supported = has_source_facts(path);
    rules
        .iter()
        .filter(|rule| {
            (!fallback && rule.metadata().analysis() != Analysis::LinkedSource)
                || supported
                || rule.text_inputs().iter().any(|input| input == path)
        })
        .cloned()
        .collect()
}

/// Run the applicable linked-source rules and return the others.
pub(super) fn run(
    format: Format,
    source: &str,
    rules: &[Rule],
    options: &super::RunOptions,
) -> (Stage, Vec<Rule>) {
    let path = checked_path(options);
    let selected = for_path(rules, options);
    let rules = &selected;
    let (linked, others) = split(rules);
    if linked.is_empty() {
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
    let path = checked_path(options);
    let selected = for_path(rules, options);
    let rules = &selected;
    let (linked, others) = split(rules);
    if linked.is_empty() {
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
