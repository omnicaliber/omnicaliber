//! Audio metadata and immutable transcripts with evidence on the original timeline.
use super::{
    prose::{ProseBuilder, ProseView},
    text::{ProseArtifact, SourceComment, TextSource},
};
use std::{collections::BTreeMap, ops::Range};

/// Container metadata from ffprobe. Tags retain their original spelling and scope.
#[derive(Clone, Debug, serde::Deserialize)]
pub struct Metadata {
    /// Container properties.
    pub format: Format,
    /// Audio streams only, retaining their original stream indexes.
    pub streams: Vec<Stream>,
}
/// Container properties; unavailable values remain absent.
#[derive(Clone, Debug, serde::Deserialize)]
pub struct Format {
    /// Container names reported by ffprobe.
    pub format_name: Option<String>,
    /// Duration in seconds, as reported by ffprobe.
    pub duration: Option<String>,
    /// Average bitrate in bits per second, as reported by ffprobe.
    pub bit_rate: Option<String>,
    /// Container tags, separate from stream tags.
    #[serde(default)]
    pub tags: BTreeMap<String, String>,
}
/// One audio stream's technical properties and tags.
#[derive(Clone, Debug, serde::Deserialize)]
pub struct Stream {
    /// Original container stream index.
    pub index: u32,
    /// Codec name when known.
    pub codec_name: Option<String>,
    /// Sample rate in Hz, as reported by ffprobe.
    pub sample_rate: Option<String>,
    /// Number of channels when known.
    pub channels: Option<u32>,
    /// Channel layout when known.
    pub channel_layout: Option<String>,
    /// Stream tags.
    #[serde(default)]
    pub tags: BTreeMap<String, String>,
}
impl Metadata {
    /// Parse ffprobe JSON. Unknown ffprobe fields are ignored for compatibility.
    ///
    /// # Errors
    /// Rejects malformed metadata and inputs without audio streams.
    pub fn from_ffprobe_json(json: &str) -> Result<Self, String> {
        #[derive(serde::Deserialize)]
        struct Probe {
            format: Format,
            streams: Vec<serde_json::Value>,
        }
        let probe: Probe =
            serde_json::from_str(json).map_err(|e| format!("invalid ffprobe JSON: {e}"))?;
        let streams = probe
            .streams
            .into_iter()
            .filter(|stream| {
                stream.get("codec_type").and_then(serde_json::Value::as_str) == Some("audio")
            })
            .map(serde_json::from_value)
            .collect::<Result<Vec<Stream>, _>>()
            .map_err(|e| format!("invalid audio stream: {e}"))?;
        if streams.is_empty() {
            return Err("input has no audio streams".into());
        }
        Ok(Self {
            format: probe.format,
            streams,
        })
    }
}

