//! Shared inputs for rules that analyze prose across file formats.
use super::prose::ProseView;
use std::{
    borrow::Cow,
    collections::HashMap,
    ops::Range,
    sync::{Mutex, OnceLock},
};

/// One-based line and UTF-8 byte column, not display width or UTF-16 units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    /// One-based line number.
    pub line: usize,
    /// One-based byte column; tabs count as one byte.
    pub column: usize,
}

/// Immutable UTF-8 source and diagnostic coordinates, independent of syntax.
pub trait TextSource {
    /// Original textual input, or an explicitly documented derived transcript.
    fn source(&self) -> &str;

    /// Identify the original bytes, including when evaluation produces no findings.
    /// Derived adapters with empty representations must expose their captured identity.
    /// # Errors
    /// Rejects adapters that cannot establish original provenance.
    fn original_snapshot(&self) -> Result<super::evidence::Snapshot, String> {
        self.resolve_evidence(0..self.source().len())
            .map(|evidence| evidence.representation().original().clone())
    }

    /// Resolve a representation span to the original snapshot.
    /// Custom adapters must opt in; derived text is never assumed to be original.
    ///
    /// # Errors
    /// Returns unsupported or invalid mapping errors.
    fn resolve_evidence(&self, _span: Range<usize>) -> Result<super::evidence::Evidence, String> {
        Err("original snapshot mapping is unsupported for this adapter".into())
    }

    /// Locate a UTF-8 boundary with one-based lines and byte columns.
    /// The default scans the source; adapters serving repeated queries should
    /// override this with a snapshot-local line index.
    fn position(&self, offset: usize) -> Option<Position> {
        SourceIndex::default().position(self.source(), offset)
    }

    /// Recover an exact original slice, rejecting invalid UTF-8 boundaries.
    fn source_text(&self, span: Range<usize>) -> Option<&str> {
        self.source().get(span)
    }
}

/// Original spelling and starting-line context borrowed from one source snapshot.
#[derive(Debug, PartialEq, Eq)]
pub struct SourceLocation<'a> {
    /// One-based location of the span start.
    pub position: Position,
    /// Exact spelling of the requested span.
    pub source_text: &'a str,
    /// Starting line with its trailing line ending removed.
    pub context: &'a str,
    /// Original bytes from the line start to the span start.
    pub prefix: &'a str,
}

/// Owned immutable source for bindings that cannot retain a borrowed document.
/// The line index is initialized once and lives as long as the source.
#[derive(Debug)]
pub struct SourceSnapshot {
    source: String,
    index: SourceIndex,
}

impl TextSource for SourceSnapshot {
    fn source(&self) -> &str {
        &self.source
    }

    fn position(&self, offset: usize) -> Option<Position> {
        self.index.position(&self.source, offset)
    }

    fn resolve_evidence(&self, span: Range<usize>) -> Result<super::evidence::Evidence, String> {
        self.index.evidence(&self.source, span)
    }
}

impl SourceSnapshot {
    /// Retain the source without parsing or normalizing it.
    #[must_use]
    pub fn new(source: String) -> Self {
        Self {
            source,
            index: SourceIndex::default(),
        }
    }

    /// Recover exact spelling; invalid ranges and UTF-8 boundaries return `None`.
    #[must_use]
    pub fn source_text(&self, span: Range<usize>) -> Option<&str> {
        self.source.get(span)
    }

    /// Locate an original span, including empty spans at EOF.
    #[must_use]
    pub fn location(&self, span: Range<usize>) -> Option<SourceLocation<'_>> {
        self.index.location(&self.source, span)
    }
}

/// Ranges of text joined from a source's fragments, each with its source range.
pub(crate) type Mappings = Vec<(Range<usize>, Range<usize>)>;

/// The source range behind `span` of text that was joined from fragments. It
/// covers the gaps between fragments, such as comment delimiters.
pub(crate) fn original_span(
    mappings: &[(Range<usize>, Range<usize>)],
    span: Range<usize>,
) -> Result<Range<usize>, String> {
    let pieces: Vec<_> = mappings
        .iter()
        .filter_map(|(derived, original)| {
            let start = span.start.max(derived.start);
            let end = span.end.min(derived.end);
            (start < end).then(|| {
                (original.start + start - derived.start)..(original.start + end - derived.start)
            })
        })
        .collect();
    Ok(pieces
        .first()
        .ok_or("comment finding has no original evidence")?
        .start..pieces.last().ok_or("missing comment evidence")?.end)
}

