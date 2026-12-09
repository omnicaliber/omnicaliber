//! Shared inputs for rules that analyze prose across file formats.
use super::prose::ProseView;
use std::{ops::Range, sync::OnceLock};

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

/// A parsed comment that can contain a suppression directive.
#[derive(Clone, Debug)]
pub struct SourceComment {
    /// Byte offset of the comment's opening delimiter.
    pub start: usize,
    /// Comment body, without delimiters.
    pub text: String,
}

/// Capability consumed by prose rules; each adapter owns eligibility and decoding.
pub trait ProseArtifact: TextSource {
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
}
impl SourceIndex {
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

fn line_starts(source: &str) -> Vec<usize> {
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

/// Count the same normalized evidence used by source-baseline anchors.
pub(crate) fn normalized_occurrences(source: &str, context: &str) -> usize {
    let normalize = |text: &str| text.replace("\r\n", "\n").replace('\r', "\n");
    let source = normalize(source);
    let context = normalize(context);
    if context.is_empty() {
        return 0;
    }
    // Overlapping passages are distinct candidates too.
    source
        .char_indices()
        .filter(|(start, _)| source[*start..].starts_with(&context))
        .count()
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
    use super::SourceSnapshot;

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
