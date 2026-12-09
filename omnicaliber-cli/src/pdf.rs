//! Compose independent PDF publishing, native-text, and image analyses.
use crate::{FileContext, FileResult, LoadedInput, Rule};
use omnicaliber_core::execution::run_results::{ArtifactAccumulator, Failure, RunReport};
use omnicaliber_core::{
    cancellation::Cancellation, decisions::OpenRouter, rules::catalog::Analysis,
};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Clone, Debug, clap::Args)]
#[group(id = "pdf_text_options")]
pub(crate) struct Options {
    /// Poppler pdftotext executable used when PDF prose rules are selected.
    #[arg(long, default_value = "pdftotext", value_name = "EXECUTABLE")]
    pdftotext_command: PathBuf,
    /// Deadline for PDF native text extraction, including pipe transfer.
    #[arg(long, default_value_t = 60, value_parser = clap::value_parser!(u64).range(1..=86400))]
    pdf_text_timeout_seconds: u64,
}
impl Options {
    pub(crate) fn backend(
        &self,
        cancel: Option<Cancellation>,
    ) -> omnicaliber_core::pdf_text::Poppler {
        let backend = omnicaliber_core::pdf_text::Poppler::new(&self.pdftotext_command)
            .with_timeout(Duration::from_secs(self.pdf_text_timeout_seconds));
        match cancel {
            Some(cancel) => backend.with_cancellation(cancel),
            None => backend,
        }
    }
}

impl FileContext {
    pub(super) async fn check_pdf(
        &self,
        path: &Path,
        key: &str,
        rules: &[Rule],
        provider: Option<&OpenRouter>,
    ) -> Result<FileResult, String> {
        let bytes = super::read_bytes(path)?;
        let absolute = std::env::current_dir()
            .map_err(|e| e.to_string())?
            .join(path);
        let input = (path.as_os_str() != "-").then_some(absolute.as_path());
        let mut run = RunReport::new(Vec::new(), false);
        for analysis in [Analysis::Pdf, Analysis::Prose] {
            let selected: Vec<_> = rules
                .iter()
                .filter(|r| r.metadata().analysis() == analysis)
                .cloned()
                .collect();
            if selected.is_empty() {
                continue;
            }
            let mut errors = Vec::new();
            let loaded = if analysis == Analysis::Pdf {
                omnicaliber_core::execution::prepare_pdf(&bytes, &selected).map(LoadedInput::Pdf)
            } else {
                self.pdf_text.extract(&bytes).map(|extracted| {
                    errors.extend(extracted.errors);
                    LoadedInput::PdfText(extracted.document)
                })
            };
            let mut report = match loaded {
                Ok(loaded) => {
                    let evaluated =
                        match crate::inputs::parse_document(&loaded, &selected, crate::Format::Pdf)
                        {
                            Ok(document) => {
                                self.evaluate(path, &document, &selected, provider, input)
                                    .await
                            }
                            Err(error) => Err(error),
                        };
                    match evaluated {
                        Ok(report) => report,
                        Err(error) => {
                            errors.push(error);
                            failed_input(key, &bytes, &selected)
                        }
                    }
                }
                Err(error) => {
                    errors.push(error);
                    failed_input(key, &bytes, &selected)
                }
            };
            for message in errors {
                for rule in &selected {
                    report.fail(Failure {
                        extension: rule.id().to_owned(),
                        message: message.clone(),
                    });
                }
            }
            run = run.merge(report);
        }
        if rules.iter().any(|r| {
            r.metadata().analysis() == omnicaliber_core::rules::catalog::Analysis::ImagePixels
        }) {
            match self
                .evaluate_extracted_bytes(
                    input,
                    &bytes,
                    omnicaliber_core::image_extraction::Format::Pdf,
                    rules,
                    provider,
                )
                .await
            {
                Ok(report) => run = run.merge(report),
                Err(message) => {
                    for rule in rules
                        .iter()
                        .filter(|rule| rule.metadata().analysis() == Analysis::ImagePixels)
                    {
                        run.fail(Failure {
                            extension: rule.id().to_owned(),
                            message: message.clone(),
                        });
                    }
                }
            }
        }
        self.finalize_run(
            path,
            key,
            run,
            input,
            &omnicaliber_core::execution::evaluation_identity(rules),
        )
    }
}

fn failed_input(key: &str, bytes: &[u8], selected: &[Rule]) -> RunReport {
    let mut artifact = ArtifactAccumulator::new(
        key.into(),
        omnicaliber_core::execution::evaluation_identity(selected),
        selected.iter().map(|rule| rule.id().to_owned()).collect(),
    );
    artifact.capture_snapshot(omnicaliber_core::artifacts::evidence::Snapshot::new(bytes));
    RunReport::new(vec![artifact.finish()], false)
}
