//! Host-selected extraction of image candidates from binary documents.
//!
//! Backends identify their coverage. An empty embedded-image inventory says
//! nothing about vector drawings or native Office charts.
use crate::{artifacts::evidence::Snapshot, cancellation::Cancellation};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use std::{io::Cursor, path::PathBuf, time::Duration};

#[cfg(not(target_arch = "wasm32"))]
mod docx;
#[cfg(not(target_arch = "wasm32"))]
pub use docx::Docx;
#[cfg(not(target_arch = "wasm32"))]
mod poppler;
#[cfg(not(target_arch = "wasm32"))]
pub use poppler::Poppler;
#[cfg(not(target_arch = "wasm32"))]
mod pages;
#[cfg(not(target_arch = "wasm32"))]
pub use pages::PdfPages;

/// Supported binary container formats.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    /// Portable Document Format.
    Pdf,
    /// Office Open XML word-processing package.
    Docx,
}

/// Scope of the extraction, independent of successful lint findings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Coverage {
    /// Stored pictures only; excludes vector drawings and native Office charts.
    EmbeddedImages,
    /// Regions identified in rendered pages; detector coverage may be incomplete.
    RenderedFigures,
    /// Complete rendered PDF pages; no localized defect geometry is inferred.
    RenderedPages,
}

/// Original location, without fabricated text offsets or page rectangles.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Location {
    /// One image occurrence in a PDF page inventory.
    Pdf {
        /// One-based page number.
        page: u32,
        /// Zero-based image number in the extractor's inventory.
        image: u32,
    },
    /// A complete rendered PDF page.
    PdfPage {
        /// One-based original page number.
        page: u32,
    },
    /// An image reference in a DOCX XML part.
    Docx {
        /// Package-relative XML part containing the reference.
        part: String,
        /// Relationship identifier within that part.
        relationship: String,
        /// One-based image occurrence within that part.
        occurrence: u32,
    },
}
impl std::fmt::Display for Location {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PdfPage { page } => write!(f, "page {page}"),
            Self::Pdf { page, image } => write!(f, "page {page}, image {image}"),
            Self::Docx {
                part,
                relationship,
                occurrence,
            } => {
                write!(
                    f,
                    "{part}, relationship {relationship}, occurrence {occurrence}"
                )
            }
        }
    }
}

/// A normalized candidate with its location in the parent document.
#[derive(Clone, Debug)]
#[cfg_attr(
    not(target_arch = "wasm32"),
    derive(serde::Serialize, serde::Deserialize)
)]
pub struct Candidate {
    /// Decoded and re-encoded PNG pixels, suitable for the vision classifier.
    pub png: Vec<u8>,
    /// Location in the original document.
    pub location: Location,
}

/// Completed candidates and failures from a single extraction.
#[derive(Debug)]
#[cfg_attr(
    not(target_arch = "wasm32"),
    derive(serde::Serialize, serde::Deserialize)
)]
pub struct Extraction {
    /// Identity of the original document bytes.
    pub parent: Snapshot,
    /// Backend and method used for this result.
    pub method: String,
    /// What this method attempts to extract.
    pub coverage: Coverage,
    /// Successfully extracted image occurrences, in source order.
    pub images: Vec<Candidate>,
    /// Failed targets or incomplete extraction. Never a successful empty result.
    pub errors: Vec<String>,
}
impl Extraction {
    pub(super) fn empty(bytes: &[u8], method: &str) -> Self {
        Self {
            parent: Snapshot::new(bytes),
            method: method.into(),
            coverage: Coverage::EmbeddedImages,
            images: Vec::new(),
            errors: Vec::new(),
        }
    }

    pub(super) fn push(&mut self, bytes: &[u8], location: Location) {
        match normalize(bytes) {
            Ok(png) => self.images.push(Candidate { png, location }),
            Err(error) => self.errors.push(format!("{location}: {error}")),
        }
    }
}

/// Swappable extraction capability. Hosts select and authorize a backend.
/// Implementations may be local or remote; no automatic remote fallback exists.
pub trait ImageExtractor {
    /// Extract candidates while preserving independent failures.
    ///
    /// # Errors
    /// Returns an error when the container cannot be opened or the backend
    /// cannot run. Individual failed images belong in [`Extraction::errors`].
    fn extract(&self, bytes: &[u8], format: Format) -> Result<Extraction, String>;
}

const MAX_IMAGE_BYTES: usize = 64 * 1024 * 1024;
const MAX_PIXELS: u64 = 16 * 1024 * 1024;

