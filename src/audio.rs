//! Audio inspection and replaceable transcription providers. Parsing stays pure.
use crate::artifacts::audio::{Document, Metadata};
use crate::ordering::{Metric, Observation, Proposition, Subject};
use std::{
    ops::Range,
    path::{Path, PathBuf},
    time::Duration,
};

/// Build timed ordering [`Observation`]s from a transcript. For each span the
/// extractor has already classified (which [`Proposition`] it is, and the
/// [`Subject`] it concerns), this attaches the start time of the earliest cue the
/// span overlaps as a [`Metric::Milliseconds`] coordinate, so a metric ordering
/// rule ("the disclaimer must fall within N seconds of the claim") can measure the
/// gap. The transcript's reading order is already the timeline, so the returned
/// observations are in trace order.
///
/// This is the extractor's job, not the ordering engine's
/// ([ADR 0018](../docs/decisions/0018-ordering-rules.md)): the engine checks a
/// supplied trace and never reaches back into audio. A span with no overlapping cue
/// or a non-finite timecode gets no coordinate and falls back to clock-free
/// ordering.
///
/// The caller must pass `classified` spans in reading (trace) order: this preserves
/// that order, and the ordering engine's nearest-cause and sliding-window logic
/// relies on coordinates being non-decreasing, which they are only if the spans are.
#[must_use]
pub fn timed_observations(
    transcript: &Document,
    classified: Vec<(Proposition, Option<Subject>, Range<usize>)>,
) -> Vec<Observation> {
    classified
        .into_iter()
        .map(|(proposition, subject, span)| {
            let start = transcript
                .evidence(span.clone())
                .iter()
                .map(|evidence| evidence.cue.start)
                .min_by(f64::total_cmp);
            let base = match subject {
                Some(subject) => Observation::subject(proposition, subject, span),
                None => Observation::anonymous(proposition, span),
            };
            match start.and_then(Metric::from_seconds) {
                Some(coordinate) => base.at(coordinate),
                None => base,
            }
        })
        .collect()
}

/// Local ffprobe metadata inspector. Inspection does not decode the entire file.
#[derive(Clone, Debug)]
pub struct Ffprobe {
    executable: PathBuf,
    timeout: Duration,
}
impl Default for Ffprobe {
    fn default() -> Self {
        Self::new("ffprobe")
    }
}
impl Ffprobe {
    /// Set the deadline for process completion and all pipe I/O.
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Select an executable directly, without shell evaluation.
    #[must_use]
    pub fn new(executable: impl Into<PathBuf>) -> Self {
        Self {
            executable: executable.into(),
            timeout: Duration::from_secs(30),
        }
    }
    /// Inspect a local file's container and audio streams.
    ///
    /// # Errors
    /// Reports file, executable, process, JSON, and missing-audio errors.
    pub fn inspect(&self, path: &Path) -> Result<Metadata, String> {
        let path = local_file(path)?;
        let args = [
            "-v".as_ref(),
            "error".as_ref(),
            "-show_format".as_ref(),
            "-show_streams".as_ref(),
            "-of".as_ref(),
            "json".as_ref(),
            path.as_os_str(),
        ];
        let json = crate::adapter_process::run(
            &self.executable,
            &args,
            None,
            "ffprobe",
            self.timeout,
            None,
        )?;
        Metadata::from_ffprobe_json(&json)
    }
}
/// Host-selected transcription engine. Implementations return validated evidence.
/// Hosts must keep the audio unchanged while inspection and transcription run.
pub trait TranscriptProvider {
    /// Transcribe a local audio file in the requested language, or auto-detect it.
    ///
    /// # Errors
    /// Reports provider failures and invalid transcript evidence.
    fn transcribe(&self, path: &Path, language: Option<&str>) -> Result<Document, String>;
}
/// External adapter invoked with `--input ABSOLUTE_PATH` and optional
/// `--language LANGUAGE`. Stdout must contain JSON [`Transcription`](crate::artifacts::audio::Transcription); logs use stderr.
/// The command owns its model dependencies and may run locally or remotely.
#[derive(Clone, Debug)]
#[cfg(not(target_arch = "wasm32"))]
pub struct CommandTranscriptProvider {
    executable: PathBuf,
    timeout: Duration,
}
#[cfg(not(target_arch = "wasm32"))]
impl CommandTranscriptProvider {
    /// Set the deadline for process completion and all pipe I/O.
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Select an executable directly, without shell evaluation.
    #[must_use]
    pub fn new(executable: impl Into<PathBuf>) -> Self {
        Self {
            executable: executable.into(),
            timeout: Duration::from_secs(600),
        }
    }
    /// Transcribe immutable bytes through a temporary input file.
    ///
    /// # Errors
    /// Returns process, admission, cancellation, or provider-contract failures.
    pub fn transcribe_captured(
        &self,
        bytes: &[u8],
        language: Option<&str>,
        limit: u64,
        cancellation: &crate::cancellation::Cancellation,
    ) -> Result<(Document, String), String> {
        self.capture(bytes, language, limit, cancellation)
            .map(|output| (output.value, output.stdout))
    }

