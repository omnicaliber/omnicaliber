//! Native PDF text with Poppler word geometry; hidden text remains included.
use crate::artifacts::{
    evidence::{Evidence, Location, Precision, Representation, RepresentationKind, Snapshot},
    prose::{ProseBuilder, ProseView},
    text::{ProseArtifact, SourceComment, TextSource},
};
use std::ops::Range;

/// A decoded word in the rotated media-box frame used by Poppler.
#[derive(Debug)]
pub struct Word {
    /// UTF-8 offsets in the derived transcript.
    pub span: Range<usize>,
    /// One-based original PDF page.
    pub page: usize,
    /// Left, top, right, bottom in points, with a top-left origin.
    pub bounds: [f64; 4],
    /// Page width and height in the same frame.
    pub page_size: [f64; 2],
}

/// Immutable native transcript. It does not establish text visibility.
#[derive(Debug)]
pub struct Document {
    transcript: String,
    words: Vec<Word>,
    representation: Representation,
}

/// Parsed text and explicit coverage failures. Usable pages remain reportable.
#[derive(Debug)]
pub struct Extraction {
    /// Transcript of successfully parsed pages.
    pub document: Document,
    /// Pages without usable native text or malformed extraction output.
    pub errors: Vec<String>,
}

impl Document {
    /// Parse Poppler's bbox-layout XHTML and bind it to captured PDF bytes.
    /// `page_rotations` contains clockwise degrees from the original PDF inventory.
    ///
    /// # Errors
    /// Rejects malformed XML and missing or mismatched page inventories.
    pub fn from_bbox(
        bytes: &[u8],
        xhtml: &str,
        page_rotations: &[u16],
    ) -> Result<Extraction, String> {
        let tree = roxmltree::Document::parse_with_options(
            xhtml,
            roxmltree::ParsingOptions {
                allow_dtd: true,
                ..Default::default()
            },
        )
        .map_err(|e| format!("invalid pdftotext bbox XML: {e}"))?;
        let pages: Vec<_> = tree
            .descendants()
            .filter(|n| n.has_tag_name("page"))
            .collect();
        let page_count = page_rotations.len();
        if page_count == 0 || pages.len() != page_count {
            return Err(format!(
                "pdftotext page inventory mismatch: expected {page_count}, got {}",
                pages.len()
            ));
        }
        if page_rotations
            .iter()
            .any(|r| !matches!(r, 0 | 90 | 180 | 270))
        {
            return Err("invalid original PDF page rotation".into());
        }
        let mut transcript = String::new();
        let mut words = Vec::new();
        let mut errors = Vec::new();
        for (index, page) in pages.into_iter().enumerate() {
            let number = index + 1;
            match parse_page(page, number, page_rotations[index]) {
                Ok((text, mut page_words)) => {
                    if !transcript.is_empty() {
                        transcript.push_str("\n\n");
                    }
                    let offset = transcript.len();
                    for word in &mut page_words {
                        word.span.start += offset;
                        word.span.end += offset;
                    }
                    transcript.push_str(&text);
                    words.extend(page_words);
                }
                Err(error) => errors.push(format!("PDF page {number}: {error}")),
            }
        }
        let representation = Representation::new(
            Snapshot::new(bytes),
            &transcript,
            RepresentationKind::PdfText,
            "Poppler pdftotext -bbox-layout -enc UTF-8; native text including hidden content; rotated media-box points, top-left origin",
        );
        Ok(Extraction {
            document: Self {
                transcript,
                words,
                representation,
            },
            errors,
        })
    }

    /// Extracted words in Poppler reading order.
    #[must_use]
    pub fn words(&self) -> &[Word] {
        &self.words
    }
}

fn number(node: roxmltree::Node<'_, '_>, key: &str) -> Result<f64, String> {
    node.attribute(key)
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|v| v.is_finite())
        .ok_or_else(|| format!("missing or invalid {key} coordinate"))
}

fn parse_page(
    page: roxmltree::Node<'_, '_>,
    page_number: usize,
    rotation: u16,
) -> Result<(String, Vec<Word>), String> {
    let mut size = [number(page, "width")?, number(page, "height")?];
    // Poppler rotates word boxes but leaves the XHTML page dimensions unrotated.
    if matches!(rotation, 90 | 270) {
        size.swap(0, 1);
    }
    if size.iter().any(|v| *v <= 0.0) {
        return Err("invalid page dimensions".into());
    }
    let mut text = String::new();
    let mut words = Vec::new();
    let mut previous_line = None;
    let mut previous_block = None;
    for word in page.descendants().filter(|n| n.has_tag_name("word")) {
        let line = word
            .parent()
            .filter(|n| n.has_tag_name("line"))
            .ok_or("word has no line")?;
        let block = line
            .parent()
            .filter(|n| n.has_tag_name("block"))
            .ok_or("line has no block")?;
        let value = word
            .text()
            .filter(|s| !s.trim().is_empty())
            .ok_or("empty native word")?;
        if value.contains('\u{fffd}') || word.children().any(|n| n.is_element()) {
            return Err("unusable native character mapping; OCR may be needed".into());
        }
        let bounds = [
            number(word, "xMin")?,
            number(word, "yMin")?,
            number(word, "xMax")?,
            number(word, "yMax")?,
        ];
        if bounds[0] >= bounds[2] || bounds[1] >= bounds[3] {
            return Err("invalid word rectangle".into());
        }
        if !text.is_empty() {
            text.push_str(if previous_block != Some(block.id()) {
                "\n\n"
            } else if previous_line != Some(line.id()) {
                "\n"
            } else {
                " "
            });
        }
        previous_line = Some(line.id());
        previous_block = Some(block.id());
        let start = text.len();
        text.push_str(value);
        words.push(Word {
            span: start..text.len(),
            page: page_number,
            bounds,
            page_size: size,
        });
    }
    if words.is_empty() {
        return Err("no usable native text; blank, scanned, or outlined page requires separate review; OCR was not performed".into());
    }
    Ok((text, words))
}

impl TextSource for Document {
    fn original_snapshot(&self) -> Result<crate::artifacts::evidence::Snapshot, String> {
        Ok(self.representation.original().clone())
    }

    fn source(&self) -> &str {
        &self.transcript
    }
    fn resolve_evidence(&self, span: Range<usize>) -> Result<Evidence, String> {
        let first = self
            .words
            .partition_point(|word| word.span.end <= span.start);
        let locations = self.words[first..]
            .iter()
            .take_while(|word| word.span.start < span.end)
            .map(|word| Location::PdfText {
                page: word.page,
                bounds: word.bounds,
                page_size: word.page_size,
            })
            .collect();
        Evidence::new(
            self.representation.clone(),
            &self.transcript,
            span,
            Precision::Coarse,
            locations,
        )
    }
}
impl ProseArtifact for Document {
    fn prose(&self) -> ProseView {
        let mut builder = ProseBuilder::new(&self.transcript);
        // The transcript itself preserves block separators. It is derived text,
        // so the default replacement policy deliberately offers no binary edits.
        if !self.transcript.is_empty() {
            builder
                .push(&self.transcript, 0..self.transcript.len())
                .unwrap_or_else(|error| panic!("invalid PDF transcript invariant: {error}"));
        }
        builder.finish()
    }
    fn comments(&self) -> Vec<SourceComment> {
        Vec::new()
    }
}
