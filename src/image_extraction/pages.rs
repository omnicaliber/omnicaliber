//! Render complete PDF pages, including vector graphics and surrounding text.
use super::{Coverage, Extraction, Format, ImageExtractor, Location, MAX_IMAGE_BYTES};
use crate::cancellation::Cancellation;
use std::{ffi::OsStr, path::PathBuf, time::Duration};

/// Poppler page renderer. Each page is fitted to Jev's 1568-pixel maximum edge.
#[derive(Clone, Debug)]
pub struct PdfPages {
    executable: PathBuf,
    timeout: Duration,
    cancel: Option<Cancellation>,
}
impl PdfPages {
    /// Select an installed `pdftoppm` executable.
    #[must_use]
    pub fn new(executable: impl Into<PathBuf>) -> Self {
        Self {
            executable: executable.into(),
            timeout: Duration::from_secs(60),
            cancel: None,
        }
    }
    /// Bound each page-rendering subprocess.
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
    /// Stop superseded page work.
    #[must_use]
    pub fn with_cancellation(mut self, cancel: Cancellation) -> Self {
        self.cancel = Some(cancel);
        self
    }
}
impl ImageExtractor for PdfPages {
    fn extract(&self, bytes: &[u8], format: Format) -> Result<Extraction, String> {
        if format != Format::Pdf {
            return Err("page rendering requires PDF input".into());
        }
        let pdf = hayro_interpret::hayro_syntax::Pdf::new(bytes.to_vec())
            .map_err(|_| "cannot open PDF for page rendering")?;
        if pdf.pages().is_empty() {
            return Err("PDF has no pages to render".into());
        }
        let directory = tempfile::tempdir().map_err(|e| e.to_string())?;
        let input = directory.path().join("input.pdf");
        let prefix = directory.path().join("page");
        let output = directory.path().join("page.png");
        std::fs::write(&input, bytes).map_err(|e| e.to_string())?;
        let mut result = Extraction::empty(
            bytes,
            "Poppler pdftoppm -png -scale-to 1568; full media box, default annotation and layer visibility",
        );
        result.coverage = Coverage::RenderedPages;
        for index in 0..pdf.pages().len() {
            if self.cancel.as_ref().is_some_and(Cancellation::cancelled) {
                result
                    .errors
                    .push("PDF page rendering cancelled; remaining pages not reviewed".into());
                break;
            }
            let page = u32::try_from(index + 1).map_err(|_| "PDF page number overflow")?;
            let number = page.to_string();
            let location = Location::PdfPage { page };
            let rendered = crate::adapter_process::run_with_diagnostics(
                &self.executable,
                &[
                    OsStr::new("-f"),
                    OsStr::new(&number),
                    OsStr::new("-l"),
                    OsStr::new(&number),
                    OsStr::new("-singlefile"),
                    OsStr::new("-png"),
                    OsStr::new("-scale-to"),
                    OsStr::new("1568"),
                    input.as_os_str(),
                    prefix.as_os_str(),
                ],
                None,
                "pdftoppm page rendering",
                self.timeout,
                self.cancel.as_ref(),
            );
            match rendered {
                Err(error) => result.errors.push(format!("{location}: {error}")),
                Ok(rendered) => {
                    if !rendered.stderr.trim().is_empty() {
                        result.errors.push(format!(
                            "{location}: pdftoppm diagnostics: {}",
                            rendered.stderr.trim()
                        ));
                    }
                    let pixels = std::fs::metadata(&output)
                        .map_err(|e| e.to_string())
                        .and_then(|metadata| {
                            if metadata.len() > MAX_IMAGE_BYTES as u64 {
                                return Err("page PNG exceeds 64 MiB".into());
                            }
                            std::fs::read(&output).map_err(|e| e.to_string())
                        });
                    match pixels {
                        Ok(bytes) => result.push(&bytes, location),
                        Err(error) => result.errors.push(format!("{location}: {error}")),
                    }
                }
            }
            if output.exists() {
                std::fs::remove_file(&output).map_err(|e| e.to_string())?;
            }
        }
        Ok(result)
    }
}
