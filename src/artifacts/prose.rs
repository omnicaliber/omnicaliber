//! Format-independent decoded prose, measurements, and source evidence.
use std::ops::Range;
use std::sync::{LazyLock, OnceLock};

use regex::Regex;

static WORDS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[\p{L}\p{N}][\p{L}\p{N}\p{M}]*(?:['’\-][\p{L}\p{N}][\p{L}\p{N}\p{M}]*)*")
        .unwrap_or_else(|error| panic!("invalid built-in word pattern: {error}"))
});

/// Case-insensitive substring selection for decoded sentences.
/// An empty list leaves every sentence eligible for judgment.
#[derive(Default)]
pub struct SentenceFilter(Vec<String>);

impl SentenceFilter {
    /// Normalize the policy once instead of lowercasing it for every sentence.
    ///
    /// # Errors
    /// Rejects blank substrings.
    pub fn new(terms: &[String]) -> Result<Self, &'static str> {
        if terms.iter().any(|item| item.trim().is_empty()) {
            return Err("candidate_contains entries must not be blank");
        }
        Ok(Self(terms.iter().map(|term| term.to_lowercase()).collect()))
    }

    /// Whether any configured substring occurs in the sentence.
    #[must_use]
    pub fn matches(&self, sentence: &str) -> bool {
        if self.0.is_empty() {
            return true;
        }
        let lower = sentence.to_lowercase();
        self.0.iter().any(|term| lower.contains(term))
    }
}

/// Trimmed byte ranges for sentence judgments in one prose slice.
/// The offset locates the slice in decoded prose. A period between alphanumeric
/// characters belongs to the token, as in `SKILL.md` and `3.12`.
pub fn sentence_ranges(text: &str, offset: usize) -> impl Iterator<Item = Range<usize>> + '_ {
    let ends = text
        .match_indices(['.', '!', '?'])
        .filter_map(move |(index, mark)| {
            let end = index + mark.len();
            let internal = mark == "."
                && text[..index].ends_with(char::is_alphanumeric)
                && text[end..].starts_with(char::is_alphanumeric);
            (!internal).then_some(end)
        });
    let mut cursor = 0;
    ends.chain([text.len()]).filter_map(move |end| {
        let chunk = &text[cursor..end];
        cursor = end;
        let start = end - chunk.trim_start().len();
        let trimmed = chunk.trim();
        (!trimmed.is_empty()).then_some(offset + start..offset + start + trimmed.len())
    })
}

/// Invalid policy or occurrence supplied by a rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProseError(pub String);

impl std::fmt::Display for ProseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for ProseError {}

/// Index convention of a custom detector's string runtime.
#[derive(Clone, Copy, Debug)]
pub enum TextIndex {
    /// UTF-8 byte offsets, as in Rust.
    Utf8,
    /// Unicode scalar offsets, as in Python.
    Scalar,
    /// UTF-16 code units, as in JavaScript.
    Utf16,
}

#[derive(Clone, Debug)]
#[cfg_attr(
    not(target_arch = "wasm32"),
    derive(serde::Serialize, serde::Deserialize)
)]
struct Segment {
    text: Range<usize>,
    source: Range<usize>,
    literal: bool,
}

/// A match in decoded prose, with the original source fragments supporting it.
///
/// Source fragments exclude intervening markup. A decoded entity maps to its
/// complete original spelling, even when only part of its decoded value matches.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Occurrence {
    /// UTF-8 byte range in the prose view.
    pub text: Range<usize>,
    /// Original UTF-8 source ranges, in order.
    pub spans: Vec<Range<usize>>,
}

impl Occurrence {
    /// Source between the first and last fragments, including intervening syntax.
    /// Use this only for display. The fragments identify the judged text.
    #[must_use]
    pub fn source_excerpt<'a>(&self, source: &'a str) -> Option<&'a str> {
        source.get(self.spans.first()?.start..self.spans.last()?.end)
    }
}