/// A parsed comment that can contain a suppression directive.
#[derive(Clone, Debug)]
#[cfg_attr(
    not(target_arch = "wasm32"),
    derive(serde::Serialize, serde::Deserialize)
)]
pub struct SourceComment {
    /// Byte offset of the comment's opening delimiter.
    pub start: usize,
    /// Comment body, without delimiters.
    pub text: String,
}

/// Capability consumed by prose rules; each adapter owns eligibility and decoding.
pub trait ProseArtifact: TextSource {
    /// Optional heading provider for contextual prose checks.
    fn prose_headings(&self) -> Option<&dyn super::headings::HeadingArtifact> {
        None
    }

    /// Complete structural regions for occurrence selection.
    ///
    /// # Errors
    /// Unsupported adapters and partial extraction must return an error.
    fn prose_regions(&self) -> Result<Vec<super::scopes::ProseRegion>, super::prose::ProseError> {
        Err(super::prose::ProseError(
            "structural prose scopes are unsupported for this adapter".into(),
        ))
    }

    /// Approve a batch of decoded-range replacements without changing source syntax.
    /// Return one encoded replacement (or `None`) per input, in the same order.
    /// Accepted replacements form one atomic batch; arbitrary subsets may be unsafe.
    /// The default leaves every suggestion diagnostic-only.
    fn prose_replacements(&self, replacements: &[(Range<usize>, &str)]) -> Vec<Option<String>> {
        vec![None; replacements.len()]
    }

    /// Decoded prose with original-source evidence.
    fn prose(&self) -> ProseView;
    /// Parsed comments in source order. Exclude code samples and raw-text strings.
    fn comments(&self) -> Vec<SourceComment>;
}

// Each owning snapshot keeps this index tied to one immutable source.
#[derive(Debug, Default)]
pub(crate) struct SourceIndex {
    starts: OnceLock<Vec<usize>>,
    representation: OnceLock<super::evidence::Representation>,
    passages: Passages,
}
impl SourceIndex {
    /// How often `passage` occurs in the source, whatever its line endings.
    pub(crate) fn occurrences(&self, source: &str, passage: &str) -> usize {
        self.passages.count(source, passage)
    }

    pub(crate) fn evidence(
        &self,
        source: &str,
        span: Range<usize>,
    ) -> Result<super::evidence::Evidence, String> {
        let representation = self
            .representation
            .get_or_init(|| super::evidence::Representation::source(source));
        super::evidence::source_with_representation(source, span, representation.clone())
    }

    pub(crate) fn location<'a>(
        &self,
        source: &'a str,
        span: Range<usize>,
    ) -> Option<SourceLocation<'a>> {
        let source_text = source.get(span.clone())?;
        let position = self.position(source, span.start)?;
        let starts = self.starts.get()?;
        let line_start = starts[position.line - 1];
        let line_end = starts.get(position.line).copied().unwrap_or(source.len());
        Some(SourceLocation {
            position,
            source_text,
            context: source[line_start..line_end].trim_end_matches(['\r', '\n']),
            prefix: &source[line_start..span.start],
        })
    }

    pub(crate) fn position(&self, source: &str, offset: usize) -> Option<Position> {
        if !source.is_char_boundary(offset) {
            return None;
        }
        let starts = self.starts.get_or_init(|| line_starts(source));
        let line = starts.partition_point(|&start| start <= offset);
        Some(Position {
            line,
            column: offset - starts[line - 1] + 1,
        })
    }
}

/// Byte offset where each line starts, as [`TextSource::position`] numbers lines.
/// LF, CRLF, and a lone CR each end a line. A final line ending starts one more,
/// empty line at the end of the source.
#[must_use]
pub fn line_starts(source: &str) -> Vec<usize> {
    let mut starts = vec![0];
    let mut bytes = source.bytes().enumerate().peekable();
    while let Some((index, byte)) = bytes.next() {
        match byte {
            b'\r' if bytes.peek().is_some_and(|&(_, next)| next == b'\n') => {
                bytes.next();
                starts.push(index + 2);
            }
            b'\r' | b'\n' => starts.push(index + 1),
            _ => {}
        }
    }
    starts
}