fn normalize(bytes: &[u8]) -> Result<Vec<u8>, String> {
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err("image exceeds 64 MiB limit".into());
    }
    let format =
        image::guess_format(bytes).map_err(|error| format!("unsupported image: {error}"))?;
    if !matches!(format, image::ImageFormat::Png | image::ImageFormat::Jpeg) {
        return Err(format!(
            "unsupported embedded image encoding: {format:?}; expected PNG or JPEG"
        ));
    }
    let reader = image::ImageReader::with_format(Cursor::new(bytes), format);
    let (width, height) = reader
        .into_dimensions()
        .map_err(|error| error.to_string())?;
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err("image exceeds 16 megapixel limit".into());
    }
    let pixels =
        image::load_from_memory_with_format(bytes, format).map_err(|error| error.to_string())?;
    let mut png = Cursor::new(Vec::new());
    pixels
        .write_to(&mut png, image::ImageFormat::Png)
        .map_err(|error| error.to_string())?;
    Ok(png.into_inner())
}

/// Executable adapter. Document bytes arrive on stdin with `--format pdf|docx`;
/// stdout must be a version-1 JSON [`CommandOutput`]. Diagnostics use stderr.
#[derive(Clone, Debug)]
pub struct CommandBackend {
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) step: Option<crate::view_cache::CommandStep>,
    executable: PathBuf,
    timeout: Duration,
    cancel: Option<Cancellation>,
}
impl CommandBackend {
    /// Select an executable directly, without a shell.
    #[must_use]
    pub fn new(executable: impl Into<PathBuf>) -> Self {
        Self {
            #[cfg(not(target_arch = "wasm32"))]
            step: None,
            executable: executable.into(),
            timeout: Duration::from_secs(60),
            cancel: None,
        }
    }
    /// Set the process deadline including pipe transfer.
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
    /// Cancel subprocess work when a watch cycle is superseded.
    #[must_use]
    pub fn with_cancellation(mut self, cancel: Cancellation) -> Self {
        self.cancel = Some(cancel);
        self
    }
}

/// Versioned command interchange; all fields are required, even empty arrays.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandOutput {
    /// Must equal 1.
    pub version: u32,
    /// Nonempty extraction backend/method description.
    pub method: String,
    /// Declared scope of extraction.
    pub coverage: Coverage,
    /// Image occurrences. PNG or JPEG payloads are normalized by the host.
    pub images: Vec<CommandImage>,
    /// Individual extraction errors; successful images remain usable.
    pub errors: Vec<String>,
}
/// A command-provided image occurrence.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandImage {
    /// Standard base64-encoded PNG or JPEG bytes.
    pub data_base64: String,
    /// Original document location.
    pub location: Location,
}
impl ImageExtractor for CommandBackend {
    fn extract(&self, bytes: &[u8], format: Format) -> Result<Extraction, String> {
        let name = match format {
            Format::Pdf => "pdf",
            Format::Docx => "docx",
        };
        let args = ["--format", name];
        let run = || {
            crate::adapter_process::run(
                &self.executable,
                &args,
                Some(bytes),
                "image extraction command",
                self.timeout,
                self.cancel.as_ref(),
            )
        };
        crate::extractors::capture_stdin(
            #[cfg(not(target_arch = "wasm32"))]
            self.step.as_ref(),
            &args,
            bytes,
            "image extraction",
            run,
            |output: CommandOutput| output.validate(bytes, format),
            |result| result.errors.is_empty(),
        )
    }
}

impl CommandOutput {
    fn validate(self, bytes: &[u8], format: Format) -> Result<Extraction, String> {
        let output = self;
        if output.version != 1 || output.method.trim().is_empty() {
            return Err("image extraction requires version 1 and a nonempty method".into());
        }
        let mut result = Extraction::empty(bytes, &output.method);
        result.coverage = output.coverage;
        result.errors = output.errors;
        for candidate in output.images {
            let valid = match (&candidate.location, format) {
                (Location::Pdf { page, .. } | Location::PdfPage { page }, Format::Pdf) => *page > 0,
                (
                    Location::Docx {
                        part,
                        relationship,
                        occurrence,
                    },
                    Format::Docx,
                ) => !part.trim().is_empty() && !relationship.trim().is_empty() && *occurrence > 0,
                _ => false,
            };
            if !valid {
                result
                    .errors
                    .push("invalid image location for input format".into());
                continue;
            }
            match base64::engine::general_purpose::STANDARD.decode(&candidate.data_base64) {
                Ok(bytes) => result.push(&bytes, candidate.location),
                Err(error) => result.errors.push(format!(
                    "{}: invalid image base64: {error}",
                    candidate.location
                )),
            }
        }
        Ok(result)
    }
}