/// Source that may hold prose but that the adapter couldn't identify as prose.
/// Expected exclusions, such as ordinary code blocks, are not listed.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(
    not(target_arch = "wasm32"),
    derive(serde::Serialize, serde::Deserialize)
)]
pub struct UnreadRegion {
    /// Original UTF-8 source range.
    pub span: Range<usize>,
    /// Why the adapter left the text out.
    pub reason: String,
}

/// Owned document-wide eligible prose and its source map.
///
/// Adapters choose eligible text and block boundaries. Rules use decoded UTF-8
/// ranges; occurrences retain original source fragments in reading order.
#[derive(Clone, Debug)]
#[cfg_attr(
    not(target_arch = "wasm32"),
    derive(serde::Serialize, serde::Deserialize)
)]
pub struct ProseView {
    text: String,
    segments: Vec<Segment>,
    /// Ascending text offsets where a new block starts, excluding offset zero.
    breaks: Vec<usize>,
    unread: Vec<UnreadRegion>,
    words: usize,
    #[cfg_attr(not(target_arch = "wasm32"), serde(skip))]
    scalar_offsets: OnceLock<Vec<usize>>,
    #[cfg_attr(not(target_arch = "wasm32"), serde(skip))]
    utf16_offsets: OnceLock<Vec<usize>>,
}

/// Builds an immutable prose view from one source snapshot.
pub struct ProseBuilder<'a> {
    source: &'a str,
    view: ProseView,
}

impl<'a> ProseBuilder<'a> {
    /// Start an empty view. Adapters append decoded fragments and separators.
    #[must_use]
    pub fn new(source: &'a str) -> Self {
        Self {
            source,
            view: ProseView {
                text: String::new(),
                segments: Vec::new(),
                breaks: Vec::new(),
                unread: Vec::new(),
                words: 0,
                scalar_offsets: OnceLock::new(),
                utf16_offsets: OnceLock::new(),
            },
        }
    }

    /// Append decoded text backed by a nonempty range in the immutable source.
    /// Literal fragments map byte-for-byte; transformed fragments map as a whole.
    ///
    /// # Errors
    /// Rejects invalid source ranges or empty decoded fragments.
    pub fn push(&mut self, text: &str, span: Range<usize>) -> Result<(), ProseError> {
        let raw = self
            .source
            .get(span.clone())
            .filter(|raw| !raw.is_empty())
            .ok_or(ProseError("invalid source fragment".into()))?;
        if text.is_empty() {
            return Err(ProseError("empty decoded fragment".into()));
        }
        let start = self.view.text.len();
        self.view.text.push_str(text);
        self.view.segments.push(Segment {
            text: start..self.view.text.len(),
            source: span,
            literal: raw == text,
        });
        Ok(())
    }

    pub(crate) fn push_coarse(&mut self, text: &str, span: Range<usize>) -> Result<(), ProseError> {
        self.push(text, span)?;
        if let Some(segment) = self.view.segments.last_mut() {
            segment.literal = false;
        }
        Ok(())
    }

    /// Whether more whitespace here would separate nothing.
    pub(crate) fn at_separator(&self) -> bool {
        self.view.text.is_empty() || self.view.text.ends_with(' ')
    }

    /// Record source that may hold prose but was left out.
    pub(crate) fn unread(&mut self, span: Range<usize>, reason: String) {
        self.view.unread.push(UnreadRegion { span, reason });
    }

    /// Finish adapter construction and count eligible words once.
    #[must_use]
    pub fn finish(mut self) -> ProseView {
        self.view.words = WORDS.find_iter(&self.view.text).count();
        self.view
    }

    /// Separate excluded or inline-broken content without introducing source
    /// evidence. Text on either side may still belong to one sentence.
    pub fn insert_separator(&mut self) {
        if !self.at_separator() {
            self.view.text.push(' ');
        }
    }

    /// Separate structural blocks, such as a heading and the paragraph after it.
    /// Sentence-level consumers never join text across a block break.
    pub fn insert_block_break(&mut self) {
        self.insert_separator();
        let at = self.view.text.len();
        if at > 0 && self.view.breaks.last() != Some(&at) {
            self.view.breaks.push(at);
        }
    }
}

