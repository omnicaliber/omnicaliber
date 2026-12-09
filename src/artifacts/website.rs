//! Captured website image occurrences. Hosts resolve and verify pixel artifacts.
use super::{evidence, text::TextSource};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
/// Captured local context, not an inferred purpose or complete accessibility tree.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Context {
    /// Captured document title.
    pub page_title: String,
    /// First main heading, if present.
    pub heading: String,
    /// Figure text, or parent text when there is no figure.
    pub nearby_text: String,
    /// Containing link destination, if present.
    pub link: Option<String>,
}

/// One occurrence in the capture inventory, including omissions and failures.
#[derive(Deserialize)]
pub struct Record {
    /// Main-document image index at capture time.
    pub index: usize,
    /// Capture state: ready, omitted, or inconclusive.
    pub status: String,
    /// Captured alternative, absent when the attribute was missing.
    pub alt: Option<String>,
    /// Local page context, absent if capture failed before observation.
    pub context: Option<Context>,
    /// Relative PNG artifact locator.
    pub image: Option<String>,
    /// Why capture omitted or could not complete this occurrence.
    pub reason: Option<String>,
}
#[derive(Deserialize)]
struct Capture {
    version: u32,
    records: Vec<Record>,
    errors: Vec<String>,
}

/// Source JSON and host-verified pixel inputs, with failures retained per target.
pub struct Document {
    source: String,
    records: Vec<Record>,
    images: BTreeMap<String, Result<Vec<u8>, String>>,
    errors: Vec<String>,
}
impl Document {
    /// Parse captured occurrence metadata and attach host-resolved pixel inputs.
    /// Paths are logical locators; this function performs no I/O.
    ///
    /// # Errors
    /// Rejects malformed or unsupported capture metadata.
    pub fn parse(
        source: String,
        images: BTreeMap<String, Result<Vec<u8>, String>>,
        errors: Vec<String>,
    ) -> Result<Self, String> {
        let capture: Capture = serde_json::from_str(&source).map_err(|error| error.to_string())?;
        if capture.version != 1 {
            return Err("unsupported website capture version".into());
        }
        Ok(Self {
            source,
            records: capture.records,
            images,
            errors: capture.errors.into_iter().chain(errors).collect(),
        })
    }
    /// Every captured or attempted occurrence in document order.
    #[must_use]
    pub fn records(&self) -> &[Record] {
        &self.records
    }
    /// Pixel bytes supplied by the host, or the original resolution failure.
    /// # Errors
    /// Missing and failed inputs are errors, not empty images.
    pub fn pixels(&self, path: &str) -> Result<&[u8], String> {
        self.images
            .get(path)
            .ok_or_else(|| format!("missing captured image: {path}"))?
            .as_ref()
            .map(Vec::as_slice)
            .map_err(Clone::clone)
    }
    /// Capture-wide errors, independent of successful image occurrences.
    #[must_use]
    pub fn errors(&self) -> &[String] {
        &self.errors
    }
}
impl TextSource for Document {
    fn source(&self) -> &str {
        &self.source
    }
    fn resolve_evidence(&self, span: std::ops::Range<usize>) -> Result<evidence::Evidence, String> {
        evidence::source(&self.source, span)
    }
}
