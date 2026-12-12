//! Rules over one source file's comments and declarations and the files that
//! its comments link (ADR 0052).
//!
//! The host runs this stage beside the format runner that handles the file's
//! other rules, then merges both results into one artifact report.
use std::{future::Future, sync::Arc};

use super::{
    capture::CheckSink,
    rule_executor::{Executor, attribute, distinct},
    run_results::{InputSource, RunReport},
};
use crate::{
    artifacts::{
        declarations::{ConfigFormat, extract_config_declarations},
        evidence::Snapshot,
        text::SourceComment,
    },
    finding_management::suppressions::Suppressions,
    rules::Rule,
};
pub use omnicaliber_syntax::{Declaration, Declarations, Kind, Value};

/// Most distinct linked files one checked file may read.
pub const MAX_LINKED_FILES: usize = 32;

/// Facts the source stage reads from one file.
#[derive(Clone, Debug)]
pub struct SourceFacts {
    /// Declarations from the first-party provider for the file's extension, or
    /// `None` for Markdown, which has comments but no declarations.
    pub declarations: Option<Declarations>,
    /// One entry per comment line, in source order, parsed with the file's own
    /// comment syntax.
    pub comments: Vec<SourceComment>,
}

/// The checked file as the source stage sees it.
pub struct SourceFile<'a> {
    /// Slash-separated path relative to the checkout root.
    pub path: &'a str,
    /// Original UTF-8 source.
    pub source: &'a str,
    /// Comments and declarations extracted from `source`.
    pub facts: &'a SourceFacts,
}

/// A linked file that the host read and extracted.
#[derive(Clone, Debug)]
pub struct LinkedFile {
    /// Slash-separated path relative to the checkout root.
    pub path: String,
    /// Identity of the bytes that were read.
    pub snapshot: Snapshot,
    /// The file's current text.
    pub text: Arc<str>,
    /// Comments and declarations extracted from `text`.
    pub facts: SourceFacts,
}

/// The host's answer for one requested linked path.
#[derive(Clone, Debug)]
pub enum Linked {
    /// The file was read and extracted.
    Found(Arc<LinkedFile>),
    /// No file exists at the path.
    Missing,
    /// The path resolves outside the checkout, for example through a symlink.
    OutsideRoot,
    /// No first-party declarations provider reads the file's extension.
    Unsupported(String),
    /// The file exists but couldn't be read as UTF-8 text.
    Unreadable(String),
    /// The checked file already linked [`MAX_LINKED_FILES`] other files.
    LimitReached,
}

/// The base revision that co-change compares the current files with.
#[derive(Clone, Debug)]
pub enum BaseRevision {
    /// The host was given no base, so co-change is deliberately not run.
    NotSupplied,
    /// A base was requested but couldn't be resolved.
    Unresolved {
        /// The revision the caller asked for.
        reference: String,
        /// Why it couldn't be resolved.
        reason: String,
    },
    /// The commit that co-change compares with.
    Resolved {
        /// The revision the caller asked for.
        reference: String,
        /// The resolved commit, such as the merge-base with `reference`.
        commit: String,
    },
}

/// A file's contents at the base revision.
#[derive(Clone, Debug)]
pub enum BaseFile {
    /// The file existed at the base, possibly under an earlier path.
    Found {
        /// Slash-separated path at the base revision.
        path: String,
        /// The file's text at the base revision.
        text: Arc<str>,
    },
    /// No file at the path, or at a path it was renamed from, existed at the base.
    Absent,
    /// The base file couldn't be read or compared.
    Unreadable(String),
}

/// Bounded host access to files that a checked file links.
pub trait LinkedFiles {
    /// Read `path`, a normalized slash-separated path relative to the checkout
    /// root that never starts with `/` or contains `.` or `..` segments.
    fn read(&self, path: &str) -> Linked;

    /// The base revision for co-change. Hosts without repository history
    /// supply none.
    fn base_revision(&self) -> BaseRevision {
        BaseRevision::NotSupplied
    }

    /// `path`'s contents at the resolved [`BaseRevision`], following a rename
    /// between the base and the current files. Called only after
    /// [`LinkedFiles::base_revision`] resolves.
    fn base(&self, path: &str) -> BaseFile {
        let _ = path;
        BaseFile::Unreadable("this host reads no base revision".into())
    }

    /// Paths that existed at the base and have since been deleted without a
    /// detected rename. A file renamed and heavily edited appears here, so a
    /// rule can tell an ambiguous move from a new file.
    ///
    /// # Errors
    /// Reports a base that couldn't be compared with the current files.
    fn deleted(&self) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }
}