/// One timed word or segment. Times refer to the original input, before trimming.
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Cue {
    /// Provider confidence, absent when unassessed.
    #[serde(default)]
    pub confidence: Option<f64>,
    /// Nonblank recognized text, preserved verbatim.
    pub text: String,
    /// Start time in seconds.
    pub start: f64,
    /// Exclusive end time in seconds.
    pub end: f64,
    /// Optional provider-defined speaker identifier.
    pub speaker: Option<String>,
}
/// An explicitly omitted recording interval.
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Omission {
    /// Start time in seconds.
    pub start: f64,
    /// End time in seconds.
    pub end: f64,
    /// Provider explanation.
    pub reason: String,
}
/// Provider-independent response. Cues are in transcript reading order.
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Transcription {
    /// Whether the provider accounted for the whole recording. None means unknown.
    #[serde(default)]
    pub complete: Option<bool>,
    /// Regions omitted by the provider.
    #[serde(default)]
    pub omissions: Vec<Omission>,
    /// Original recording duration in seconds.
    pub duration: f64,
    /// Provider/model/version description for provenance.
    pub provider: String,
    /// Language of the transcript, when known.
    pub language: Option<String>,
    /// Timed text at the provider's actual word or segment precision.
    pub cues: Vec<Cue>,
}
/// Timed evidence for a UTF-8 range in the transcript, never in binary audio.
#[derive(Clone, Debug)]
pub struct Evidence {
    /// Transcript byte range.
    pub span: Range<usize>,
    /// Original provider cue, including timing and speaker.
    pub cue: Cue,
}
/// Validated immutable audio transcript. Hosts retain its associated audio snapshot.
#[derive(Debug)]
pub struct Document {
    complete: Option<bool>,
    warnings: Vec<String>,
    omissions: Vec<Omission>,
    representation: std::sync::OnceLock<super::evidence::Representation>,
    snapshot: Option<super::evidence::Snapshot>,
    transcript: String,
    evidence: Vec<Evidence>,
    duration: f64,
    provider: String,
    language: Option<String>,
}
impl Document {
    /// Validate timed text and join cues with spaces that carry no audio evidence.
    /// Overlap is allowed for simultaneous speakers; start times must not decrease.
    ///
    /// # Errors
    /// Rejects blank cues/provider, invalid durations, and invalid or unordered times.
    pub fn from_transcription(input: Transcription) -> Result<Self, String> {
        if !input.duration.is_finite() || input.duration < 0.0 || input.provider.trim().is_empty() {
            return Err("invalid transcript duration or provider".into());
        }
        for omission in &input.omissions {
            if !omission.start.is_finite()
                || !omission.end.is_finite()
                || omission.start < 0.0
                || omission.start >= omission.end
                || omission.end > input.duration
                || omission.reason.trim().is_empty()
            {
                return Err("invalid audio omission".into());
            }
        }
        let mut result = Self {
            complete: input.complete,
            warnings: Vec::new(),
            omissions: input.omissions,
            snapshot: None,
            representation: std::sync::OnceLock::new(),
            transcript: String::new(),
            evidence: Vec::new(),
            duration: input.duration,
            provider: input.provider,
            language: input.language,
        };
        let mut previous_start = 0.0;
        for cue in input.cues {
            if cue
                .confidence
                .is_some_and(|v| !v.is_finite() || !(0.0..=1.0).contains(&v))
                || cue.text.trim().is_empty()
                || !cue.start.is_finite()
                || !cue.end.is_finite()
                || cue.start < previous_start
                || cue.start >= cue.end
                || cue.end > result.duration
            {
                return Err("invalid transcript cue text or timing".into());
            }
            previous_start = cue.start;
            if !result.transcript.is_empty() {
                result.transcript.push(' ');
            }
            let start = result.transcript.len();
            result.transcript.push_str(&cue.text);
            result.evidence.push(Evidence {
                span: start..result.transcript.len(),
                cue,
            });
        }
        Ok(result)
    }
    /// Bind a validated transcript to the original recording bytes.
    /// Provider times must already include any clip offset.
    ///
    /// # Errors
    /// Rejects invalid transcription data.
    pub fn from_snapshot(bytes: &[u8], input: Transcription) -> Result<Self, String> {
        let mut document = Self::from_transcription(input)?;
        document.snapshot = Some(super::evidence::Snapshot::new(bytes));
        Ok(document)
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn retained_buffer_bytes(&self) -> usize {
        self.transcript.len()
            + self.provider.len()
            + self.language.as_ref().map_or(0, String::len)
            + self
                .evidence
                .iter()
                .map(|e| e.cue.text.len() + e.cue.speaker.as_ref().map_or(0, String::len))
                .sum::<usize>()
            + self.omissions.iter().map(|o| o.reason.len()).sum::<usize>()
            + self.warnings.iter().map(String::len).sum::<usize>()
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn record_warning(&mut self, warning: String) {
        self.warnings.push(warning);
    }
    /// Diagnostics retained from a successful transcription process.
    #[must_use]
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }
    /// Explicit provider coverage; unknown coverage never authorizes absence.
    #[must_use]
    pub fn coverage_complete(&self) -> bool {
        self.complete == Some(true)
            && self.warnings.is_empty()
            && self.omissions.is_empty()
            && !self.evidence.is_empty()
    }
    /// What every host must report beside findings over this transcript.
    /// Incomplete coverage and each omitted interval are inconclusive, a
    /// transcript with no cues is inconclusive too, and each retained
    /// provider diagnostic is a failure.
    #[must_use]
    pub fn gaps(&self) -> Vec<crate::extractors::Gap> {
        use crate::extractors::{Gap, GapStatus};
        let inconclusive = |target: String, reason: String| Gap {
            target,
            status: GapStatus::Inconclusive,
            reason,
        };
        let coverage = (!self.coverage_complete()).then(|| {
            inconclusive(
                "coverage".into(),
                "audio coverage is incomplete or unassessed".into(),
            )
        });
        let content = self
            .evidence
            .is_empty()
            .then(|| inconclusive("content".into(), "no mapped prose was extracted".into()));
        let omissions = self.omissions.iter().enumerate().map(|(index, omission)| {
            inconclusive(
                format!("omission-{index}"),
                format!(
                    "{}..{} seconds: {}",
                    omission.start, omission.end, omission.reason
                ),
            )
        });
        let diagnostics = self.warnings.iter().enumerate().map(|(index, reason)| Gap {
            target: format!("diagnostic-{index}"),
            status: GapStatus::Failed,
            reason: reason.clone(),
        });
        coverage
            .into_iter()
            .chain(content)
            .chain(omissions)
            .chain(diagnostics)
            .collect()
    }
    /// Provider-declared omitted intervals.
    #[must_use]
    pub fn omissions(&self) -> &[Omission] {
        &self.omissions
    }
    /// Timed cues with their exact transcript ranges.
    #[must_use]
    pub fn cues(&self) -> &[Evidence] {
        &self.evidence
    }
    /// Original recording duration in seconds.
    #[must_use]
    pub fn duration(&self) -> f64 {
        self.duration
    }
    /// Provider/model/version description.
    #[must_use]
    pub fn provider(&self) -> &str {
        &self.provider
    }
    /// Transcript language when supplied.
    #[must_use]
    pub fn language(&self) -> Option<&str> {
        self.language.as_deref()
    }
    /// Map a valid nonempty transcript range to complete intersecting cues.
    #[must_use]
    pub fn evidence(&self, span: Range<usize>) -> Vec<&Evidence> {
        if span.start >= span.end || self.transcript.get(span.clone()).is_none() {
            return Vec::new();
        }
        let first = self
            .evidence
            .partition_point(|item| item.span.end <= span.start);
        self.evidence[first..]
            .iter()
            .take_while(|item| item.span.start < span.end)
            .collect()
    }
}
impl TextSource for Document {
    fn original_snapshot(&self) -> Result<crate::artifacts::evidence::Snapshot, String> {
        self.snapshot
            .clone()
            .ok_or_else(|| "audio transcript has no original snapshot".into())
    }

