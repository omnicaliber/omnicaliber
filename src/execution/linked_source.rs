//! Rules over one document or source file and its linked inputs (ADR 0052).
//!
//! The stage runs before the file's views, so they can count the directives
//! that it used when they judge unused ones.
//!
//! [`super::views::lint_file`] runs the stage for hosts with plugins. A host that
//! runs a file's other rules itself, such as the browser, calls
//! [`lint_linked_source`] or [`lint_linked_source_async`].
use std::{future::Future, path::Path, sync::Arc};

use super::{
    capture::CheckSink,
    input::unreadable,
    rule_executor::{Executor, attribute, distinct},
    run_results::{InputSource, RunReport},
    source_text::{StageResult, share_directives, view_reads_directives},
};
use crate::{
    artifacts::{
        declarations::{ConfigFormat, config_facts},
        evidence::Snapshot,
        markdown::{self, NodeKind},
        text::{ProseArtifact, SourceComment},
    },
    finding_management::{suppressions::Suppressions, unused_suppression::OtherStage},
    formats::Format,
    rule_definition::SourceRequirements,
    rules::{Rule, catalog::Analysis},
};
pub use omnicaliber_syntax::{Declaration, Declarations, Kind, LiteralKind, Value};

/// Shared limit for linked rules outside inventory comparisons.
pub const MAX_LINKED_FILES: usize = 32;

/// Host ceiling for inventory comparisons per checked file.
pub const MAX_COMPARISON_FILES: usize = 64;

/// Explain how to fit a group or its distinct peers within the host ceiling.
#[must_use]
pub fn comparison_overflow(pattern: &str, limit: usize, kind: &str) -> String {
    let action = if limit < MAX_COMPARISON_FILES {
        format!("raise options.max_files up to {MAX_COMPARISON_FILES} or narrow the comparison")
    } else {
        "narrow the comparison (options.max_files is at the host maximum)".into()
    };
    format!("too many {kind} for {pattern} (limit {limit}). {action}")
}

/// Facts the source stage reads from one file.
#[derive(Clone, Debug)]
pub struct SourceFacts {
    /// Declarations from the first-party provider for the file's extension, or
    /// `None` for Markdown or when every selected rule needs only comments.
    pub declarations: Option<Declarations>,
    /// One entry per comment line, in source order, parsed with the file's own
    /// comment syntax.
    pub comments: Vec<SourceComment>,
}

/// The checked file as the source stage sees it.
pub struct SourceFile<'a> {
    /// Effective input format, including a host override.
    pub format: Format,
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

impl LinkedFile {
    /// Apply the checked file's inline policy to directives in this snapshot.
    ///
    /// # Errors
    /// Returns the extraction failure if embedded comments cannot be read.
    pub fn suppressions(&self, policy: &Suppressions) -> Result<Suppressions, String> {
        let embedded = Format::from_path(&self.path)
            .and_then(|format| embedded_comments(format, &self.text))
            .transpose()?;
        let comments = embedded.map_or_else(|| self.facts.comments.clone(), |read| read.all());
        Ok(policy.for_peer(&self.text, comments))
    }

    /// Cite a span in the exact checkout snapshot read by the host.
    #[must_use]
    pub fn cited(&self, anchor: std::ops::Range<usize>) -> super::RelatedLocation {
        super::RelatedLocation::CrossArtifact {
            artifact: crate::artifacts::evidence::ArtifactRef {
                project: "checkout".into(),
                path: self.path.clone(),
                revision: self.snapshot.digest().to_owned(),
            },
            anchor: Some(anchor),
        }
    }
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
    /// The file exists but isn't UTF-8 text, or is malformed MDX.
    Unreadable(String),
    /// The checked file exhausted its distinct peer allowance.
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

/// Coverage of one value comparison, before suppression.
#[derive(Clone, Debug, serde::Serialize)]
pub struct ValueCheck {
    /// Byte offsets in the referring snapshot.
    pub span: std::ops::Range<usize>,
    /// Normalized checkout path, if valid.
    pub target: Option<String>,
    /// Declaration requested from the target.
    pub name: String,
    /// Finding code, success or failure.
    pub outcome: String,
    /// Why the target did not need to be read.
    pub skipped_read: Option<&'static str>,
    /// Target snapshot if the rule read it.
    pub snapshot: Option<Snapshot>,
}

/// Match a literal path or a filename pattern with optional leading digits.
#[must_use]
pub fn matches_member(pattern: &str, path: &str) -> bool {
    let (dir, leaf) = pattern.rsplit_once('/').unwrap_or(("", pattern));
    let rest = leaf.trim_start_matches("[0-9]");
    let Some(suffix) = rest.strip_prefix('*') else {
        return pattern == path;
    };
    let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
    let digits = (leaf.len() - rest.len()) / "[0-9]".len();
    dir == parent
        && !name.starts_with('.')
        && name.strip_suffix(suffix).is_some_and(|stem| {
            stem.as_bytes()
                .get(..digits)
                .is_some_and(|prefix| prefix.iter().all(u8::is_ascii_digit))
        })
}

/// Bounded access to linked files.
pub trait LinkedFiles {
    /// List the members of a comparison, including the checked file.
    ///
    /// # Errors
    /// The host cannot establish membership.
    fn members(&self, _pattern: &str, _limit: usize) -> Result<Vec<String>, String> {
        Err("this host cannot list comparison files".into())
    }

    /// Whether this run also checks the peer with matching rule options.
    fn checks_separately(
        &self,
        _path: &str,
        _rule: &str,
        _matches: &dyn Fn(&serde_json::Value) -> bool,
    ) -> bool {
        false
    }

    /// Resolve a checkout path for navigation from the run's working directory.
    fn display_path(&self, path: &str) -> String {
        path.to_owned()
    }