    pub(crate) fn capture(
        &self,
        bytes: &[u8],
        language: Option<&str>,
        limit: u64,
        cancellation: &crate::cancellation::Cancellation,
    ) -> Result<crate::view_cache::Captured<Document>, String> {
        use std::io::Write as _;
        let mut file = tempfile::NamedTempFile::new().map_err(|e| e.to_string())?;
        file.write_all(bytes).map_err(|e| e.to_string())?;
        let mut args = vec!["--input".as_ref(), file.path().as_os_str()];
        if let Some(language) = language {
            args.push("--language".as_ref());
            args.push(language.as_ref());
        }
        let output = crate::adapter_process::run_bounded_diagnostics(
            &self.executable,
            &args,
            None,
            "transcript provider",
            self.timeout,
            Some(cancellation),
            Some(limit),
        )?;
        verify_temporary_input(file.path(), bytes)?;
        let mut result = Self::decode(bytes, output.stdout)?;
        if !output.stderr.trim().is_empty() {
            result.value.record_warning(output.stderr);
        }
        Ok(result)
    }

    pub(crate) fn decode(
        bytes: &[u8],
        stdout: String,
    ) -> Result<crate::view_cache::Captured<Document>, String> {
        crate::view_cache::Captured::decode(stdout, "transcript", |input| {
            Document::from_snapshot(bytes, input)
        })
    }
}
#[cfg(not(target_arch = "wasm32"))]
impl TranscriptProvider for CommandTranscriptProvider {
    fn transcribe(&self, path: &Path, language: Option<&str>) -> Result<Document, String> {
        let path = local_file(path)?;
        let bytes = std::fs::read(&path).map_err(|e| format!("cannot read audio snapshot: {e}"))?;
        self.transcribe_captured(
            &bytes,
            language,
            64 * 1_048_576,
            &crate::cancellation::Cancellation::default(),
        )
        .map(|(document, _)| document)
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn verify_temporary_input(path: &Path, original: &[u8]) -> Result<(), String> {
    use std::io::Read as _;
    let mut file = std::fs::File::open(path).map_err(|e| format!("audio snapshot changed: {e}"))?;
    let mut buffer = [0_u8; 8_192];
    let mut offset = 0;
    loop {
        let count = file.read(&mut buffer).map_err(|e| e.to_string())?;
        if count == 0 {
            break;
        }
        if original.get(offset..offset + count) != Some(&buffer[..count]) {
            return Err("audio snapshot changed during transcription".into());
        }
        offset += count;
    }
    if offset != original.len() {
        return Err("audio snapshot changed during transcription".into());
    }
    Ok(())
}
fn local_file(path: &Path) -> Result<PathBuf, String> {
    let path = path
        .canonicalize()
        .map_err(|e| format!("cannot open audio file: {e}"))?;
    if !path.is_file() {
        return Err("audio input must be a local file".into());
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::timed_observations;
    use crate::artifacts::audio::{Cue, Document, Transcription};
    use crate::ordering::{Metric, Proposition};

    #[allow(clippy::unwrap_used, reason = "test fixtures")]
    fn transcript(cues: &[(&str, f64, f64)], duration: f64) -> Document {
        let cues = cues
            .iter()
            .map(|&(text, start, end)| Cue {
                confidence: None,
                text: text.to_owned(),
                start,
                end,
                speaker: None,
            })
            .collect();
        Document::from_transcription(Transcription {
            complete: None,
            omissions: Vec::new(),
            duration,
            provider: "test".to_owned(),
            language: None,
            cues,
        })
        .unwrap()
    }

    #[test]
    fn maps_each_span_to_its_earliest_overlapping_cue_start() {
        // Transcript "aa bb cc": cue byte spans are 0..2, 3..5, 6..8.
        let document = transcript(
            &[("aa", 1.0, 2.0), ("bb", 3.0, 4.0), ("cc", 5.0, 6.0)],
            10.0,
        );
        let marker = Proposition::new("p");
        let observations = timed_observations(
            &document,
            vec![
                (marker.clone(), None, 0..2), // overlaps only "aa" (start 1.0)
                (marker, None, 3..8),         // overlaps "bb" and "cc"; earliest start 3.0 wins
            ],
        );
        assert_eq!(observations[0].at, Some(Metric::Milliseconds(1_000)));
        assert_eq!(observations[1].at, Some(Metric::Milliseconds(3_000)));
    }

    #[test]
    fn span_with_no_overlapping_cue_falls_back_to_clock_free() {
        let document = transcript(&[("aa", 1.0, 2.0)], 10.0);
        let marker = Proposition::new("p");
        // Bytes 10..12 lie past the end of the transcript: no cue, no coordinate.
        let observations = timed_observations(&document, vec![(marker, None, 10..12)]);
        assert_eq!(observations.len(), 1);
        assert_eq!(observations[0].at, None);
    }
}