impl ProseView {
    /// All of a plain-text file. A blank line ends a paragraph; indentation and
    /// punctuation have no other meaning.
    ///
    /// # Errors
    /// Reports text that can't be mapped to `source`.
    pub fn plain_text(source: &str) -> Result<Self, ProseError> {
        let mut builder = ProseBuilder::new(source);
        let mut start = 0;
        for line in source.split_inclusive('\n') {
            let text = line.trim();
            let indent = line.len() - line.trim_start().len();
            if text.is_empty() {
                builder.insert_block_break();
            } else {
                builder.insert_separator();
                let from = start + indent;
                builder.push(text, from..from + text.len())?;
            }
            start += line.len();
        }
        Ok(builder.finish())
    }

    pub(crate) fn source_text(&self, source: Range<usize>) -> String {
        let mut segments = self.segments.iter().filter(|segment| {
            source.start <= segment.source.start && segment.source.end <= source.end
        });
        let Some(first) = segments.next() else {
            return String::new();
        };
        let end = segments
            .next_back()
            .map_or(first.text.end, |segment| segment.text.end);
        self.text[first.text.start..end].to_owned()
    }

    /// Decoded eligible text. Synthetic separators have no source location.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Text ranges of the adapter's structural blocks, in order. Ranges may
    /// carry separator whitespace at their edges. A view without block breaks
    /// is one block.
    pub fn blocks(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        std::iter::once(0)
            .chain(self.breaks.iter().copied())
            .zip(self.breaks.iter().copied().chain([self.text.len()]))
            .map(|(start, end)| start..end)
            .filter(|range| !range.is_empty())
    }

    /// Map each sentence to its original spans without crossing structural blocks.
    /// Keep mapping failures in order so callers can report incomplete coverage.
    pub fn sentence_blocks(
        &self,
    ) -> impl Iterator<Item = impl Iterator<Item = Result<Occurrence, ProseError>> + '_> + '_ {
        self.blocks().map(move |block| {
            let offset = block.start;
            sentence_ranges(&self.text()[block], offset).map(move |range| self.occurrence(range))
        })
    }

    /// Source regions that may hold prose but are missing from this view, in
    /// source order.
    #[must_use]
    pub fn unread(&self) -> &[UnreadRegion] {
        &self.unread
    }

    /// Cached count of letter/number runs, including combining marks and internal
    /// apostrophes or hyphens. This is not linguistic segmentation for CJK text.
    #[must_use]
    pub fn words(&self) -> usize {
        self.words
    }

    /// Convert a host string range into UTF-8 prose offsets.
    ///
    /// # Errors
    /// Rejects empty, reversed, out-of-bounds, or split-code-point ranges.
    pub fn text_range(
        &self,
        range: Range<usize>,
        unit: TextIndex,
    ) -> Result<Range<usize>, ProseError> {
        let offsets = match unit {
            TextIndex::Utf8 => None,
            TextIndex::Scalar => Some(self.scalar_offsets.get_or_init(|| {
                self.text
                    .char_indices()
                    .map(|(byte, _)| byte)
                    .chain([self.text.len()])
                    .collect()
            })),
            TextIndex::Utf16 => Some(self.utf16_offsets.get_or_init(|| {
                let mut offsets = Vec::new();
                for (byte, ch) in self.text.char_indices() {
                    offsets.push(byte);
                    if ch.len_utf16() == 2 {
                        offsets.push(usize::MAX);
                    }
                }
                offsets.push(self.text.len());
                offsets
            })),
        };
        let offset = |wanted: usize| match offsets {
            Some(offsets) => offsets
                .get(wanted)
                .copied()
                .filter(|byte| *byte != usize::MAX),
            None => self.text.is_char_boundary(wanted).then_some(wanted),
        };
        if range.start >= range.end {
            return Err(ProseError("occurrence must be nonempty".into()));
        }
        let start = offset(range.start).ok_or(ProseError("invalid text index".into()))?;
        let end = offset(range.end).ok_or(ProseError("invalid text index".into()))?;
        Ok(start..end)
    }