    /// Report occurrences in a linked snapshot under the checked file's policy.
    ///
    /// # Errors
    /// The host cannot capture evidence from a peer.
    fn report_peer(
        &self,
        _peer: Arc<LinkedFile>,
        _findings: Vec<super::Finding>,
    ) -> Result<(), String> {
        Err("this host cannot report linked findings".into())
    }

    /// Mark this rule as empty when the file triggers no configured targets.
    fn report_empty_targets(&self, _reason: &'static str) {}

    /// Report a shared finding once across checked members with the same inputs.
    /// Use only when every member reports the same evidence in the message.
    fn group_findings(&self) {}

    /// Target format and budgeted generator for a rule that declares document review.
    #[cfg(not(target_arch = "wasm32"))]
    fn review_context(&self) -> Option<(Format, &crate::generation::Client)> {
        None
    }

    /// Read document evidence, including plain text without source annotations.
    fn read_document(&self, path: &str) -> Linked {
        self.read(path)
    }

    /// Expand approved names inside the checkout and reject aliases of the target.
    /// # Errors
    /// Missing, ambiguous or inaccessible inputs leave the review incomplete.
    #[cfg(not(target_arch = "wasm32"))]
    fn approved_paths(&self, _patterns: &[String]) -> Result<Vec<String>, String> {
        Err("this host cannot resolve approved references".into())
    }

    /// Keep claim coverage and evidence even when no diagnostic is visible.
    #[cfg(not(target_arch = "wasm32"))]
    fn reviewed(&self, _report: crate::document_review::Report) {}

    /// Restrict this check to incoming value directives at these byte offsets.
    fn incoming(&self) -> Option<&[usize]> {
        None
    }

    /// Retain clean as well as failing value comparisons.
    fn checked(&self, _check: ValueCheck) {}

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

    /// The comments and declarations of `path`'s `text` at the base, where the
    /// file was at `earlier`.
    ///
    /// # Errors
    /// Reports malformed MDX, as [`source_facts`] does.
    fn base_facts(
        &self,
        path: &str,
        earlier: &str,
        text: &str,
    ) -> Result<Option<SourceFacts>, String> {
        let _ = path;
        source_facts(earlier, text)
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

/// What a host supplies so that linked-source rules can check one file.
#[derive(Clone, Copy)]
pub struct LinkedInputs<'a> {
    /// The checked file's slash-separated path relative to the checkout root.
    pub path: &'a str,
    /// Reads the files that the checked file links. The stage bounds how many it
    /// asks for. A rule must read a link to the checked file from
    /// [`SourceFile::source`], because the host may have older text.
    pub files: &'a dyn LinkedFiles,
}

/// The host's answer for a linked file whose UTF-8 `text` it read: its
/// comments and declarations, or the extension that no first-party provider
/// reads.
#[must_use]
pub fn linked_file(path: &str, text: &str) -> Linked {
    linked_facts(path, text, source_facts(path, text))
}

/// A UTF-8 document with no source annotations.
#[must_use]
pub fn linked_text(path: &str, text: &str) -> Linked {
    linked_facts(
        path,
        text,
        Ok(Some(SourceFacts {
            declarations: None,
            comments: Vec::new(),
        })),
    )
}

/// [`linked_file`], with facts that the host already extracted, for example
/// through [`Formats::facts`].
#[must_use]
pub fn linked_facts(path: &str, text: &str, facts: Result<Option<SourceFacts>, String>) -> Linked {
    match facts {
        Ok(Some(facts)) => Linked::Found(Arc::new(LinkedFile {
            path: path.to_owned(),
            snapshot: Snapshot::new(text.as_bytes()),
            text: text.into(),
            facts,
        })),
        Err(error) => Linked::Unreadable(error),
        Ok(None) => Linked::Unsupported(
            path.rsplit_once('/')
                .map_or(path, |(_, name)| name)
                .rsplit_once('.')
                .map_or_else(String::new, |(_, extension)| extension.to_owned()),
        ),
    }
}

type PeerPaths = std::sync::Mutex<std::collections::BTreeSet<String>>;

/// Count each path once per allowance for the checked file.
#[derive(Default)]
struct PeerBudgets {
    shared: PeerPaths,
    comparisons: PeerPaths,
}

impl PeerBudgets {
    fn reader<'a>(&'a self, files: &'a dyn LinkedFiles, rule: &Rule) -> Limited<'a> {
        let (limit, distinct) = match rule.comparison_limit {
            Some(limit) => (limit.min(MAX_COMPARISON_FILES), &self.comparisons),
            None => (MAX_LINKED_FILES, &self.shared),
        };
        Limited {
            files,
            limit,
            distinct,
        }
    }
}

struct Limited<'a> {
    files: &'a dyn LinkedFiles,
    limit: usize,
    distinct: &'a PeerPaths,
}

impl Limited<'_> {
    fn read_with(&self, path: &str, read: impl FnOnce() -> Linked) -> Linked {
        let Ok(mut distinct) = self.distinct.lock() else {
            return Linked::Unreadable("linked-file state is poisoned".into());
        };
        if !distinct.contains(path) {
            if distinct.len() >= self.limit {
                return Linked::LimitReached;
            }
            distinct.insert(path.to_owned());
        }
        drop(distinct);
        read()
    }
}

impl LinkedFiles for Limited<'_> {
    fn members(&self, pattern: &str, limit: usize) -> Result<Vec<String>, String> {
        self.files.members(pattern, limit.min(self.limit))
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn approved_paths(&self, patterns: &[String]) -> Result<Vec<String>, String> {
        self.files.approved_paths(patterns)
    }

    fn incoming(&self) -> Option<&[usize]> {
        self.files.incoming()
    }
    fn checks_separately(
        &self,
        path: &str,
        rule: &str,
        matches: &dyn Fn(&serde_json::Value) -> bool,
    ) -> bool {
        self.files.checks_separately(path, rule, matches)
    }

    fn read(&self, path: &str) -> Linked {
        self.read_with(path, || self.files.read(path))
    }

    fn read_document(&self, path: &str) -> Linked {
        self.read_with(path, || self.files.read_document(path))
    }

    fn base_revision(&self) -> BaseRevision {
        self.files.base_revision()
    }

    fn base(&self, path: &str) -> BaseFile {
        self.files.base(path)
    }

    fn base_facts(
        &self,
        path: &str,
        earlier: &str,
        text: &str,
    ) -> Result<Option<SourceFacts>, String> {
        self.files.base_facts(path, earlier, text)
    }

    fn deleted(&self) -> Result<Vec<String>, String> {
        self.files.deleted()
    }
}

/// Whether a linked document supplies plain text without source annotations.
#[must_use]
pub fn is_plain_text_peer(path: impl AsRef<Path>) -> bool {
    matches!(Format::from_path(path), None | Some(Format::Text))
}

/// Whether a first-party provider reads `path`'s extension, so
/// [`source_facts`] returns facts for it.
#[must_use]
pub fn has_source_facts(path: &str) -> bool {
    Format::from_path(path).is_some_and(has_reader)
}

fn has_reader(format: Format) -> bool {
    matches!(format, Format::Markdown | Format::Mdx | Format::Code(_))
        || format
            .extensions()
            .first()
            .and_then(|ext| ConfigFormat::from_extension(ext))
            .is_some()
}

fn source_format(path: &str, format: Format) -> Option<Format> {
    match format {
        Format::Configured(_) => Format::from_path(path),
        _ => Some(format),
    }
}

fn source_reader(path: &str, format: Format) -> Option<Format> {
    source_format(path, format).filter(|reader| has_reader(*reader))
}

/// Whether a file that the host reads as `format` can hold comments that
/// [`Formats::facts`] reads. JSON has declarations but no comment syntax, so a
/// comment rule has nothing to check in it.
#[must_use]
pub fn has_source_comments(path: &str, format: Format) -> bool {
    source_reader(path, format).is_some_and(|reader| reader != Format::Json)
}

/// A value directive needs both a comment and a local declaration.
/// Of Markdown and MDX, only MDX supports declarations.
#[must_use]
pub fn can_declare_synced_value(path: &str, format: Format) -> bool {
    !matches!(format, Format::Markdown) && has_source_comments(path, format)
}

/// The formats that one checked file, the files that it links, and their base
/// revisions are read as. A named format decides a file's comment syntax as well
/// as its prose, as in Prettier and Vale.
#[derive(Clone, Debug)]
pub struct Formats<'a> {
    /// The checked file's slash-separated path relative to the checkout root.
    pub checked: &'a str,
    /// The format that the host reads the checked file as.
    pub format: Format,
    /// The format that the user named for the whole run. Markdown or MDX also
    /// applies to every other file whose extension names either one. Code and
    /// data files that the checked file links keep their own syntax.
    pub named: Option<Format>,
}