    fn resolve_evidence(&self, span: Range<usize>) -> Result<super::evidence::Evidence, String> {
        use super::evidence::{Evidence, Location, Precision, Representation, RepresentationKind};
        let snapshot = self
            .snapshot
            .clone()
            .ok_or("audio transcript has no original snapshot; use from_snapshot")?;
        let locations = self
            .evidence(span.clone())
            .iter()
            .map(|item| Location::Audio {
                start: item.cue.start,
                end: item.cue.end,
                speaker: item.cue.speaker.clone(),
            })
            .collect();
        Evidence::new(
            self.representation
                .get_or_init(|| {
                    Representation::new(
                        snapshot,
                        &self.transcript,
                        RepresentationKind::AudioTranscript,
                        &self.provider,
                    )
                })
                .clone(),
            &self.transcript,
            span,
            Precision::Coarse,
            locations,
        )
    }

    fn source(&self) -> &str {
        &self.transcript
    }
}
impl ProseArtifact for Document {
    fn prose(&self) -> ProseView {
        let mut builder = ProseBuilder::new(&self.transcript);
        for item in &self.evidence {
            builder.insert_separator();
            builder
                .push(&self.transcript[item.span.clone()], item.span.clone())
                .unwrap_or_else(|error| panic!("invalid transcript invariant: {error}"));
        }
        builder.finish()
    }
    fn comments(&self) -> Vec<SourceComment> {
        Vec::new()
    }
}
