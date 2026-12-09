//! CLI backend selection and reporting for images inside binary documents.
use crate::{FileContext, FileResult, Rule};
use omnicaliber_core::execution::run_results::{ArtifactAccumulator, Failure, RunReport};
use omnicaliber_core::{
    cancellation::Cancellation,
    decisions::OpenRouter,
    image_extraction::{self, ImageExtractor},
};
use std::{
    io::Write as _,
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Clone, Copy, Debug, Default, clap::ValueEnum)]
enum PdfImageMode {
    #[default]
    Embedded,
    Pages,
}

#[derive(Clone, Debug, clap::Args)]
pub(crate) struct Options {
    /// Image extraction executable; receives document stdin and returns versioned JSON.
    #[arg(long, value_name = "EXECUTABLE", conflicts_with = "pdfimages_command")]
    image_extraction_command: Option<PathBuf>,
    /// Poppler pdfimages executable used for PDF embedded images.
    #[arg(long, value_name = "EXECUTABLE")]
    pdfimages_command: Option<PathBuf>,
    /// Review stored images or complete rendered PDF pages with omnicaliber/image-visual-jev.
    #[arg(
        long,
        value_enum,
        default_value = "embedded",
        conflicts_with = "image_extraction_command"
    )]
    pdf_image_mode: PdfImageMode,
    /// Poppler pdftoppm executable for --pdf-image-mode pages.
    #[arg(long, value_name = "EXECUTABLE", requires = "pdf_image_mode")]
    pdftoppm_command: Option<PathBuf>,
    /// Deadline per image extraction subprocess, including pipe transfer.
    #[arg(long, default_value_t = 60, value_parser = clap::value_parser!(u64).range(1..=86400))]
    image_extraction_timeout_seconds: u64,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            image_extraction_command: None,
            pdfimages_command: None,
            pdf_image_mode: PdfImageMode::Embedded,
            pdftoppm_command: None,
            image_extraction_timeout_seconds: 60,
        }
    }
}
impl Options {
    pub(crate) fn backend(
        &self,
        cancel: Option<Cancellation>,
    ) -> Box<dyn ImageExtractor + Send + Sync> {
        let timeout = Duration::from_secs(self.image_extraction_timeout_seconds);
        if let Some(command) = &self.image_extraction_command {
            let mut backend = image_extraction::CommandBackend::new(command).with_timeout(timeout);
            if let Some(cancel) = cancel {
                backend = backend.with_cancellation(cancel);
            }
            Box::new(backend)
        } else {
            if matches!(self.pdf_image_mode, PdfImageMode::Pages) {
                let mut pdf = image_extraction::PdfPages::new(
                    self.pdftoppm_command
                        .clone()
                        .unwrap_or_else(|| "pdftoppm".into()),
                )
                .with_timeout(timeout);
                if let Some(cancel) = cancel {
                    pdf = pdf.with_cancellation(cancel);
                }
                return Box::new(Local { pdf: Box::new(pdf) });
            }
            let mut pdf = image_extraction::Poppler::new(
                self.pdfimages_command
                    .clone()
                    .unwrap_or_else(|| "pdfimages".into()),
            )
            .with_timeout(timeout);
            if let Some(cancel) = cancel {
                pdf = pdf.with_cancellation(cancel);
            }
            Box::new(Local { pdf: Box::new(pdf) })
        }
    }
}
struct Local {
    pdf: Box<dyn ImageExtractor + Send + Sync>,
}
impl ImageExtractor for Local {
    fn extract(
        &self,
        bytes: &[u8],
        format: image_extraction::Format,
    ) -> Result<image_extraction::Extraction, String> {
        match format {
            image_extraction::Format::Pdf => self.pdf.extract(bytes, format),
            image_extraction::Format::Docx => image_extraction::Docx.extract(bytes, format),
        }
    }
}

impl FileContext {
    pub(super) async fn check_embedded_images(
        &self,
        path: &Path,
        rules: &[Rule],
        provider: Option<&OpenRouter>,
    ) -> Result<FileResult, String> {
        let bytes = super::read_bytes(path)?;
        let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
        let absolute = cwd.join(path);
        let input = (path.as_os_str() != "-").then_some(absolute.as_path());
        let report = self
            .evaluate_extracted_bytes(
                input,
                &bytes,
                image_extraction::Format::Docx,
                rules,
                provider,
            )
            .await?;
        self.finalize_run(
            path,
            &path.to_string_lossy(),
            report,
            input,
            &omnicaliber_core::execution::evaluation_identity(rules),
        )
    }

    pub(super) async fn evaluate_extracted_bytes(
        &self,
        input: Option<&Path>,
        bytes: &[u8],
        format: image_extraction::Format,
        rules: &[Rule],
        provider: Option<&OpenRouter>,
    ) -> Result<RunReport, String> {
        let image_rules: Vec<_> = rules
            .iter()
            .filter(|r| {
                r.metadata().analysis() == omnicaliber_core::rules::catalog::Analysis::ImagePixels
            })
            .cloned()
            .collect();
        if image_rules.is_empty() {
            return Ok(RunReport::new(Vec::new(), false));
        }
        match self.extractor.extract(bytes, format) {
            Ok(extraction) => {
                let plan = self
                    .config
                    .as_ref()
                    .map(|c| c.facet_plan(input))
                    .transpose()?
                    .map(|plan| plan.for_rules(&omnicaliber_core::rules::rule_ids(&image_rules)));
                Ok(omnicaliber_core::execution::lint_extracted_images(
                    extraction,
                    &image_rules,
                    plan.as_ref(),
                    provider,
                )
                .await)
            }
            Err(message) => {
                let mut artifact = ArtifactAccumulator::new(
                    "<input>".into(),
                    omnicaliber_core::execution::evaluation_identity(&image_rules),
                    image_rules
                        .iter()
                        .map(|rule| rule.id().to_owned())
                        .collect(),
                );
                artifact
                    .capture_snapshot(omnicaliber_core::artifacts::evidence::Snapshot::new(bytes));
                for rule in &image_rules {
                    artifact.fail(Failure {
                        extension: rule.id().to_owned(),
                        message: message.clone(),
                    });
                }
                Ok(RunReport::new(vec![artifact.finish()], false))
            }
        }
    }
}

pub(super) fn render_details(
    path: &Path,
    details: &serde_json::Value,
    planned: bool,
    output: &mut Vec<u8>,
) -> Result<(), String> {
    if let Some(runs) = details["runs"].as_array() {
        for details in runs {
            render_details(path, details, planned, output)?;
        }
    } else if let Some(images) = details["images"].as_array() {
        writeln!(output, "{}: {}: {} extracted image occurrences; coverage {}; excludes content outside this extraction scope{}",
            path.display(), details["method"].as_str().unwrap_or("extraction"), images.len(), details["coverage"],
            if planned { "; model checks planned only" } else { "" }).map_err(|error| error.to_string())?;
        for image in images.iter().filter(|image| image["skipped"] == true) {
            writeln!(
                output,
                "{}: {}: visual rule skipped by type requirement; classification {}",
                path.display(),
                image["location"],
                image["facets"]
            )
            .map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}