impl Formats<'_> {
    /// `path`'s comments and declarations, or `None` when no first-party
    /// provider reads them.
    ///
    /// # Errors
    /// Reports malformed MDX, as [`source_facts`] does.
    pub fn facts(&self, path: &str, source: &str) -> Result<Option<SourceFacts>, String> {
        let document = |format: &Format| matches!(format, Format::Markdown | Format::Mdx);
        let format = if path == self.checked {
            Some(self.format)
        } else {
            self.named
                .filter(document)
                .filter(|_| Format::from_path(path).as_ref().is_some_and(document))
        };
        match format {
            // An adapter reads the file's prose, and its extension its comments.
            None | Some(Format::Configured(_)) => source_facts(path, source),
            Some(format) => format_facts(format, source, true, None),
        }
    }

    /// [`Self::facts`] for the base revision of `path`, which was at `earlier`.
    /// A named format outlives a rename. Otherwise the earlier extension
    /// decides, because a file can move from Markdown to MDX.
    ///
    /// # Errors
    /// Reports malformed MDX, as [`source_facts`] does.
    pub fn base_facts(
        &self,
        path: &str,
        earlier: &str,
        source: &str,
    ) -> Result<Option<SourceFacts>, String> {
        let named = path == self.checked && self.named.is_some();
        self.facts(if named { path } else { earlier }, source)
    }
}

/// The first-party declarations and comments of `path`'s file type, or `None`
/// when no first-party provider reads its extension. Markdown has HTML
/// comments but no declarations. MDX has both. Its declarations are in its
/// import and export blocks.
///
/// # Errors
/// Reports malformed MDX, which has no recoverable comments. Other languages
/// keep their parse errors in the declarations.
pub fn source_facts(path: &str, source: &str) -> Result<Option<SourceFacts>, String> {
    Format::from_path(path).map_or(Ok(None), |format| format_facts(format, source, true, None))
}

pub(super) fn format_comments(
    format: Format,
    source: &str,
) -> Result<Option<Vec<SourceComment>>, String> {
    Ok(format_facts(format, source, false, None)?.map(|facts| facts.comments))
}

fn format_facts(
    format: Format,
    source: &str,
    declarations: bool,
    native: Option<&mut Option<omnicaliber_syntax::Extraction>>,
) -> Result<Option<SourceFacts>, String> {
    match format {
        Format::Mdx => mdx_facts(source, declarations).map(Some),
        Format::Code(language) => Ok(Some(native_facts(source, language, declarations, native))),
        Format::Markdown => Ok(Some(SourceFacts {
            declarations: None,
            comments: document_comments(&markdown::Document::parse(source)),
        })),
        _ => Ok(format
            .extensions()
            .first()
            .and_then(|extension| configuration_facts(extension, source, declarations))),
    }
}

fn document_comments(document: &markdown::Document<'_>) -> Vec<SourceComment> {
    document
        .comments()
        .into_iter()
        .map(|comment| SourceComment {
            start: comment.start,
            text: comment.text.trim().to_owned(),
        })
        .collect()
}

