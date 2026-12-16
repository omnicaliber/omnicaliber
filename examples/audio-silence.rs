//! Sample pacing rule: flag long silences ("dead air") in an audio recording.
//!
//! Silence here is measured on the transcript timeline: a gap between recognized
//! speech, plus the lead-in before the first word and the run-out after the last.
//! This catches conversational dead air (a guest who went quiet, an unedited
//! pause) without decoding the waveform. True signal-level silence, which also
//! covers music and room tone, needs a dedicated provider; see the
//! `research/audio-linting-survey.md` note on ffmpeg `silencedetect`. Each
//! finding anchors on a cue, so a recording with no recognized speech at all
//! produces none; detecting a fully silent file is a signal-plane check.
//!
//! Run with an audio FILE and a `--transcript-command` adapter (the same
//! contract as `audio-lint.rs`): the command receives `--input ABSOLUTE_PATH`
//! and optional `--language`, and writes a `Transcription` JSON to stdout.
use clap::Parser;
use omnicaliber_core::{
    artifacts::{
        audio::{Document, Evidence},
        text::TextSource,
    },
    audio::{CommandTranscriptProvider, TranscriptProvider},
    execution::{Finding, GroundedFinding},
    reporting::write_grounded_finding,
    severity::Severity,
};
use std::{ops::Range, path::PathBuf, process::ExitCode};

#[derive(Parser)]
struct Args {
    file: PathBuf,
    #[arg(long)]
    transcript_command: PathBuf,
    #[arg(long, default_value_t = 600, value_parser = clap::value_parser!(u64).range(1..=86400))]
    transcript_timeout_seconds: u64,
    #[arg(long)]
    language: Option<String>,
    /// Report a silence once its duration exceeds this many seconds.
    #[arg(long, default_value_t = 2.0)]
    max_gap_seconds: f64,
}

// One grounded finding anchored on the cue where speech resumes (or the last cue
// for a run-out), so the diagnostic carries the original start/end timecodes.
fn report_gap(
    document: &Document,
    start: f64,
    end: f64,
    anchor: Range<usize>,
    related: Vec<Range<usize>>,
) -> Result<String, String> {
    let finding = Finding {
        rule_id: omnicaliber_core::rule_id::RuleId::from_static("pacing/long-silence"),
        finding_code: None,
        reference_type: None,
        structured: None,
        message: format!(
            "{:.1}s of dead air from {start:.1}s to {end:.1}s",
            end - start
        ),
        span: anchor,
        related: related
            .into_iter()
            .map(omnicaliber_core::execution::RelatedLocation::SameArtifact)
            .collect(),
        frequency: None,
        confidence: None,
        fix: None,
    };
    let grounded = GroundedFinding::capture(document, finding)?;
    let mut output = Vec::new();
    write_grounded_finding(&mut output, "audio", Severity::Warning, &grounded)
        .map_err(|e| e.to_string())?;
    String::from_utf8(output).map_err(|e| e.to_string())
}

// Walk cues in order, measuring lead-in, inter-cue gaps, and run-out against the
// recording duration. Times come from the provider and refer to the original file.
fn silence_findings(document: &Document, max_gap_seconds: f64) -> Result<Vec<String>, String> {
    let cues: Vec<&Evidence> = document.evidence(0..document.source().len());
    let mut findings = Vec::new();
    let mut previous_end = 0.0_f64;
    let mut previous_span: Option<Range<usize>> = None;
    for item in &cues {
        if item.cue.start - previous_end > max_gap_seconds {
            let related = previous_span.clone().into_iter().collect();
            findings.push(report_gap(
                document,
                previous_end,
                item.cue.start,
                item.span.clone(),
                related,
            )?);
        }
        // Cues may overlap (simultaneous speakers); only start times are ordered.
        // Track the furthest end so a nested short cue cannot fake a later gap.
        previous_end = previous_end.max(item.cue.end);
        previous_span = Some(item.span.clone());
    }
    if let Some(span) = previous_span
        && document.duration() - previous_end > max_gap_seconds
    {
        findings.push(report_gap(
            document,
            previous_end,
            document.duration(),
            span,
            Vec::new(),
        )?);
    }
    Ok(findings)
}

fn run(args: Args) -> Result<ExitCode, String> {
    if !args.max_gap_seconds.is_finite() || args.max_gap_seconds < 0.0 {
        return Err("--max-gap-seconds must be finite and non-negative".into());
    }
    let document = CommandTranscriptProvider::new(args.transcript_command)
        .with_timeout(std::time::Duration::from_secs(
            args.transcript_timeout_seconds,
        ))
        .transcribe(&args.file, args.language.as_deref())?;
    let findings = silence_findings(&document, args.max_gap_seconds)?;
    for finding in &findings {
        println!("{}: {finding}", args.file.display());
    }
    Ok(if findings.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn main() -> ExitCode {
    match run(Args::parse()) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use omnicaliber_core::artifacts::audio::{Cue, Transcription};

    fn document(duration: f64, cues: Vec<(&str, f64, f64)>) -> Document {
        Document::from_snapshot(
            b"recording",
            Transcription {
                complete: None,
                omissions: Vec::new(),
                duration,
                provider: "fixture".into(),
                language: None,
                cues: cues
                    .into_iter()
                    .map(|(text, start, end)| Cue {
                        confidence: None,
                        text: text.into(),
                        start,
                        end,
                        speaker: None,
                    })
                    .collect(),
            },
        )
        .expect("valid fixture transcript")
    }

    #[test]
    fn flags_lead_in_inter_cue_gap_and_run_out() -> Result<(), String> {
        // Lead-in 3s, a 5s gap mid-recording, and a 4s run-out: three findings.
        let document = document(30.0, vec![("hello", 3.0, 4.0), ("there", 9.0, 26.0)]);
        let findings = silence_findings(&document, 2.0)?;
        assert_eq!(findings.len(), 3);
        assert!(findings[0].contains("3.0s of dead air from 0.0s to 3.0s"));
        assert!(findings[1].contains("5.0s of dead air from 4.0s to 9.0s"));
        assert!(findings[2].contains("4.0s of dead air from 26.0s to 30.0s"));
        // Timecodes come from the original cues, not transcript offsets.
        assert!(findings[1].contains("\"start\":9.0,\"end\":26.0"));
        Ok(())
    }

    #[test]
    fn tight_pacing_under_the_threshold_is_silent() -> Result<(), String> {
        let document = document(5.0, vec![("tight", 0.5, 2.0), ("pacing", 2.5, 4.5)]);
        assert!(silence_findings(&document, 2.0)?.is_empty());
        Ok(())
    }

    #[test]
    fn overlapping_cues_do_not_fabricate_a_gap() -> Result<(), String> {
        // A long cue (0-20s) with a nested aside (5-8s): speech covers 0-20s, so
        // a cue resuming at 11s is not dead air even though the aside ended at 8s.
        let document = document(
            20.0,
            vec![
                ("overview", 0.0, 20.0),
                ("aside", 5.0, 8.0),
                ("resume", 11.0, 20.0),
            ],
        );
        assert!(silence_findings(&document, 2.0)?.is_empty());
        Ok(())
    }
}
