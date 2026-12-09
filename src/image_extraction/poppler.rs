use super::{Extraction, Format, ImageExtractor, Location, MAX_IMAGE_BYTES};
use crate::cancellation::Cancellation;
use std::{ffi::OsStr, path::PathBuf, time::Duration};

/// Installed Poppler `pdfimages` executable. Extracts original stored pixels;
/// page transforms, clips, and surrounding content are outside this coverage.
#[derive(Clone, Debug)]
pub struct Poppler {
    executable: PathBuf,
    timeout: Duration,
    cancel: Option<Cancellation>,
}
impl Default for Poppler {
    fn default() -> Self {
        Self::new("pdfimages")
    }
}
impl Poppler {
    /// Select the installed executable.
    #[must_use]
    pub fn new(executable: impl Into<PathBuf>) -> Self {
        Self {
            executable: executable.into(),
            timeout: Duration::from_secs(60),
            cancel: None,
        }
    }
    /// Set the deadline for each inventory/extraction invocation.
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
    /// Cancel extraction when a watch cycle is superseded.
    #[must_use]
    pub fn with_cancellation(mut self, cancel: Cancellation) -> Self {
        self.cancel = Some(cancel);
        self
    }
}

struct Entry {
    page: u32,
    number: u32,
    kind: String,
}
fn inventory(source: &str) -> Result<Vec<Entry>, String> {
    let mut lines = source.lines();
    if !lines
        .next()
        .is_some_and(|line| line.split_whitespace().take(3).eq(["page", "num", "type"]))
        || !lines.next().is_some_and(|line| line.starts_with("---"))
    {
        return Err("unrecognized pdfimages inventory header".into());
    }
    lines
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let fields: Vec<_> = line.split_whitespace().collect();
            if fields.len() < 14 {
                return Err(format!("malformed pdfimages inventory row: {line}"));
            }
            let page: u32 = fields[0].parse().map_err(|_| "invalid PDF page")?;
            let number = fields[1].parse().map_err(|_| "invalid PDF image number")?;
            if page == 0 {
                return Err("PDF page must be positive".into());
            }
            Ok(Entry {
                page,
                number,
                kind: fields[2].into(),
            })
        })
        .collect()
}
impl ImageExtractor for Poppler {
    fn extract(&self, bytes: &[u8], format: Format) -> Result<Extraction, String> {
        if format != Format::Pdf {
            return Err("Poppler extractor requires PDF input".into());
        }
        let directory = tempfile::tempdir().map_err(|e| e.to_string())?;
        let input = directory.path().join("input.pdf");
        let prefix = directory.path().join("image");
        std::fs::write(&input, bytes).map_err(|e| e.to_string())?;
        let listing = crate::adapter_process::run_with_diagnostics(
            &self.executable,
            &[OsStr::new("-list"), input.as_os_str()],
            None,
            "pdfimages inventory",
            self.timeout,
            self.cancel.as_ref(),
        )?;
        let entries = inventory(&listing.stdout)?;
        let mut result = Extraction::empty(bytes, "Poppler pdfimages embedded pixels");
        if !listing.stderr.trim().is_empty() {
            result.errors.push(format!(
                "pdfimages inventory diagnostics: {}",
                listing.stderr.trim()
            ));
        }
        match crate::adapter_process::run_with_diagnostics(
            &self.executable,
            &[OsStr::new("-png"), input.as_os_str(), prefix.as_os_str()],
            None,
            "pdfimages extraction",
            self.timeout,
            self.cancel.as_ref(),
        ) {
            Err(error) => result.errors.push(error),
            Ok(output) if !output.stderr.trim().is_empty() => result.errors.push(format!(
                "pdfimages extraction diagnostics: {}",
                output.stderr.trim()
            )),
            Ok(_) => {}
        }
        for (index, entry) in entries.iter().enumerate() {
            let location = Location::Pdf {
                page: entry.page,
                image: entry.number,
            };
            // A mask changes the base image's appearance. Until compositing is
            // supported, neither stream is a valid picture candidate.
            if entry.kind != "image" {
                result.errors.push(format!(
                    "{location}: unsupported PDF image type {}",
                    entry.kind
                ));
                continue;
            }
            if entries
                .get(index + 1)
                .is_some_and(|next| matches!(next.kind.as_str(), "mask" | "smask"))
            {
                result.errors.push(format!(
                    "{location}: masked image requires compositing; omitted"
                ));
                continue;
            }
            let file = directory
                .path()
                .join(format!("image-{:03}.png", entry.number));
            let data = std::fs::metadata(&file)
                .map_err(|e| e.to_string())
                .and_then(|metadata| {
                    if metadata.len() > MAX_IMAGE_BYTES as u64 {
                        return Err("image exceeds 64 MiB limit".into());
                    }
                    std::fs::read(&file).map_err(|e| e.to_string())
                });
            match data {
                Ok(bytes) => result.push(&bytes, location),
                Err(error) => result.errors.push(format!("{location}: {error}")),
            }
        }
        Ok(result)
    }
}