/// The host's answer for a linked file whose UTF-8 `text` it read: its
/// comments and declarations, or the extension that no first-party provider
/// reads.
#[must_use]
pub fn linked_file(path: &str, text: &str) -> Linked {
    match source_facts(path, text) {
        Some(facts) => Linked::Found(Arc::new(LinkedFile {
            path: path.to_owned(),
            snapshot: Snapshot::new(text.as_bytes()),
            text: text.into(),
            facts,
        })),
        None => Linked::Unsupported(
            path.rsplit_once('/')
                .map_or(path, |(_, name)| name)
                .rsplit_once('.')
                .map_or_else(String::new, |(_, extension)| extension.to_owned()),
        ),
    }
}

/// Linked-file access for one checked file, which may name at most
/// [`MAX_LINKED_FILES`] distinct files. Later paths are [`Linked::LimitReached`].
pub struct Limited<'a> {
    files: &'a dyn LinkedFiles,
    distinct: std::sync::Mutex<std::collections::BTreeSet<String>>,
}

impl<'a> Limited<'a> {
    /// Bound reads through `files` for one checked file.
    #[must_use]
    pub fn new(files: &'a dyn LinkedFiles) -> Self {
        Self {
            files,
            distinct: std::sync::Mutex::default(),
        }
    }
}

impl LinkedFiles for Limited<'_> {
    fn read(&self, path: &str) -> Linked {
        let Ok(mut distinct) = self.distinct.lock() else {
            return Linked::Unreadable("linked-file state is poisoned".into());
        };
        if !distinct.contains(path) {
            if distinct.len() >= MAX_LINKED_FILES {
                return Linked::LimitReached;
            }
            distinct.insert(path.to_owned());
        }
        drop(distinct);
        self.files.read(path)
    }

    fn base_revision(&self) -> BaseRevision {
        self.files.base_revision()
    }

    fn base(&self, path: &str) -> BaseFile {
        self.files.base(path)
    }

    fn deleted(&self) -> Result<Vec<String>, String> {
        self.files.deleted()
    }
}

/// Whether a first-party provider reads `path`'s extension, so
/// [`source_facts`] returns facts for it.
#[must_use]
pub fn has_source_facts(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, extension)| {
        omnicaliber_syntax::Language::from_extension(extension).is_some()
            || ConfigFormat::from_extension(extension).is_some()
            || is_markdown(extension)
    })
}

/// Whether `path`'s file type can hold comments that [`source_facts`] reads.
/// JSON has declarations but no comment syntax, so a comment rule has nothing
/// to check in it.
#[must_use]
pub fn has_source_comments(path: &str) -> bool {
    has_source_facts(path)
        && path.rsplit_once('.').is_some_and(|(_, extension)| {
            ConfigFormat::from_extension(extension) != Some(ConfigFormat::Json)
        })
}

fn is_markdown(extension: &str) -> bool {
    matches!(extension, "md" | "markdown")
}

/// The first-party declarations and comments of `path`'s file type, or `None`
/// when no first-party provider reads its extension. Markdown has HTML
/// comments but no declarations.
#[must_use]
pub fn source_facts(path: &str, source: &str) -> Option<SourceFacts> {
    let extension = path.rsplit_once('.').map(|(_, extension)| extension)?;
    if is_markdown(extension) {
        let document = crate::artifacts::markdown::Document::parse(source);
        let comments = crate::artifacts::text::ProseArtifact::comments(&document)
            .into_iter()
            .map(|comment| SourceComment {
                start: comment.start,
                text: comment.text.trim().to_owned(),
            })
            .collect();
        return Some(SourceFacts {
            declarations: None,
            comments,
        });
    }
    if let Some(language) = omnicaliber_syntax::Language::from_extension(extension) {
        let declarations = omnicaliber_syntax::extract_declarations(source, language);
        let comments = omnicaliber_syntax::extract_comments(source, language, 0)
            .comments
            .into_iter()
            .flat_map(|comment| comment.fragments)
            .map(|fragment| SourceComment {
                start: fragment.span.start,
                text: fragment.text,
            })
            .collect();
        return Some(SourceFacts {
            declarations: Some(declarations),
            comments,
        });
    }
    let format = ConfigFormat::from_extension(extension)?;
    let declarations = extract_config_declarations(source, format);
    let comments = match format {
        ConfigFormat::Json => Vec::new(),
        ConfigFormat::Yaml | ConfigFormat::Toml => hash_comments(source, &declarations),
    };
    Some(SourceFacts {
        declarations: Some(declarations),
        comments,
    })
}