/// A decoded field and the source envelope that produced it.
/// The envelope is evidence, not a character-by-character edit map.
#[derive(Clone, Debug)]
pub struct TextField {
    /// Decoded text, before any rule-specific normalization.
    pub text: String,
    /// Original UTF-8 source envelope, absent for inferred values.
    pub span: Option<Range<usize>>,
}

/// Conservative replacement alphabet shared by markup adapters. Punctuation
/// needs context-specific escaping; keep those suggestions diagnostic-only.
fn plain_replacement(replacement: &str) -> Option<String> {
    (!replacement.is_empty()
        && replacement.trim() == replacement
        && replacement.chars().all(|c| c.is_alphanumeric() || c == ' '))
    .then(|| replacement.to_owned())
}

struct Candidate {
    index: usize,
    source: Range<usize>,
    prose: Range<usize>,
    replacement: String,
}

/// Map and validate all eligible edits together, with one parse supplied by the adapter.
pub(crate) fn approve_replacements(
    source: &str,
    prose: &ProseView,
    replacements: &[(Range<usize>, &str)],
    validate: impl FnOnce(&str, &str) -> bool,
) -> Vec<Option<String>> {
    let mut result = vec![None; replacements.len()];
    let mut candidates: Vec<_> = replacements
        .iter()
        .enumerate()
        .filter_map(|(index, (range, text))| {
            Some(Candidate {
                index,
                source: prose.edit_target(range.clone())?,
                prose: range.clone(),
                replacement: plain_replacement(text)?,
            })
        })
        .collect();
    if candidates.is_empty() {
        return result;
    }
    candidates.sort_by_key(|candidate| candidate.source.start);
    if candidates
        .windows(2)
        .any(|pair| pair[0].source.end > pair[1].source.start)
    {
        return result;
    }
    let updated = replace_ranges(
        source,
        candidates
            .iter()
            .map(|c| (c.source.clone(), c.replacement.as_str())),
    );
    candidates.sort_by_key(|candidate| candidate.prose.start);
    if candidates
        .windows(2)
        .any(|pair| pair[0].prose.end > pair[1].prose.start)
    {
        return result;
    }
    let expected = replace_ranges(
        prose.text(),
        candidates
            .iter()
            .map(|c| (c.prose.clone(), c.replacement.as_str())),
    );
    if validate(&updated, &expected) {
        for candidate in candidates {
            result[candidate.index] = Some(candidate.replacement);
        }
    }
    result
}

fn replace_ranges<'a>(text: &str, edits: impl Iterator<Item = (Range<usize>, &'a str)>) -> String {
    let mut output = String::with_capacity(text.len());
    let mut end = 0;
    for (range, replacement) in edits {
        output.push_str(&text[end..range.start]);
        output.push_str(replacement);
        end = range.end;
    }
    output.push_str(&text[end..]);
    output
}

/// Counts how often passages occur in one source, for the anchors that baselines
/// match. A report can hold a finding on every line, so after a few scans it
/// looks passages up in an index instead.
#[derive(Debug, Default)]
struct Passages {
    /// The source with every line ending written as `\n`.
    normalized: OnceLock<String>,
    counts: Mutex<HashMap<String, usize>>,
    index: OnceLock<Option<GramIndex>>,
}

/// How many different passages to scan for before indexing pays off.
const SCANS: usize = 32;

impl Passages {
    fn count(&self, source: &str, passage: &str) -> usize {
        let passage = normalize_lines(passage);
        if passage.is_empty() {
            return 0;
        }
        let mut counts = self
            .counts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(count) = counts.get(passage.as_ref()) {
            return *count;
        }
        let source = self
            .normalized
            .get_or_init(|| normalize_lines(source).into_owned());
        let index = if counts.len() < SCANS || passage.len() < GRAM {
            None
        } else {
            self.index.get_or_init(|| GramIndex::new(source)).as_ref()
        };
        let count = match index {
            Some(index) => index.count(source, &passage),
            None => scan(source, &passage),
        };
        counts.insert(passage.into_owned(), count);
        count
    }
}

fn normalize_lines(text: &str) -> Cow<'_, str> {
    if text.contains('\r') {
        Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        Cow::Borrowed(text)
    }
}

/// Count a passage by searching the whole source. Overlapping passages count
/// separately.
fn scan(source: &str, passage: &str) -> usize {
    let step = passage.chars().next().map_or(1, char::len_utf8);
    let mut count = 0;
    let mut from = 0;
    while let Some(found) = source[from..].find(passage) {
        count += 1;
        from += found + step;
    }
    count
}

