//! Sample audio rules. Run with FILE and optionally --transcript-command EXECUTABLE.
use clap::Parser;
use omnicaliber_core::{
    artifacts::{
        audio::{Document, Metadata},
        text::ProseArtifact,
    },
    audio::{CommandTranscriptProvider, Ffprobe, TranscriptProvider},
};
use std::{path::PathBuf, process::ExitCode};

#[derive(Parser)]
struct Args {
    file: PathBuf,
    #[arg(long)]
    transcript_command: Option<PathBuf>,
    #[arg(long, default_value_t = 30, value_parser = clap::value_parser!(u64).range(1..=86400))]
    ffprobe_timeout_seconds: u64,
    #[arg(long, default_value_t = 600, value_parser = clap::value_parser!(u64).range(1..=86400))]
    transcript_timeout_seconds: u64,
    #[arg(long)]
    language: Option<String>,
}

// This example requires a container title. A stream title does not satisfy it.
fn metadata_rules(metadata: &Metadata) -> Vec<String> {
    let mut findings = Vec::new();
    if !metadata
        .format
        .tags
        .iter()
        .any(|(key, value)| key.eq_ignore_ascii_case("title") && !value.trim().is_empty())
    {
        findings.push("metadata/required-title: container title is missing or blank".into());
    }
    for stream in &metadata.streams {
        if !matches!(stream.sample_rate.as_deref(), Some("44100" | "48000")) {
            findings.push(format!(
                "audio/sample-rate: stream {} requires 44100 or 48000 Hz; got {:?}",
                stream.index, stream.sample_rate
            ));
        }
    }
    findings
}

// Prose matching is format-independent; only evidence rendering is audio-specific.
fn transcript_rule(document: &Document) -> Result<Vec<String>, String> {
    let prose = document.prose();
    let occurrences = prose.find("you guys").map_err(|e| e.to_string())?;
    occurrences
        .into_iter()
        .map(|occurrence| {
            let finding = omnicaliber_core::execution::Finding {
                rule_id: omnicaliber_core::rule_id::RuleId::from_static(
                    "language/inclusive-address",
                ),
                finding_code: None,
                reference_type: None,
                structured: None,
                message: "consider everyone instead of you guys".into(),
                span: occurrence.spans[0].clone(),
                related: occurrence.spans[1..]
                    .iter()
                    .cloned()
                    .map(omnicaliber_core::execution::RelatedLocation::SameArtifact)
                    .collect(),
                frequency: None,
                confidence: None,
                fix: None,
            };
            let grounded =
                omnicaliber_core::execution::GroundedFinding::capture(document, finding)?;
            let mut output = Vec::new();
            omnicaliber_core::reporting::write_grounded_finding(
                &mut output,
                "audio",
                omnicaliber_core::severity::Severity::Warning,
                &grounded,
            )
            .map_err(|e| e.to_string())?;
            String::from_utf8(output).map_err(|e| e.to_string())
        })
        .collect()
}
fn run(args: Args) -> Result<ExitCode, String> {
    let metadata = Ffprobe::default()
        .with_timeout(std::time::Duration::from_secs(args.ffprobe_timeout_seconds))
        .inspect(&args.file);
    let mut findings = metadata.as_ref().map(metadata_rules).unwrap_or_default();
    let mut errors = metadata.err().into_iter().collect::<Vec<_>>();
    if let Some(executable) = args.transcript_command {
        match CommandTranscriptProvider::new(executable)
            .with_timeout(std::time::Duration::from_secs(
                args.transcript_timeout_seconds,
            ))
            .transcribe(&args.file, args.language.as_deref())
            .and_then(|document| transcript_rule(&document))
        {
            Ok(completed) => findings.extend(completed),
            Err(error) => errors.push(error),
        }
    }
    for finding in &findings {
        println!("{}: {finding}", args.file.display());
    }
    if !errors.is_empty() {
        return Err(errors.join("\n"));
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
    #[test]
    fn metadata_rules_check_scope_and_every_audio_stream() -> Result<(), String> {
        let metadata = Metadata::from_ffprobe_json(
            r#"{"format":{"tags":{"TITLE":" "}},"streams":[{"index":2,"codec_type":"audio","sample_rate":"48000","tags":{"title":"stream title"}},{"index":3,"codec_type":"audio","sample_rate":"8000"}]}"#,
        )?;
        let findings = metadata_rules(&metadata);
        assert_eq!(findings.len(), 2);
        assert!(findings[1].contains("stream 3"));
        Ok(())
    }
    #[test]
    fn phrase_spans_cues_and_reports_original_times() -> Result<(), String> {
        use omnicaliber_core::artifacts::audio::{Cue, Transcription};
        let document = Document::from_snapshot(
            b"recording",
            Transcription {
                complete: None,
                omissions: Vec::new(),
                duration: 60.0,
                provider: "fixture".into(),
                language: None,
                cues: vec![
                    Cue {
                        confidence: None,
                        text: "you".into(),
                        start: 42.0,
                        end: 42.5,
                        speaker: None,
                    },
                    Cue {
                        confidence: None,
                        text: "guys".into(),
                        start: 43.0,
                        end: 43.5,
                        speaker: None,
                    },
                ],
            },
        )?;
        let findings = transcript_rule(&document)?;
        assert_eq!(findings.len(), 1);
        assert!(findings[0].contains("\"start\":42.0,\"end\":42.5"));
        assert!(findings[0].contains("\"start\":43.0,\"end\":43.5"));
        Ok(())
    }
}