/// YAML and TOML `#` lines. A line inside a value, such as a multi-line string
/// or a YAML block scalar, is never a comment.
fn hash_comments(source: &str, declarations: &Declarations) -> Vec<SourceComment> {
    let mut comments = Vec::new();
    let mut offset = 0;
    for line in source.split_inclusive('\n') {
        let indent = line.len() - line.trim_start().len();
        let start = offset + indent;
        offset += line.len();
        let Some(body) = line.trim_start().strip_prefix('#') else {
            continue;
        };
        let inside_value = declarations.declarations.iter().any(|declaration| {
            declaration
                .value_span
                .as_ref()
                .is_some_and(|span| span.start < start && start < span.end)
        });
        if !inside_value {
            comments.push(SourceComment {
                start,
                text: body.trim().to_owned(),
            });
        }
    }
    comments
}

/// The checked file's original bytes as a sized text source.
struct Text<'a>(&'a str);

impl crate::artifacts::text::TextSource for Text<'_> {
    fn source(&self) -> &str {
        self.0
    }
    fn resolve_evidence(
        &self,
        span: std::ops::Range<usize>,
    ) -> Result<crate::artifacts::evidence::Evidence, String> {
        crate::artifacts::evidence::source(self.0, span)
    }
}

/// Records which linked files a check read, so the report can cite them.
struct Recording<'a> {
    files: &'a dyn LinkedFiles,
    read: std::sync::Mutex<std::collections::BTreeMap<String, InputSource>>,
}

impl Recording<'_> {
    fn record(&self, key: String, input: InputSource) {
        if let Ok(mut read) = self.read.lock() {
            read.insert(key, input);
        }
    }
}

/// An input that the source stage read. A linked file that couldn't be read
/// is the rule's finding or error to report, so the input carries no error.
fn input(source: &str, path: String, snapshot: Option<Snapshot>) -> InputSource {
    InputSource {
        evaluation: None,
        source: source.into(),
        path,
        snapshot,
        error: None,
    }
}

impl LinkedFiles for Recording<'_> {
    fn read(&self, path: &str) -> Linked {
        let linked = self.files.read(path);
        let snapshot = match &linked {
            Linked::Found(file) => Some(file.snapshot.clone()),
            // Never read, so not an input.
            Linked::LimitReached => return linked,
            _ => None,
        };
        self.record(path.to_owned(), input("linked", path.to_owned(), snapshot));
        linked
    }

    fn base_revision(&self) -> BaseRevision {
        let revision = self.files.base_revision();
        // A deliberate omission stays distinguishable from a completed check.
        let (path, evaluation) = match &revision {
            BaseRevision::NotSupplied => (
                String::new(),
                serde_json::json!({"co_change": "not-run", "reason": "no base revision"}),
            ),
            BaseRevision::Unresolved { reference, reason } => (
                reference.clone(),
                serde_json::json!({"co_change": "incomplete", "reason": reason}),
            ),
            BaseRevision::Resolved { reference, commit } => (
                reference.clone(),
                serde_json::json!({"co_change": "run", "commit": commit}),
            ),
        };
        self.record(
            "base".into(),
            InputSource {
                evaluation: Some(evaluation),
                ..input("base", path, None)
            },
        );
        revision
    }

    fn base(&self, path: &str) -> BaseFile {
        let base = self.files.base(path);
        match &base {
            BaseFile::Found {
                path: earlier,
                text,
            } => self.record(
                format!("base:{path}"),
                input(
                    "base",
                    earlier.clone(),
                    Some(Snapshot::new(text.as_bytes())),
                ),
            ),
            // An absent file makes its blocks and labels new, so the absence
            // is evidence too.
            BaseFile::Absent => self.record(
                format!("base:{path}"),
                InputSource {
                    evaluation: Some(serde_json::json!({"base": "absent"})),
                    ..input("base", path.to_owned(), None)
                },
            ),
            BaseFile::Unreadable(_) => {}
        }
        base
    }

    fn deleted(&self) -> Result<Vec<String>, String> {
        let deleted = self.files.deleted();
        if let Ok(paths) = &deleted {
            // The deleted files rule out moves, so the list is evidence.
            self.record(
                "base:deleted".into(),
                InputSource {
                    evaluation: Some(serde_json::json!({"deleted": paths})),
                    ..input("base", String::new(), None)
                },
            );
        }
        deleted
    }
}