/// Bytes in each indexed sequence.
const GRAM: usize = 8;

/// Where each sequence of [`GRAM`] bytes starts in a source, ordered by sequence.
#[derive(Debug)]
struct GramIndex(Vec<u32>);

impl GramIndex {
    /// `None` when the source is too large for the offsets.
    fn new(source: &str) -> Option<Self> {
        let sequences = source.len().saturating_sub(GRAM - 1);
        let mut offsets: Vec<_> = (0..u32::try_from(sequences).ok()?).collect();
        offsets.sort_unstable_by_key(|offset| gram(source, *offset));
        Some(Self(offsets))
    }

    /// Compare the passage only where its rarest sequence occurs.
    fn count(&self, source: &str, passage: &str) -> usize {
        let rarest = grams(passage)
            .enumerate()
            .step_by(GRAM / 2)
            .map(|(at, wanted)| {
                let start = self
                    .0
                    .partition_point(|known| gram(source, *known) < wanted);
                let found = self.0[start..].partition_point(|known| gram(source, *known) == wanted);
                (at, &self.0[start..start + found])
            })
            .min_by_key(|(_, found)| found.len());
        let Some((at, found)) = rarest else {
            return 0;
        };
        // Valid UTF-8 matches only at character boundaries.
        found
            .iter()
            .filter_map(|offset| (*offset as usize).checked_sub(at))
            .filter(|start| source.as_bytes()[*start..].starts_with(passage.as_bytes()))
            .count()
    }
}

fn gram(source: &str, offset: u32) -> &[u8] {
    let start = offset as usize;
    &source.as_bytes()[start..start + GRAM]
}

fn grams(text: &str) -> impl Iterator<Item = &[u8]> {
    text.as_bytes().windows(GRAM)
}

impl TextSource for str {
    fn source(&self) -> &str {
        self
    }
    fn resolve_evidence(&self, span: Range<usize>) -> Result<super::evidence::Evidence, String> {
        super::evidence::source(self, span)
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "test fixtures require valid locations and an initialized index"
)]
mod source_snapshot_tests {
    use super::{SCANS, SourceIndex, SourceSnapshot};

    #[test]
    fn indexed_passages_count_like_a_scan() {
        let mut source = String::from("aaaaaaaaaaaa\r\nünïcödé — ünïcödé\r\n");
        for line in 0..60 {
            source.extend(["line ", &line.to_string(), " says the same thing\r"]);
            source.push_str("a repeated line\n");
        }
        let normalized = source.replace("\r\n", "\n").replace('\r', "\n");
        let naive = |passage: &str| {
            let passage = passage.replace("\r\n", "\n").replace('\r', "\n");
            normalized
                .char_indices()
                .filter(|(at, _)| normalized[*at..].starts_with(&passage))
                .count()
        };
        let index = SourceIndex::default();
        let mut passages: Vec<String> = (0..=SCANS).map(|line| format!("line {line} ")).collect();
        passages.extend(
            [
                "aaaaaaaa",
                "aaaaaaaaaaa",
                "aa",
                "ünïcödé",
                "ünïcödé — ünïcödé",
                "a repeated line",
                "says the same thing\ra repeated line\r\nline",
                "absent from the source",
                "a repeated line\n\n",
                "—",
            ]
            .map(str::to_owned),
        );
        for passage in &passages {
            assert_eq!(
                index.occurrences(&source, passage),
                naive(passage),
                "{passage:?}"
            );
        }
        assert!(index.passages.index.get().is_some());
        assert_eq!(index.occurrences(&source, ""), 0);
    }

    #[test]
    fn repeated_locations_retain_source_and_index() {
        let snapshot = SourceSnapshot::new("first\r\nsecond".to_owned());
        assert!(snapshot.index.starts.get().is_none());
        let first = snapshot.location(7..13).unwrap();
        let starts = snapshot.index.starts.get().unwrap().as_ptr();
        for _ in 0..3 {
            let next = snapshot.location(7..13).unwrap();
            assert_eq!(first, next);
            assert_eq!(first.source_text.as_ptr(), next.source_text.as_ptr());
            assert_eq!(starts, snapshot.index.starts.get().unwrap().as_ptr());
        }
    }
}
