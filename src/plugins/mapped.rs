//! Native prose mappings retained with the captured binary source.
use super::{Cancellation, CapturedSource, Host};
use crate::artifacts::{evidence::Snapshot, text::TextSource};
use crate::formats::Format;
use serde_json::{Value, json};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;
use std::{ops::Range, sync::Arc};

pub(crate) struct MappedInput {
    pub artifact: Box<dyn TextSource + Send + Sync>,
    pub index: crate::artifacts::text::SourceIndex,
    pub segments: Vec<(Range<usize>, Option<f64>)>,
    pub outcomes: Vec<Value>,
    pub provider: String,
    pub format: String,
    pub extraction: Value,
    _output: String,
    _permit: tokio::sync::OwnedSemaphorePermit,
}
impl MappedInput {
    pub(crate) fn snapshot(&self) -> Snapshot {
        Snapshot::new(self.artifact.source().as_bytes())
    }
}

impl Host {
    pub(crate) async fn mapped_input(
        &self,
        source: &Arc<CapturedSource>,
        memory: &Arc<tokio::sync::Semaphore>,
        allowance_mib: u32,
        cancellation: &Cancellation,
    ) -> Result<Arc<MappedInput>, String> {
        if cancellation.cancelled() {
            return Err("cancelled".into());
        }
        let available = usize::try_from(allowance_mib)
            .map_err(|e| e.to_string())?
            .min(memory.available_permits());
        if available == 0 {
            return Err("no source-memory allowance remains for derived prose".into());
        }
        let mut permit = Arc::clone(memory)
            .try_acquire_many_owned(u32::try_from(available).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        let maximum = available.saturating_mul(1_048_576);
        let format = self.format(&source.path)?;
        let key = Format::from_extension(&format)
            .and_then(Format::extractor_key)
            .unwrap_or(&format);
        let command = self
            .policy
            .prose_extractors
            .get(key)
            .map(|s| self.root.join(&s.command));
        let before = command
            .as_deref()
            .map(|p| provider_digest(p, cancellation))
            .transpose()?;
        let extraction = json!({"settings":self.policy.prose_extractors.get(key),"executable":before,"format":key});
        let mut extracted = if Format::from_extension(&format) == Some(Format::Text) {
            let original = source.text()?;
            if original.len() > maximum {
                return Err("derived prose exceeds source-memory allowance".into());
            }
            let text = original.to_owned();
            let ranges = if text.is_empty() {
                vec![]
            } else {
                vec![(0..text.len(), None)]
            };
            Extracted {
                buffer_bytes: text.len(),
                artifact: Box::new(PlainText(text)),
                segments: ranges,
                outcomes: vec![],
                output: String::new(),
                provider: "utf8-source".into(),
            }
        } else {
            self.extract_mapped(source, key, maximum, cancellation)
                .await?
        };
        if cancellation.cancelled() {
            return Err("cancelled".into());
        }
        if let Some(command) = &command
            && Some(provider_digest(command, cancellation)?) != before
        {
            return Err("prose extractor changed during evaluation".into());
        }
        if extracted.segments.is_empty() {
            extracted
                .outcomes
                .push(uncertain("content", "no mapped prose was extracted"));
        }
        let retained = extracted
            .buffer_bytes
            .saturating_add(extracted.output.len());
        if retained > maximum {
            return Err("original plus derived prose exceeds source-memory allowance".into());
        }
        let used = retained.div_ceil(1_048_576);
        let retained_permit = permit.split(used).ok_or("invalid derived reservation")?;
        Ok(Arc::new(MappedInput {
            index: crate::artifacts::text::SourceIndex::default(),
            artifact: extracted.artifact,
            segments: extracted.segments,
            outcomes: extracted.outcomes,
            provider: extracted.provider,
            format: key.into(),
            extraction,
            _output: extracted.output,
            _permit: retained_permit,
        }))
    }
    #[allow(
        clippy::unused_async,
        clippy::unused_async_trait_impl,
        reason = "native extraction awaits providers; browser rejects it"
    )]
    async fn extract_mapped(
        &self,
        source: &Arc<CapturedSource>,
        key: &str,
        maximum: usize,
        cancellation: &Cancellation,
    ) -> Result<Extracted, String> {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (source, key, maximum, cancellation);
            Err("native mapped-prose extractors are unavailable in the browser".into())
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let settings = self
                .policy
                .prose_extractors
                .get(key)
                .ok_or("missing prose extractor configuration")?;
            let command = self.root.join(&settings.command);
            let timeout = Duration::from_millis(self.policy.timeout_ms);
            // Original, provider output, and derived text share one admission budget.
            let output_limit = u64::try_from(maximum / 4).map_err(|e| e.to_string())?;
            Ok(match key {
                "docx" => {
                    let backend = crate::docx::Xberg::new(command)
                        .with_timeout(timeout)
                        .with_output_limit(output_limit);
                    let extraction = tokio::select! { result = backend.extract(&source.bytes) => result?, () = cancellation.wait() => return Err("cancelled".into()) };
                    from_docx(extraction, maximum)?
                }
                "pdf" => {
                    let captured = Arc::clone(source);
                    let cancel = cancellation.clone();
                    let extraction = tokio::task::spawn_blocking(move || {
                        crate::pdf_text::Poppler::new(command)
                            .with_timeout(timeout)
                            .with_cancellation(cancel)
                            .with_output_limit(output_limit)
                            .extract(&captured.bytes)
                    })
                    .await
                    .map_err(|e| e.to_string())??;
                    let segments = extraction
                        .document
                        .words()
                        .iter()
                        .map(|w| (w.span.clone(), None))
                        .collect();
                    let outcomes = extraction
                        .errors
                        .iter()
                        .enumerate()
                        .map(|(i, e)| failed(&format!("page-error-{i}"), e))
                        .collect();
                    Extracted {
                        buffer_bytes: extraction.document.source().len(),
                        artifact: Box::new(extraction.document),
                        segments,
                        outcomes,
                        output: String::new(),
                        provider: "poppler-bbox-layout".into(),
                    }
                }
                "audio" => {
                    let captured = Arc::clone(source);
                    let language = settings.language.clone();
                    let cancel = cancellation.clone();
                    tokio::task::spawn_blocking(move || {
                        extract_audio(
                            command,
                            timeout,
                            &captured,
                            language.as_deref(),
                            output_limit,
                            &cancel,
                        )
                    })
                    .await
                    .map_err(|e| e.to_string())??
                }
                _ => return Err("unsupported mapped prose format".into()),
            })
        }
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn from_docx(extraction: crate::docx::Extraction, maximum: usize) -> Result<Extracted, String> {
    let mapped =
        extraction.mapped_text_bounded(maximum.saturating_sub(extraction.raw_json.len()))?;
    let mut outcomes = vec![uncertain(
        "coverage",
        "DOCX original coverage is unverified",
    )];
    outcomes.extend(
        mapped
            .omissions()
            .iter()
            .enumerate()
            .map(|(i, reason)| failed(&format!("omission-{i}"), reason)),
    );
    outcomes.extend(
        extraction
            .diagnostics
            .iter()
            .enumerate()
            .map(|(i, reason)| failed(&format!("diagnostic-{i}"), reason)),
    );
    let segments = mapped
        .segments()
        .iter()
        .filter(|s| s.location.is_some())
        .map(|s| (s.span.clone(), None))
        .collect();
    Ok(Extracted {
        buffer_bytes: mapped.retained_buffer_bytes(),
        artifact: Box::new(mapped),
        segments,
        outcomes,
        output: extraction.raw_json,
        provider: format!("{}:{}", extraction.provider, extraction.configuration),
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn extract_audio(
    command: std::path::PathBuf,
    timeout: Duration,
    source: &CapturedSource,
    language: Option<&str>,
    output_limit: u64,
    cancellation: &Cancellation,
) -> Result<Extracted, String> {
    let (document, output) = crate::audio::CommandTranscriptProvider::new(command)
        .with_timeout(timeout)
        .transcribe_captured(&source.bytes, language, output_limit, cancellation)?;
    let mut outcomes = Vec::new();
    if !document.coverage_complete() {
        outcomes.push(uncertain(
            "coverage",
            "audio coverage is incomplete or unassessed",
        ));
    }
    outcomes.extend(document.omissions().iter().enumerate().map(|(i, o)| {
        uncertain(
            &format!("omission-{i}"),
            &format!("{}..{} seconds: {}", o.start, o.end, o.reason),
        )
    }));
    outcomes.extend(
        document
            .warnings()
            .iter()
            .enumerate()
            .map(|(i, reason)| failed(&format!("diagnostic-{i}"), reason)),
    );
    let segments = document
        .cues()
        .iter()
        .map(|cue| (cue.span.clone(), cue.cue.confidence))
        .collect();
    let provider = document.provider().into();
    Ok(Extracted {
        buffer_bytes: document.retained_buffer_bytes(),
        artifact: Box::new(document),
        segments,
        outcomes,
        output,
        provider,
    })
}
struct Extracted {
    buffer_bytes: usize,
    artifact: Box<dyn TextSource + Send + Sync>,
    segments: Vec<(Range<usize>, Option<f64>)>,
    outcomes: Vec<Value>,
    output: String,
    provider: String,
}
struct PlainText(String);
impl TextSource for PlainText {
    fn source(&self) -> &str {
        &self.0
    }
    fn resolve_evidence(
        &self,
        span: Range<usize>,
    ) -> Result<crate::artifacts::evidence::Evidence, String> {
        crate::artifacts::text::SourceIndex::default().evidence(&self.0, span)
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn failed(target: &str, reason: &str) -> Value {
    json!({"target": target,"status":"failed","reason":reason})
}
fn uncertain(target: &str, reason: &str) -> Value {
    json!({"target": target,"status":"inconclusive","reason":reason})
}

pub(super) fn provider_digest(
    path: &std::path::Path,
    cancellation: &Cancellation,
) -> Result<String, String> {
    use sha2::{Digest as _, Sha256};
    use std::fmt::Write as _;
    use std::io::Read as _;
    let mut file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !file.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("prose extractor must be a regular executable file".into());
    }
    let mut digest = Sha256::new();
    let mut buffer = [0_u8; 8192];
    loop {
        if cancellation.cancelled() {
            return Err("cancelled".into());
        }
        let length = file.read(&mut buffer).map_err(|e| e.to_string())?;
        if length == 0 {
            break;
        }
        digest.update(&buffer[..length]);
    }
    Ok(digest
        .finalize()
        .iter()
        .fold(String::new(), |mut output, byte| {
            let _ = write!(output, "{byte:02x}");
            output
        }))
}