fn mdx_facts(source: &str, declarations: bool) -> Result<SourceFacts, String> {
    let document = markdown::Document::parse_mdx(source).map_err(|error| error.to_string())?;
    let code = markdown::mdx::module_code(&document);
    let language = omnicaliber_syntax::Language::JavaScript;
    let modules: Vec<_> = document
        .nodes()
        .iter()
        .filter(|node| matches!(node.kind(), NodeKind::Esm(_)))
        .map(markdown::Node::span)
        .collect();
    let mut comments = document_comments(&document);
    let module = native_facts(&code, language, declarations, None);
    // The module code repeats the comments that the document already gave.
    comments.extend(
        module
            .comments
            .into_iter()
            .filter(|comment| modules.iter().any(|module| module.contains(&comment.start))),
    );
    for (offset, code) in markdown::mdx::expression_code(&document) {
        comments.extend(
            plain_comments(&omnicaliber_syntax::extract_comments(&code, language, 0))
                .into_iter()
                .map(|comment| SourceComment {
                    start: offset + comment.start,
                    text: comment.text,
                }),
        );
    }
    comments.sort_by_key(|comment| comment.start);
    Ok(SourceFacts {
        declarations: module.declarations,
        comments,
    })
}

fn plain_comments(extraction: &omnicaliber_syntax::Extraction) -> Vec<SourceComment> {
    extraction
        .comments
        .iter()
        .flat_map(|comment| &comment.fragments)
        .map(|fragment| SourceComment {
            start: fragment.span.start,
            text: fragment.text.clone(),
        })
        .collect()
}

fn native_facts(
    source: &str,
    language: omnicaliber_syntax::Language,
    declarations: bool,
    native: Option<&mut Option<omnicaliber_syntax::Extraction>>,
) -> SourceFacts {
    let context = if native.is_some() {
        omnicaliber_syntax::DEFAULT_CONTEXT_BYTES
    } else {
        0
    };
    let (extraction, declarations) = if declarations {
        let (comments, declarations) =
            omnicaliber_syntax::extract_comments_and_declarations(source, language, context);
        (comments, Some(declarations))
    } else {
        (
            omnicaliber_syntax::extract_comments(source, language, context),
            None,
        )
    };
    let comments = plain_comments(&extraction);
    if let Some(slot) = native {
        *slot = Some(extraction);
    }
    SourceFacts {
        declarations,
        comments,
    }
}

fn configuration_facts(
    extension: &str,
    source: &str,
    needs_declarations: bool,
) -> Option<SourceFacts> {
    let format = ConfigFormat::from_extension(extension)?;
    let (declarations, values) = config_facts(source, format, needs_declarations);
    let comments = match format {
        ConfigFormat::Json => Vec::new(),
        ConfigFormat::Yaml | ConfigFormat::Toml => hash_comments(source, values),
    };
    Some(SourceFacts {
        declarations: needs_declarations.then_some(declarations),
        comments,
    })
}

/// YAML and TOML `#` lines. A line inside a value, such as a multi-line string
/// or a YAML block scalar, is never a comment.
fn hash_comments(source: &str, mut values: Vec<std::ops::Range<usize>>) -> Vec<SourceComment> {
    values.sort_by_key(|span| span.start);
    let mut values = values.into_iter().peekable();
    // The furthest end of the values that start before the current line's text.
    let mut value_end = 0;
    let mut comments = Vec::new();
    let mut offset = 0;
    for line in source.split_inclusive('\n') {
        let indent = line.len() - line.trim_start().len();
        let start = offset + indent;
        offset += line.len();
        let Some(body) = line.trim_start().strip_prefix('#') else {
            continue;
        };
        while let Some(value) = values.next_if(|value| value.start < start) {
            value_end = value_end.max(value.end);
        }
        if start >= value_end {
            comments.push(SourceComment {
                start,
                text: body.trim().to_owned(),
            });
        }
    }
    comments
}

/// The checked file's original bytes as a sized text source.
pub(super) struct Text<'a> {
    source: &'a str,
    index: crate::artifacts::text::SourceIndex,
}

impl<'a> Text<'a> {
    pub(super) fn new(source: &'a str) -> Self {
        Self {
            source,
            index: crate::artifacts::text::SourceIndex::default(),
        }
    }
}

impl crate::artifacts::text::TextSource for Text<'_> {
    fn source(&self) -> &str {
        self.source
    }
    fn position(&self, offset: usize) -> Option<crate::artifacts::text::Position> {
        self.index.position(self.source, offset)
    }
    fn resolve_evidence(
        &self,
        span: std::ops::Range<usize>,
    ) -> Result<crate::artifacts::evidence::Evidence, String> {
        self.index.evidence(self.source, span)
    }
}

struct PeerFindings {
    peer: Arc<LinkedFile>,
    findings: Vec<super::Finding>,
}

/// Records which linked files a check read, so the report can cite them.
struct Recording<'a> {
    text_inputs: &'a [String],
    #[cfg(not(target_arch = "wasm32"))]
    review: Option<(Format, &'a crate::generation::Client)>,
    #[cfg(not(target_arch = "wasm32"))]
    reports: std::sync::Mutex<Vec<crate::document_review::Report>>,
    empty_targets: std::sync::OnceLock<&'static str>,
    grouped: std::sync::OnceLock<()>,
    peers: std::sync::Mutex<Vec<PeerFindings>>,
    checks: std::sync::Mutex<Vec<ValueCheck>>,
    files: &'a dyn LinkedFiles,
    read: std::sync::Mutex<std::collections::BTreeMap<String, InputSource>>,
}

