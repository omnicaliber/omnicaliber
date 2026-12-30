//! OCR transcripts with word-level evidence in image pixels.
use super::{
    prose::{ProseBuilder, ProseView},
    text::{ProseArtifact, SourceComment, TextSource},
};
use std::ops::Range;

/// Rectangle in pixels from the top-left of the decoded image, before rotation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct BoundingBox {
    /// Left edge.
    pub x: u32,
    /// Top edge.
    pub y: u32,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

/// One OCR word and its evidence. Confidence is an engine score, not probability.
#[derive(Clone, Debug)]
#[cfg_attr(
    not(target_arch = "wasm32"),
    derive(serde::Serialize, serde::Deserialize)
)]
pub struct Word {
    /// UTF-8 byte range in the OCR transcript, never in the binary image.
    pub span: Range<usize>,
    /// Word rectangle in the original raster coordinates.
    pub bounds: BoundingBox,
    /// Engine score normalized to 0 through 100, or absent when unavailable.
    pub confidence: Option<f64>,
}

/// Engine-independent recognized word, before transcript offsets are assigned.
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct RecognizedWord {
    /// Recognized text, preserved verbatim.
    pub text: String,
    /// Rectangle in decoded image pixels; backends undo preprocessing transforms.
    pub bounds: BoundingBox,
    /// Engine score normalized to 0 through 100, not a calibrated probability.
    /// Missing scores remain absent rather than implying certainty.
    pub confidence: Option<f64>,
    /// Reading-order line identifier. A change inserts a transcript newline.
    pub line: u64,
}

/// Engine-independent OCR response in reading order.
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Recognition {
    /// Decoded image width in pixels.
    pub width: u32,
    /// Decoded image height in pixels.
    pub height: u32,
    /// Words in reading order, including low-confidence words.
    pub words: Vec<RecognizedWord>,
}

/// Immutable OCR transcript. Hosts retain the image and run the OCR engine.
#[derive(Debug)]
#[cfg_attr(
    not(target_arch = "wasm32"),
    derive(serde::Serialize, serde::Deserialize)
)]
pub struct Document {
    #[cfg_attr(not(target_arch = "wasm32"), serde(skip))]
    representation: std::sync::OnceLock<super::evidence::Representation>,
    original: Option<(super::evidence::Snapshot, String)>,
    transcript: String,
    words: Vec<Word>,
    width: u32,
    height: u32,
}

impl Document {
    /// Build a transcript from any OCR backend's normalized response.
    ///
    /// # Errors
    /// Rejects zero dimensions, blank words, invalid scores and out-of-image boxes.
    pub fn from_recognition(recognition: Recognition) -> Result<Self, String> {
        if recognition.width == 0 || recognition.height == 0 {
            return Err("OCR requires nonempty image dimensions".into());
        }
        let mut document = Self {
            original: None,
            representation: std::sync::OnceLock::new(),
            transcript: String::new(),
            words: Vec::new(),
            width: recognition.width,
            height: recognition.height,
        };
        let mut previous_line = None;
        for word in recognition.words {
            let bounds = word.bounds;
            if word.text.trim().is_empty()
                || word
                    .confidence
                    .is_some_and(|score| !score.is_finite() || !(0.0..=100.0).contains(&score))
                || bounds.width == 0
                || bounds.height == 0
                || bounds
                    .x
                    .checked_add(bounds.width)
                    .is_none_or(|right| right > document.width)
                || bounds
                    .y
                    .checked_add(bounds.height)
                    .is_none_or(|bottom| bottom > document.height)
            {
                return Err("invalid OCR word text, box, or confidence".into());
            }
            if let Some(previous) = previous_line {
                document
                    .transcript
                    .push(if previous == word.line { ' ' } else { '\n' });
            }
            previous_line = Some(word.line);
            let start = document.transcript.len();
            document.transcript.push_str(&word.text);
            document.words.push(Word {
                span: start..document.transcript.len(),
                bounds,
                confidence: word.confidence,
            });
        }
        Ok(document)
    }

