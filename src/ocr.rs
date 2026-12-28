//! Swappable OCR backends. Extraction I/O stays outside artifact parsing.
use crate::artifacts::image::Document;
use crate::cancellation::Cancellation;
use std::{path::PathBuf, time::Duration};

/// Host-selected OCR engine. Rules consume its validated image document.
/// Implementations must map coordinates back to the decoded input raster.
pub trait OcrBackend {
    /// Recognize image bytes using the requested language and return a transcript.
    ///
    /// # Errors
    /// Reports unsupported inputs, extraction failures, and invalid OCR evidence.
    fn recognize(&self, image: &[u8], language: &str) -> Result<Document, String>;
}

/// Local Tesseract executable, using TSV output.
#[derive(Clone, Debug)]
pub struct Tesseract {
    executable: PathBuf,
    timeout: Duration,
    cancel: Option<Cancellation>,
}
impl Tesseract {
    /// Set the deadline for process completion and all pipe I/O.
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Observe `cancel` so a superseding edit kills the Tesseract subprocess
    /// mid-extraction instead of waiting out its deadline. See [ADR 0011].
    ///
    /// [ADR 0011]: ../docs/decisions/0011-resident-core-cancellation.md
    #[must_use]
    pub fn with_cancellation(mut self, cancel: Cancellation) -> Self {
        self.cancel = Some(cancel);
        self
    }

    /// Select an executable path, or a name resolved through PATH.
    #[must_use]
    pub fn new(executable: impl Into<PathBuf>) -> Self {
        Self {
            executable: executable.into(),
            timeout: Duration::from_secs(60),
            cancel: None,
        }
    }
}
impl Default for Tesseract {
    fn default() -> Self {
        Self::new("tesseract")
    }
}
impl OcrBackend for Tesseract {
    fn recognize(&self, image: &[u8], language: &str) -> Result<Document, String> {
        validate_image(image)?;
        let tsv = crate::adapter_process::run(
            &self.executable,
            &["stdin", "stdout", "-l", language, "tsv"],
            Some(image),
            "Tesseract",
            self.timeout,
            self.cancel.as_ref(),
        )?;
        Document::from_tesseract_tsv(&tsv)?
            .with_snapshot(image, &format!("Tesseract: {}", self.executable.display()))
    }
}

/// External OCR adapter. Receives image bytes on stdin and `--language LANGUAGE`.
/// Write [`crate::artifacts::image::Recognition`] with optional cache metadata to stdout and diagnostics to stderr.
#[derive(Clone, Debug)]
pub struct CommandBackend {
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) step: Option<crate::view_cache::CommandStep>,
    executable: PathBuf,
    timeout: Duration,
    cancel: Option<Cancellation>,
}
impl CommandBackend {
    /// Set the deadline for process completion and all pipe I/O.
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Observe `cancel` so a superseding edit kills a running OCR command
    /// subprocess, so a superseded cycle bills no paid extraction. See [ADR 0011].
    ///
    /// [ADR 0011]: ../docs/decisions/0011-resident-core-cancellation.md
    #[must_use]
    pub fn with_cancellation(mut self, cancel: Cancellation) -> Self {
        self.cancel = Some(cancel);
        self
    }

    /// Select an executable directly, without shell evaluation.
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
}
impl OcrBackend for CommandBackend {
    fn recognize(&self, image: &[u8], language: &str) -> Result<Document, String> {
        validate_image(image)?;
        let args = ["--language", language];
        let run = || {
            crate::adapter_process::run(
                &self.executable,
                &args,
                Some(image),
                "OCR command",
                self.timeout,
                self.cancel.as_ref(),
            )
        };
        crate::extractors::capture_stdin(
            #[cfg(not(target_arch = "wasm32"))]
            self.step.as_ref(),
            &args,
            image,
            "OCR",
            run,
            |recognition| {
                Document::from_recognition(recognition)?.with_snapshot(
                    image,
                    &format!("OCR command: {}", self.executable.display()),
                )
            },
            |_| true,
        )
    }
}

pub(crate) fn validate_image(bytes: &[u8]) -> Result<(), String> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") || bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Ok(())
    } else {
        Err("image input must be PNG or JPEG".into())
    }
}