impl<'a> Recording<'a> {
    fn new(
        files: &'a dyn LinkedFiles,
        format: Format,
        rule: &'a Rule,
        provider: Option<&'a crate::decisions::OpenRouter>,
    ) -> Self {
        #[cfg(target_arch = "wasm32")]
        let _ = (format, rule, provider);
        Self {
            #[cfg(not(target_arch = "wasm32"))]
            review: provider
                .filter(|_| {
                    rule.metadata()
                        .needs(crate::rule_services::RuleService::DocumentReview)
                })
                .and_then(|client| client.review_generator.as_deref())
                .map(|generator| (format, generator)),
            #[cfg(not(target_arch = "wasm32"))]
            reports: std::sync::Mutex::default(),
            text_inputs: rule.text_inputs(),
            empty_targets: std::sync::OnceLock::new(),
            grouped: std::sync::OnceLock::new(),
            peers: std::sync::Mutex::default(),
            checks: std::sync::Mutex::default(),
            files,
            read: std::sync::Mutex::default(),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn take_reviews(&self) -> Vec<crate::document_review::Report> {
        std::mem::take(
            &mut *self
                .reports
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
    }

    fn capture_peers(
        &mut self,
        sink: &mut CheckSink<'_>,
        rule: &str,
        files: &dyn LinkedFiles,
    ) -> bool {
        let mut complete = true;
        let batches = self
            .peers
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for PeerFindings { peer, findings } in batches.drain(..) {
            complete &= sink.peer_findings(rule, &peer, &files.display_path(&peer.path), findings);
        }
        complete
    }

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
    fn members(&self, pattern: &str, limit: usize) -> Result<Vec<String>, String> {
        self.files.members(pattern, limit)
    }

    fn report_peer(
        &self,
        peer: Arc<LinkedFile>,
        findings: Vec<super::Finding>,
    ) -> Result<(), String> {
        self.peers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(PeerFindings { peer, findings });
        Ok(())
    }

    fn report_empty_targets(&self, reason: &'static str) {
        self.empty_targets.get_or_init(|| reason);
    }

    fn group_findings(&self) {
        self.grouped.get_or_init(|| ());
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn approved_paths(&self, patterns: &[String]) -> Result<Vec<String>, String> {
        if self.review.is_none() {
            return Err("document review was not granted".into());
        }
        self.files.approved_paths(patterns)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn review_context(&self) -> Option<(Format, &crate::generation::Client)> {
        self.review
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn reviewed(&self, report: crate::document_review::Report) {
        self.reports
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(report);
    }

    fn incoming(&self) -> Option<&[usize]> {
        self.files.incoming()
    }

    fn checked(&self, mut check: ValueCheck) {
        if check.skipped_read.is_none()
            && let Some(path) = &check.target
        {
            check.snapshot = self
                .read
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(path)
                .and_then(|input| input.snapshot.clone())
                .or(check.snapshot);
        }
        self.checks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(check);
    }

    fn checks_separately(
        &self,
        path: &str,
        rule: &str,
        matches: &dyn Fn(&serde_json::Value) -> bool,
    ) -> bool {
        self.files.checks_separately(path, rule, matches)
    }

    fn read(&self, path: &str) -> Linked {
        let document = self.text_inputs.iter().any(|input| input == path);
        #[cfg(not(target_arch = "wasm32"))]
        let document = document || self.review.is_some();
        let linked = if document {
            self.files.read_document(path)
        } else {
            self.files.read(path)
        };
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

    fn base_facts(
        &self,
        path: &str,
        earlier: &str,
        text: &str,
    ) -> Result<Option<SourceFacts>, String> {
        self.files.base_facts(path, earlier, text)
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

/// Run the linked-source rules among `rules` that need no host service. Those
/// that need one fail. Returns their report, which is absent when there are no
/// linked-source rules, and the other rules. The caller runs those on the file's
/// view and combines both reports.
///
/// The returned rules know which directives this stage used.
#[must_use]
pub fn lint_linked_source(
    format: Format,
    source: &str,
    rules: &[Rule],
    linked: LinkedInputs<'_>,
) -> (Option<RunReport>, Vec<Rule>) {
    let (selected, others): (Vec<_>, Vec<_>) =
        rules.iter().cloned().partition(select(format, rules));
    if selected.is_empty() {
        return (None, others);
    }
    let cancel = crate::cancellation::Cancellation::default();
    let run = std::pin::pin!(run(
        format,
        Some(source.as_bytes()),
        &selected,
        Some(Ok(linked)),
        StageComments::default(),
        None,
        &cancel,
    ));
    // Deterministic checks never await, so the run completes on its first poll.
    let stage = match run.poll(&mut std::task::Context::from_waker(std::task::Waker::noop())) {
        std::task::Poll::Ready(stage) => stage,
        std::task::Poll::Pending => not_run(
            format,
            Some(source.as_bytes()),
            &selected,
            "the deterministic source stage didn't finish; a rule awaited a service",
        ),
    };
    let others = share_directives(&others, stage.directives);
    (Some(stage.report), others)
}

/// [`lint_linked_source`] for a host that can await model judgments and issue
/// lookups through `services`.
pub async fn lint_linked_source_async(
    format: Format,
    source: &str,
    rules: &[Rule],
    linked: LinkedInputs<'_>,
    services: super::Services<'_>,
    cancel: &crate::cancellation::Cancellation,
) -> (Option<RunReport>, Vec<Rule>) {
    let (selected, others): (Vec<_>, Vec<_>) =
        rules.iter().cloned().partition(select(format, rules));
    if selected.is_empty() {
        return (None, others);
    }
    let stage = run(
        format,
        Some(source.as_bytes()),
        &selected,
        Some(Ok(linked)),
        StageComments::default(),
        Some(services),
        cancel,
    )
    .await;
    let others = share_directives(&others, stage.directives);
    (Some(stage.report), others)
}

/// YAML fields have no document-wide suppression pass. The linked stage
/// can account for directives that name its own rules.
pub(super) fn select(format: Format, rules: &[Rule]) -> impl Fn(&Rule) -> bool + use<> {
    let finalize = format == Format::Yaml && rules.iter().any(reads);
    move |rule| {
        reads(rule) || (finalize && matches!(rule.executor(), Executor::SuppressionFinalizer(_)))
    }
}

/// Whether this stage runs `rule`.
pub(super) fn reads(rule: &Rule) -> bool {
    rule.metadata().analysis() == Analysis::LinkedSource
}

/// Why a linked-source rule has nothing to check in a file.
const NO_COMMENTS: &str = "does not read comments in this type of file";

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn rejection(
    requirements: SourceRequirements,
    format: Format,
    path: Option<&Path>,
) -> Option<&'static str> {
    let source = path.filter(|_| format.is_text()).map(Path::to_string_lossy);
    match requirements {
        SourceRequirements::Document => (!matches!(format, Format::Markdown | Format::Text)
            || path.is_none())
        .then_some("needs a Markdown or plain text file with a checkout path"),
        SourceRequirements::SourceAndDeclarations => source
            .is_none_or(|path| source_reader(&path, format).is_none())
            .then_some("needs a supported source file with a checkout path"),
        SourceRequirements::Comments | SourceRequirements::CommentsAndDeclarations => {
            (!source.is_some_and(|path| has_source_comments(&path, format))).then_some(NO_COMMENTS)
        }
    }
}

#[derive(Default)]
pub(super) struct StageComments<'a> {
    pub adapted: Option<Result<super::source_text::Comments, String>>,
    pub native: Option<&'a mut Option<omnicaliber_syntax::Extraction>>,
}

/// Run linked-source `rules` on one file. Whatever keeps them from running fails
/// each of them by name. `linked` is absent when the host supplies no linked
/// files, and an error when it can't for this file. Without `services`, only
/// rules that need none run.
pub(super) async fn run(
    format: Format,
    bytes: Option<&[u8]>,
    rules: &[Rule],
    linked: Option<Result<LinkedInputs<'_>, &str>>,
    comments: StageComments<'_>,
    services: Option<super::Services<'_>>,
    cancel: &crate::cancellation::Cancellation,
) -> StageResult {
    let prepared = (|| {
        let linked = linked.ok_or("the host supplies no linked files")??;
        let bytes = bytes
            .filter(|_| format.is_text())
            .ok_or_else(|| NO_COMMENTS.to_owned())?;
        let source = std::str::from_utf8(bytes).map_err(|error| error.to_string())?;
        let plain = rules.iter().all(|rule| {
            rule.text_inputs().iter().any(|path| path == linked.path)
                || rule.descriptor().source_requirements == SourceRequirements::Document
        });
        let reader = source_format(linked.path, format)
            .or_else(|| plain.then_some(Format::Text))
            .ok_or(NO_COMMENTS)?;
        let declarations = rules.iter().any(|rule| {
            matches!(
                rule.descriptor().source_requirements,
                SourceRequirements::CommentsAndDeclarations
                    | SourceRequirements::SourceAndDeclarations
            )
        });
        let facts = if reader == Format::Text && plain {
            SourceFacts {
                declarations: None,
                comments: Vec::new(),
            }
        } else {
            format_facts(reader, source, declarations, comments.native)?
                .ok_or_else(|| NO_COMMENTS.to_owned())?
        };
        Ok::<_, String>((linked, source, facts))
    })();
    match prepared {
        Ok((linked, source, facts)) => {
            let file = SourceFile {
                format,
                path: linked.path,
                source,
                facts: &facts,
            };
            check(
                format,
                &file,
                rules,
                linked.files,
                comments.adapted,
                services,
                cancel,
            )
            .await
        }
        Err(message) => not_run(format, bytes, rules, &message),
    }
}

/// Every rule failed for the same reason. A rule that didn't run might have used
/// any bare directive that it reads. A view that shares those directives must
/// leave them unjudged.
fn not_run(format: Format, bytes: Option<&[u8]>, rules: &[Rule], message: &str) -> StageResult {
    let shared = view_reads_directives(format);
    StageResult {
        report: unreadable(bytes, rules, message),
        directives: OtherStage {
            failed: rules
                .iter()
                .filter(|_| shared)
                .map(|rule| rule.id().to_owned())
                .collect(),
            ..OtherStage::default()
        },
    }
}

fn embedded_comments(
    format: Format,
    source: &str,
) -> Option<Result<super::source_text::Comments, String>> {
    (matches!(format, Format::Code(_) | Format::Yaml | Format::Toml) && source.contains("<!--"))
        .then(|| super::source_text::native_comments(format, source))
}

fn directive_comments(
    format: Format,
    file: &SourceFile<'_>,
    adapted: Option<Result<super::source_text::Comments, String>>,
    artifact: &mut super::run_results::ArtifactAccumulator,
) -> Vec<SourceComment> {
    // Keep native declarations and TODOs even when an adapter supplies the directives.
    let read = adapted.or_else(|| embedded_comments(format, file.source));
    match read {
        Some(Ok(comments)) => {
            if matches!(format, Format::Configured(_)) {
                super::capture::errors(artifact, comments.errors.iter().cloned().map(Into::into));
            }
            comments.all()
        }
        Some(Err(error)) => {
            artifact.fail(super::run_results::Failure::stage(
                super::run_results::FailureSubject::Comments,
                error,
            ));
            Vec::new()
        }
        None => file.facts.comments.clone(),
    }
}

#[derive(Default)]
struct LinkedEvidence {
    inputs: std::collections::BTreeMap<String, std::collections::BTreeMap<String, InputSource>>,
    grouped: Vec<String>,
    checks: Vec<ValueCheck>,
    #[cfg(not(target_arch = "wasm32"))]
    reviews: Vec<crate::document_review::Report>,
}

impl LinkedEvidence {
    fn collect(&mut self, id: &str, recording: Recording<'_>) {
        #[cfg(not(target_arch = "wasm32"))]
        self.reviews.extend(recording.take_reviews());
        self.checks
            .extend(recording.checks.into_inner().unwrap_or_default());
        if recording.grouped.get().is_some() {
            self.grouped.push(id.to_owned());
        }
        let read = recording.read.into_inner().unwrap_or_default();
        if !read.is_empty() {
            self.inputs.insert(id.to_owned(), read);
        }
    }
}

fn check_exceptions(
    sink: &mut CheckSink<'_>,
    document: &Text<'_>,
    rules: &[Rule],
    suppressions: &Suppressions,
    completed: &[String],
) {
    if rules
        .iter()
        .any(|rule| matches!(rule.executor(), Executor::SuppressionFinalizer(_)))
    {
        let mut findings = Vec::new();
        crate::finding_management::unused_suppression::append_scoped(
            &mut findings,
            document,
            suppressions,
            &completed.iter().map(String::as_str).collect(),
        );
        sink.findings(findings);
    }
}

async fn check(
    format: Format,
    file: &SourceFile<'_>,
    rules: &[Rule],
    files: &dyn LinkedFiles,
    adapted: Option<Result<super::source_text::Comments, String>>,
    services: Option<super::Services<'_>>,
    cancel: &crate::cancellation::Cancellation,
) -> StageResult {
    let document = &Text::new(file.source);
    let budgets = PeerBudgets::default();
    let provider = services.and_then(|services| services.provider);
    let granted = services.map(super::Granted::new);
    let mut artifact = super::capture::begin(document, &crate::rules::rule_ids(rules))
        .with_finding_policy(super::capture::rule_policy(rules))
        .with_identities(super::identity::run_identities(rules, provider));
    let comments = directive_comments(format, file, adapted, &mut artifact);
    let suppressions = Suppressions::from_comments(document, comments).for_rules(rules);
    let mut evidence = LinkedEvidence::default();
    let mut empty_targets = Vec::new();
    let mut completed = Vec::new();
    let mut failed = Vec::new();
    let mut unplanned = false;
    {
        let mut sink = CheckSink::new(document, &mut artifact);
        sink.forbidden(&suppressions);
        for error in super::capture::mistakes_for(document, &suppressions, rules) {
            sink.error(error);
        }
        for rule in distinct(rules).filter(|rule| reads(rule)) {
            let limited = budgets.reader(files, rule);
            let mut recording = Recording::new(&limited, format, rule, provider);
            let result = match (rule.executor(), granted.as_ref()) {
                (Executor::LinkedSource(check), _) => check(file, &recording, &suppressions),
                (Executor::SourceFile(check), _) => check(file, &suppressions),
                (Executor::AsyncLinkedSource(_) | Executor::AsyncSourceFile(_), Some(granted))
                    if granted.unplanned(rule) =>
                {
                    unplanned = true;
                    continue;
                }
                (Executor::AsyncLinkedSource(check), Some(granted)) => {
                    check(file, &recording, granted.to(rule), cancel, &suppressions).await
                }
                (Executor::AsyncSourceFile(check), Some(granted)) => {
                    let services = super::Services {
                        project: None,
                        ..granted.to(rule)
                    };
                    check(file, services, cancel, &suppressions).await
                }
                (Executor::AsyncLinkedSource(_) | Executor::AsyncSourceFile(_), None) => {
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
            let local = sink.append_complete(attribute(result, document, rule.id()));
            let peers = recording.capture_peers(&mut sink, rule.id(), files);
            let outcome = if local && peers {
                if let Some(reason) = recording.empty_targets.get() {
                    empty_targets.push((rule.rule_id().clone(), *reason));
                }
                &mut completed
            } else {
                &mut failed
            };
            outcome.push(rule.id().to_owned());
            evidence.collect(rule.id(), recording);
        }
        check_exceptions(&mut sink, document, rules, &suppressions, &completed);
    }
    artifact.empty_targets.extend(empty_targets);
    artifact.record_inputs(evidence.inputs);
    for id in evidence.grouped {
        artifact.group_findings(&id, file.path);
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        artifact.document_reviews = evidence.reviews;
    }
    artifact.value_checks = evidence.checks;
    if files.incoming().is_some() {
        artifact.partial_values = rules.first().map(|rule| rule.id().to_owned());
    }
    let hidden = suppressions.hidden();
    StageResult {
        report: super::capture::finish(artifact, unplanned),
        directives: directives(
            format,
            suppressions.into_protected(),
            completed,
            failed,
            hidden,
        ),
    }
}

/// What the file's view needs to know to judge its directives. `hidden` lists
/// the rule and offset of each occurrence that a directive hid.
pub(super) fn directives(
    format: Format,
    protected: std::collections::BTreeSet<String>,
    completed: Vec<String>,
    failed: Vec<String>,
    hidden: Vec<(String, usize)>,
) -> OtherStage {
    if view_reads_directives(format) {
        return OtherStage {
            protected,
            completed,
            failed,
            suppressed: hidden,
        };
    }
    // The stage and the view read different comments here, and the view judges a
    // directive against its own comment. Leave a bare one that was used alone.
    OtherStage {
        failed: hidden.into_iter().map(|(rule, _)| rule).collect(),
        ..OtherStage::default()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "fixtures are known to parse")]
mod tests {
    use super::*;

    #[test]
    fn value_directives_need_comments_and_declarations_in_the_selected_format() {
        assert!(!can_declare_synced_value("page.mdx", Format::Markdown));
        assert!(can_declare_synced_value("page.md", Format::Mdx));
        assert!(!can_declare_synced_value("pins.json", Format::Json));
        assert!(can_declare_synced_value("pins.yaml", Format::Yaml));
    }

    #[test]
    fn code_comments_are_split_into_lines_for_suppressions() {
        let facts = source_facts(
            "limits.rs",
            "// omnicaliber-disable-next-line omnicaliber/sync\n// omnicaliber-sync: a.ts\nconst A: u8 = 1;\n",
        )
        .unwrap()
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
    fn comments_only_preserves_source_offsets_without_declarations() {
        for (path, source) in [
            ("a.rs", "// note\nconst X: u8 = 1;"),
            ("a.py", "# note\nx = '# literal'"),
            ("a.ts", "// note\nexport const x = 1;"),
            ("a.mdx", "export const x = 1 // note\n\n{/* other */}\n"),
            ("a.yaml", "# note\nnested:\n  x: |\n    # literal\n"),
            ("a.toml", "[nested]\n# note\nx = [\n# inside array\n1]\n"),
        ] {
            let full = source_facts(path, source).unwrap().unwrap();
            let format = Format::from_path(path).unwrap();
            let lean = format_facts(format, source, false, None).unwrap().unwrap();
            assert!(lean.declarations.is_none(), "{path}");
            assert!(full.declarations.is_some(), "{path}");
            assert!(!full.comments.is_empty(), "{path}");
            let positions = |facts: &SourceFacts| {
                facts
                    .comments
                    .iter()
                    .map(|c| (c.start, c.text.clone()))
                    .collect::<Vec<_>>()
            };
            assert_eq!(positions(&lean), positions(&full), "{path}");
        }
    }

    #[test]
    fn comments_only_retains_native_parse_failures_for_the_comment_view() {
        let mut native = None;
        let source = "// note\nfn broken( {";
        let format = Format::from_path("a.rs").unwrap();
        let facts = format_facts(format, source, false, Some(&mut native))
            .unwrap()
            .unwrap();
        assert!(facts.declarations.is_none());
        assert_eq!(facts.comments[0].text, "note");
        let errors = native.unwrap().errors;
        assert!(
            errors.iter().any(|error| error.span.is_some()),
            "{errors:?}"
        );
    }

    #[test]
    fn hash_lines_inside_values_are_not_comments() {
        let source = "# lead\nkey: |\n  # text\nnext: 1 # trailing\n";
        let facts = source_facts("c.yaml", source).unwrap().unwrap();
        let texts: Vec<_> = facts.comments.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(texts, ["lead"]);
        assert!(source_facts("notes.txt", "x").unwrap().is_none());
        let notes = source_facts("notes.md", "<!-- omnicaliber-label: a -->\ntext\n")
            .unwrap()
            .unwrap();
        assert!(notes.declarations.is_none());
        assert_eq!(notes.comments[0].text, "omnicaliber-label: a");
        assert_eq!(notes.comments[0].start, 0);
        let data = source_facts("data.json", "{}").unwrap().unwrap();
        assert!(data.comments.is_empty());
    }

    #[test]
    fn directives_inside_unnamed_scalars_are_data() {
        for directive in ["# omnicaliber-disable", "# <!-- omnicaliber-disable -->"] {
            for (path, text) in [
                (
                    "a.yml",
                    format!("items:\n  - |\n    {directive}\nc: hello\n"),
                ),
                ("a.yml", format!("- |\n  {directive}\n- hello\n")),
                (
                    "a.toml",
                    format!("[[item]]\ntext = \"\"\"\n{directive}\n\"\"\"\nc = 1\n"),
                ),
            ] {
                let facts = source_facts(path, &text).unwrap().unwrap();
                assert!(facts.comments.is_empty(), "{text}");
            }
        }
    }

    #[test]
    fn mdx_comments_and_exports_keep_their_source_offsets() {
        let source = "---\ntitle: \u{e9}t\u{e9}\n---\n\n{/* first */}\nexport const A = 1\n// second\nexport const B = 'b' /* third */\n\n\u{c9}t\u{e9} {/* fourth */} and {x /* fifth */}.\n\n<Tab a={{/* prop */}}>\n\n{{b: 1, // sixth\n}}\n\n{x && <b>{/* seventh */}</b>}\n\n</Tab>\n\n```js\n// code\n```\n";
        let facts = source_facts("a.MDX", source).unwrap().unwrap();
        let comments: Vec<_> = facts
            .comments
            .iter()
            .map(|comment| comment.text.trim())
            .collect();
        assert_eq!(
            comments,
            [
                "first", "second", "third", "fourth", "fifth", "sixth", "seventh"
            ]
        );
        for comment in &facts.comments {
            let rest = source[comment.start..]
                .trim_start_matches(['/', '*'])
                .trim_start();
            assert!(rest.starts_with(comment.text.trim()), "{comment:?}");
        }
        let declarations = facts.declarations.unwrap();
        assert!(declarations.errors.is_empty(), "{declarations:?}");
        let found: Vec<_> = declarations
            .declarations
            .iter()
            .map(|found| {
                (
                    &source[found.name_span.clone()],
                    &source[found.value_span.clone().unwrap()],
                    found.leading_comments[0].text.trim(),
                )
            })
            .collect();
        assert_eq!(found, [("A", "1", "first"), ("B", "'b'", "second")]);

        // Quote markers aren't part of a comment, but `>` in code is kept.
        let quoted = "> > {a /*\n> > eighth\n> > */}\n\n{a\n> b /* ninth */}\n";
        let comments = source_facts("a.mdx", quoted).unwrap().unwrap().comments;
        let found: Vec<_> = comments
            .iter()
            .map(|comment| comment.text.trim())
            .filter(|text| !text.is_empty())
            .collect();
        assert_eq!(found, ["eighth", "ninth"]);
        assert!(quoted[comments[1].start..].starts_with(" > eighth"));

        let error = source_facts("a.mdx", "One\n\n<Tab>\n").unwrap_err();
        assert!(error.contains("invalid MDX at line"), "{error}");
        assert!(matches!(
            linked_file("a.mdx", "<Tab>"),
            Linked::Unreadable(_)
        ));
    }
}