    /// Parse single-page Tesseract TSV, retaining engine reading order.
    ///
    /// # Errors
    /// Rejects malformed rows, multiple pages, invalid confidence and boxes
    /// outside the page. A valid page with no recognized words is accepted.
    pub fn from_tesseract_tsv(tsv: &str) -> Result<Self, String> {
        let mut rows = tsv.lines();
        if rows.next()
            != Some(
                "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext",
            )
        {
            return Err("invalid Tesseract TSV header".into());
        }
        let mut recognition = Recognition {
            width: 0,
            height: 0,
            words: Vec::new(),
        };
        let mut previous_line = None;
        let mut line_id = 0;
        for row in rows {
            let fields: Vec<_> = row.splitn(12, '\t').collect();
            if fields.len() != 12 {
                return Err("invalid Tesseract TSV row".into());
            }
            let numbers = fields[..10]
                .iter()
                .map(|value| {
                    value
                        .parse::<u32>()
                        .map_err(|_| "invalid OCR coordinate or hierarchy".to_owned())
                })
                .collect::<Result<Vec<_>, _>>()?;
            let confidence = fields[10]
                .parse::<f64>()
                .map_err(|_| "invalid OCR confidence")?;
            if !(1..=5).contains(&numbers[0]) || numbers[1] != 1 || !confidence.is_finite() {
                return Err("invalid OCR level, page, or confidence".into());
            }
            if numbers[0] == 1 {
                if recognition.width != 0
                    || numbers[6] != 0
                    || numbers[7] != 0
                    || numbers[8] == 0
                    || numbers[9] == 0
                {
                    return Err("OCR requires one nonempty image page".into());
                }
                recognition.width = numbers[8];
                recognition.height = numbers[9];
            }
            if recognition.width == 0 {
                return Err("OCR page must precede words".into());
            }
            if numbers[0] != 5 || fields[11].trim().is_empty() {
                continue;
            }
            let bounds = BoundingBox {
                x: numbers[6],
                y: numbers[7],
                width: numbers[8],
                height: numbers[9],
            };
            let line = (numbers[2], numbers[3], numbers[4]);
            if previous_line.is_some_and(|previous| previous != line) {
                line_id += 1;
            }
            previous_line = Some(line);
            recognition.words.push(RecognizedWord {
                text: fields[11].into(),
                bounds,
                confidence: Some(confidence),
                line: line_id,
            });
        }
        if recognition.width == 0 {
            return Err("missing OCR page".into());
        }
        Self::from_recognition(recognition)
    }

    pub(crate) fn bind_input(self, bytes: &[u8]) -> Result<Self, String> {
        let provider = self
            .original
            .as_ref()
            .map_or("custom OCR backend", |(_, provider)| provider)
            .to_owned();
        self.with_snapshot(bytes, &provider)
    }

    /// Attach the exact bytes supplied to OCR and its provider description.
    ///
    /// # Errors
    /// Rejects a blank provider or rebinding to different bytes/provider.
    pub fn with_snapshot(mut self, bytes: &[u8], provider: &str) -> Result<Self, String> {
        let original = (super::evidence::Snapshot::new(bytes), provider.to_owned());
        if provider.trim().is_empty() || self.original.as_ref().is_some_and(|old| old != &original)
        {
            return Err("invalid OCR snapshot binding".into());
        }
        self.original = Some(original);
        Ok(self)
    }

    /// Raster dimensions reported by the OCR engine.
    #[must_use]
    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// All recognized words in engine reading order.
    #[must_use]
    pub fn words(&self) -> &[Word] {
        &self.words
    }

    /// Map a transcript span to intersecting word boxes; separators have no box.
    #[must_use]
    pub fn evidence(&self, span: Range<usize>) -> Vec<&Word> {
        if span.start >= span.end || self.transcript.get(span.clone()).is_none() {
            return Vec::new();
        }
        self.words
            .iter()
            .filter(|word| word.span.start < span.end && span.start < word.span.end)
            .collect()
    }
}
impl TextSource for Document {
    fn original_snapshot(&self) -> Result<crate::artifacts::evidence::Snapshot, String> {
        self.original
            .as_ref()
            .map(|(snapshot, _)| snapshot.clone())
            .ok_or_else(|| "OCR transcript has no original snapshot".into())
    }

    fn resolve_evidence(&self, span: Range<usize>) -> Result<super::evidence::Evidence, String> {
        use super::evidence::{Evidence, Location, Precision, Representation, RepresentationKind};
        let (snapshot, provider) = self
            .original
            .as_ref()
            .ok_or("OCR transcript has no original snapshot; use with_snapshot")?;
        let locations = self
            .evidence(span.clone())
            .iter()
            .map(|word| Location::Pixels {
                bounds: word.bounds,
                confidence: word.confidence,
            })
            .collect();
        Evidence::new(
            self.representation
                .get_or_init(|| {
                    Representation::new(
                        snapshot.clone(),
                        &self.transcript,
                        RepresentationKind::OcrTranscript,
                        provider,
                    )
                })
                .clone(),
            &self.transcript,
            span,
            Precision::Coarse,
            locations,
        )
    }

    fn source(&self) -> &str {
        &self.transcript
    }
}
impl ProseArtifact for Document {
    fn prose(&self) -> ProseView {
        let mut builder = ProseBuilder::new(&self.transcript);
        for word in &self.words {
            builder.insert_separator();
            builder
                .push(&self.transcript[word.span.clone()], word.span.clone())
                .unwrap_or_else(|error| panic!("invalid OCR transcript invariant: {error}"));
        }
        builder.finish()
    }
    fn comments(&self) -> Vec<SourceComment> {
        Vec::new()
    }
}

/// WCAG contrast ratio for two opaque sRGB colors, from 1 to 21.
/// Callers must establish foreground/background colors and applicable thresholds.
#[must_use]
pub fn contrast_ratio(first: [u8; 3], second: [u8; 3]) -> f64 {
    fn luminance(color: [u8; 3]) -> f64 {
        let linear = color.map(|channel| {
            let value = f64::from(channel) / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2]
    }
    let first = luminance(first);
    let second = luminance(second);
    (first.max(second) + 0.05) / (first.min(second) + 0.05)
}