/// Run deterministic linked-source rules over one file. Other rules,
/// including model-backed linked-source rules, are rejected with an error,
/// never skipped. The report records every linked file that each rule read,
/// with its content digest.
#[must_use]
pub fn lint_linked_source(
    file: &SourceFile<'_>,
    rules: &[Rule],
    files: &dyn LinkedFiles,
) -> RunReport {
    let cancel = crate::cancellation::Cancellation::default();
    let run = std::pin::pin!(run(
        file,
        rules,
        files,
        super::Services::default(),
        &cancel,
        false
    ));
    // Deterministic checks never await, so the run completes on its first poll.
    match run.poll(&mut std::task::Context::from_waker(std::task::Waker::noop())) {
        std::task::Poll::Ready(report) => report,
        std::task::Poll::Pending => {
            let document = &Text(file.source);
            let mut artifact = super::capture::begin(document, &crate::rules::rule_ids(rules))
                .with_identities(super::evaluation_identities(rules));
            for rule in distinct(rules) {
                artifact.fail(super::run_results::Failure::rule(
                    rule.rule_id().clone(),
                    format!(
                        "the deterministic source stage didn't finish {}; it awaited a service",
                        rule.id()
                    ),
                ));
            }
            super::capture::finish(artifact, false)
        }
    }
}

/// Run every linked-source rule over one file, awaiting model judgments and
/// issue lookups through `services`. Other rules are rejected with an error,
/// never skipped.
pub async fn lint_linked_source_async(
    file: &SourceFile<'_>,
    rules: &[Rule],
    files: &dyn LinkedFiles,
    services: super::Services<'_>,
    cancel: &crate::cancellation::Cancellation,
) -> RunReport {
    run(file, rules, files, services, cancel, true).await
}

async fn run(
    file: &SourceFile<'_>,
    rules: &[Rule],
    files: &dyn LinkedFiles,
    services: super::Services<'_>,
    cancel: &crate::cancellation::Cancellation,
    asynchronous: bool,
) -> RunReport {
    let document = &Text(file.source);
    let mut artifact = super::capture::begin(document, &crate::rules::rule_ids(rules))
        .with_finding_policy(super::capture::rule_policy(rules))
        .with_identities(super::identity::run_identities(rules, services.provider));
    let suppressions = Suppressions::from_comments(document, file.facts.comments.iter().cloned());
    let mut inputs = std::collections::BTreeMap::new();
    {
        let mut sink = CheckSink::new(document, &mut artifact);
        for error in suppressions.errors() {
            sink.error(error.clone().into());
        }
        for rule in distinct(rules) {
            let recording = Recording {
                files,
                read: std::sync::Mutex::default(),
            };
            let result = match rule.executor() {
                Executor::LinkedSource(check) => check(file, &recording, &suppressions),
                Executor::AsyncLinkedSource(check) if asynchronous => {
                    check(file, &recording, services, cancel, &suppressions).await
                }
                Executor::SourceFile(check) => check(file, &suppressions),
                Executor::AsyncSourceFile(check) if asynchronous => {
                    let services = super::Services {
                        project: None,
                        ..services
                    };
                    check(file, services, cancel, &suppressions).await
                }
                Executor::AsyncLinkedSource(_) | Executor::AsyncSourceFile(_) => {
                    super::synchronous::rejected(
                        document,
                        rule,
                        "this host runs only deterministic linked-source rules".into(),
                    )
                }
                _ => super::synchronous::rejected(
                    document,
                    rule,
                    "the source stage runs only linked-source rules".into(),
                ),
            };
            sink.append(attribute(result, document, rule.id()));
            let read = recording.read.into_inner().unwrap_or_default();
            if !read.is_empty() {
                inputs.insert(rule.id().to_owned(), read);
            }
        }
    }
    artifact.record_inputs(inputs);
    super::capture::finish(artifact, false)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "fixtures are known to parse")]
mod tests {
    use super::*;

    #[test]
    fn code_comments_are_split_into_lines_for_suppressions() {
        let facts = source_facts(
            "limits.rs",
            "// omnicaliber-disable-next-line omnicaliber/sync\n// omnicaliber-sync: a.ts\nconst A: u8 = 1;\n",
        )
        .unwrap();
        let texts: Vec<_> = facts.comments.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "omnicaliber-disable-next-line omnicaliber/sync",
                "omnicaliber-sync: a.ts"
            ]
        );
        assert_eq!(facts.declarations.unwrap().declarations[0].name, "A");
    }

    #[test]
    fn hash_lines_inside_values_are_not_comments() {
        let source = "# lead\nkey: |\n  # text\nnext: 1 # trailing\n";
        let facts = source_facts("c.yaml", source).unwrap();
        let texts: Vec<_> = facts.comments.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(texts, ["lead"]);
        assert!(source_facts("notes.txt", "x").is_none());
        let notes = source_facts("notes.md", "<!-- omnicaliber-label: a -->\ntext\n").unwrap();
        assert!(notes.declarations.is_none());
        assert_eq!(notes.comments[0].text, "omnicaliber-label: a");
        assert_eq!(notes.comments[0].start, 0);
        assert!(source_facts("data.json", "{}").unwrap().comments.is_empty());
    }
}
