//! Bounded local extraction of PDF native text using installed Poppler.
use crate::{
    artifacts::pdf::text::{Document, Extraction},
    cancellation::Cancellation,
};
use std::{ffi::OsStr, path::PathBuf, time::Duration};

/// Host-selected native text backend. No OCR or remote fallback is performed.
#[derive(Clone, Debug)]
pub struct Poppler {
    executable: PathBuf,
    timeout: Duration,
    cancel: Option<Cancellation>,
    output_limit: Option<u64>,
}
impl Default for Poppler {
    fn default() -> Self {
        Self::new("pdftotext")
    }
}
impl Poppler {
    /// Select the executable without a shell.
    #[must_use]
    pub fn new(executable: impl Into<PathBuf>) -> Self {
        Self {
            executable: executable.into(),
            timeout: Duration::from_secs(60),
            cancel: None,
            output_limit: None,
        }
    }
    /// Bound process execution and pipe transfer.
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
    /// Cancel superseded watch work.
    #[must_use]
    pub fn with_cancellation(mut self, cancel: Cancellation) -> Self {
        self.cancel = Some(cancel);
        self
    }
    /// Bound each subprocess output pipe during collection.
    #[must_use]
    pub fn with_output_limit(mut self, bytes: u64) -> Self {
        self.output_limit = Some(bytes);
        self
    }

    /// Extract from captured bytes, preserving warnings alongside usable text.
    ///
    /// # Errors
    /// Rejects unopenable PDFs, process failures, or invalid extraction inventories.
    pub fn extract(&self, bytes: &[u8]) -> Result<Extraction, String> {
        let pdf = hayro_interpret::hayro_syntax::Pdf::new(bytes.to_vec())
            .map_err(|_| "cannot open PDF for native text extraction")?;
        let rotations: Vec<_> = pdf
            .pages()
            .iter()
            .map(|page| {
                use hayro_interpret::hayro_syntax::page::Rotation;
                match page.rotation() {
                    Rotation::None => 0,
                    Rotation::Horizontal => 90,
                    Rotation::Flipped => 180,
                    Rotation::FlippedHorizontal => 270,
                }
            })
            .collect();
        let output = crate::adapter_process::run_bounded_diagnostics(
            &self.executable,
            &[
                OsStr::new("-bbox-layout"),
                OsStr::new("-enc"),
                OsStr::new("UTF-8"),
                OsStr::new("-"),
                OsStr::new("-"),
            ],
            Some(bytes),
            "pdftotext extraction",
            self.timeout,
            self.cancel.as_ref(),
            self.output_limit,
        )?;
        let mut extraction = Document::from_bbox(bytes, &output.stdout, &rotations)?;
        if !output.stderr.trim().is_empty() {
            extraction
                .errors
                .push(format!("pdftotext diagnostics: {}", output.stderr.trim()));
        }
        Ok(extraction)
    }
}