    /// Map a decoded UTF-8 range to its supporting source fragments.
    ///
    /// # Errors
    /// Rejects invalid ranges and matches consisting only of synthetic separators.
    pub fn occurrence(&self, range: Range<usize>) -> Result<Occurrence, ProseError> {
        self.occurrence_with_separators(range, |_| {})
    }

    /// Report the index of each span preceded by a synthetic space within the match.
    pub(crate) fn occurrence_with_separators(
        &self,
        range: Range<usize>,
        mut separated: impl FnMut(usize),
    ) -> Result<Occurrence, ProseError> {
        if range.start >= range.end || self.text.get(range.clone()).is_none() {
            return Err(ProseError("invalid prose range".into()));
        }
        let mut spans: Vec<Range<usize>> = Vec::new();
        let first = self
            .segments
            .partition_point(|segment| segment.text.end <= range.start);
        let mut previous_end = range.start;
        for segment in &self.segments[first..] {
            if segment.text.start >= range.end {
                break;
            }
            let span = if segment.literal {
                segment.source.start + range.start.saturating_sub(segment.text.start)
                    ..segment.source.start + range.end.min(segment.text.end) - segment.text.start
            } else {
                segment.source.clone()
            };
            if let Some(previous) = spans
                .last_mut()
                .filter(|previous| previous.start <= span.start && previous.end >= span.start)
            {
                previous.end = previous.end.max(span.end);
            } else {
                if !spans.is_empty() && previous_end < segment.text.start {
                    separated(spans.len());
                }
                spans.push(span);
            }
            previous_end = segment.text.end;
        }
        if spans.is_empty() {
            return Err(ProseError("occurrence has no source text".into()));
        }
        Ok(Occurrence { text: range, spans })
    }

    /// Map an edit's decoded prose range to the single source byte range it
    /// should replace when applying a fix (ADR 0019). Unlike [`Self::occurrence`],
    /// which grounds a finding and widens a partially matched non-literal fragment
    /// to its whole source spelling, this demands a byte-exact target: a
    /// non-literal (entity- or escape-decoded) fragment maps only when the edit
    /// covers it whole, since replacing part of one would overwrite more source
    /// than the decoded range intended. A zero-width range is an insertion point,
    /// mapped through an adjacent literal fragment.
    ///
    /// Returns `None` when no exact, single, contiguous source range exists; the
    /// caller drops the fix and keeps the finding. A returned range is always in
    /// bounds and on source character boundaries.
    #[must_use]
    pub fn edit_target(&self, range: Range<usize>) -> Option<Range<usize>> {
        if range.start > range.end
            || range.end > self.text.len()
            || !self.text.is_char_boundary(range.start)
            || !self.text.is_char_boundary(range.end)
        {
            return None;
        }
        if range.start == range.end {
            return self.map_point(range.start).map(|point| point..point);
        }
        let mut mapped: Option<Range<usize>> = None;
        let first = self
            .segments
            .partition_point(|segment| segment.text.end <= range.start);
        for segment in &self.segments[first..] {
            if segment.text.start >= range.end {
                break;
            }
            let piece = if segment.literal {
                let start = segment.source.start + range.start.saturating_sub(segment.text.start);
                let end =
                    segment.source.start + (range.end.min(segment.text.end) - segment.text.start);
                start..end
            } else {
                // A non-literal fragment has no interior byte mapping, so an edit
                // that covers it only in part has no exact target.
                if range.start > segment.text.start || range.end < segment.text.end {
                    return None;
                }
                segment.source.clone()
            };
            match &mut mapped {
                None => mapped = Some(piece),
                Some(current) if current.end == piece.start => current.end = piece.end,
                // A source gap (intervening markup) means the edit is not one
                // contiguous range.
                Some(_) => return None,
            }
        }
        mapped
    }

    /// Map a zero-width prose point to the source offset an insertion there should
    /// target, when the point lies on a literal fragment. Returns `None` for a
    /// point strictly inside a non-literal fragment or in a synthetic separator
    /// with no literal neighbor, since no byte-exact source point exists. A point
    /// on a fragment boundary binds to the following literal fragment's start,
    /// falling back to the preceding literal fragment's end.
    fn map_point(&self, point: usize) -> Option<usize> {
        let mut preceding = None;
        for segment in &self.segments {
            if segment.text.start > point {
                break;
            }
            if !segment.literal {
                if segment.text.start < point && point < segment.text.end {
                    return None;
                }
                continue;
            }
            if point < segment.text.end {
                return Some(segment.source.start + (point - segment.text.start));
            }
            // A literal fragment ending exactly at the point is the answer only if
            // no later fragment starts there; the loop returns eagerly above once a
            // following literal does, so this is consulted only as the fallback.
            if point == segment.text.end {
                preceding = Some(segment.source.end);
            }
        }
        preceding
    }

    /// Find non-overlapping literal matches in decoded prose.
    ///
    /// # Errors
    /// Rejects an empty pattern. Matches with no source evidence are omitted.
    pub fn find(&self, pattern: &str) -> Result<Vec<Occurrence>, ProseError> {
        if pattern.is_empty() {
            return Err(ProseError("pattern must be nonempty".into()));
        }
        Ok(self
            .text
            .match_indices(pattern)
            .filter_map(|(start, value)| self.occurrence(start..start + value.len()).ok())
            .collect())
    }

    /// Evaluate custom matches against this view's word count.
    /// Duplicate ranges count once; distinct overlapping matches count separately.
    ///
    /// # Errors
    /// Rejects invalid occurrence ranges.
    pub fn frequency(
        &self,
        ranges: impl IntoIterator<Item = Range<usize>>,
        policy: FrequencyPolicy,
    ) -> Result<FrequencyResult, ProseError> {
        let mut ranges: Vec<_> = ranges.into_iter().collect();
        ranges.sort_unstable_by_key(|range| (range.start, range.end));
        ranges.dedup();
        let occurrences = ranges
            .into_iter()
            .map(|range| self.occurrence(range))
            .collect::<Result<Vec<_>, _>>()?;
        #[allow(clippy::cast_precision_loss)]
        // Counts are bounded by addressable text; rates are approximate f64 values.
        let rate = if self.words == 0 {
            0.0
        } else {
            let count = occurrences.len() as f64;
            let words = self.words as f64;
            let scaled = count * policy.per;
            if scaled.is_finite() {
                scaled / words
            } else {
                // Avoid intermediate overflow when the normalized rate is finite.
                count / words * policy.per
            }
        };
        Ok(FrequencyResult {
            exceeded: self.words > 0 && rate > policy.maximum,
            rate,
            words: self.words,
            policy,
            occurrences,
        })
    }
}

/// A strict maximum per a positive number of words. Equality passes.
#[derive(Clone, Copy, Debug)]
pub struct FrequencyPolicy {
    per: f64,
    maximum: f64,
}
impl FrequencyPolicy {
    /// Validate the normalization scale and maximum.
    ///
    /// # Errors
    /// Rejects non-finite values, nonpositive scales, and negative maxima.
    pub fn new(per: f64, maximum: f64) -> Result<Self, ProseError> {
        if !per.is_finite() || per <= 0.0 || !maximum.is_finite() || maximum < 0.0 {
            return Err(ProseError(
                "scale must be finite and positive; maximum must be finite and non-negative".into(),
            ));
        }
        Ok(Self { per, maximum })
    }
    /// Number of words used to normalize the rate.
    #[must_use]
    pub fn per(self) -> f64 {
        self.per
    }
    /// Maximum allowed normalized rate.
    #[must_use]
    pub fn maximum(self) -> f64 {
        self.maximum
    }
}

/// Aggregate evidence. Empty word denominators produce rate zero and do not fail.
#[derive(Clone, Debug)]
pub struct FrequencyResult {
    /// Source-backed matches, sorted and deduplicated by prose range.
    pub occurrences: Vec<Occurrence>,
    /// Eligible word count.
    pub words: usize,
    /// Unrounded normalized rate.
    pub rate: f64,
    /// Applied policy.
    pub policy: FrequencyPolicy,
    /// Whether the rate strictly exceeds the maximum.
    pub exceeded: bool,
}
