//! Audio metadata and transcript provider contracts.
#![allow(
    clippy::unwrap_used,
    clippy::float_cmp,
    reason = "test fixtures and exact preservation of supplied timestamps"
)]
mod common;
use common::{Primary, lint_prose};

use omnicaliber_core::artifacts::{
    audio::{Cue, Document, Metadata, Transcription},
    text::{ProseArtifact, TextSource},
};
fn response() -> Transcription {
    Transcription {
        complete: None,
        omissions: Vec::new(),
        duration: 5.0,
        provider: "fixture/v1".into(),
        language: Some("fr".into()),
        cues: vec![
            Cue {
                confidence: None,
                text: "café—tea".into(),
                start: 1.0,
                end: 2.0,
                speaker: None,
            },
            Cue {
                confidence: None,
                text: "hello".into(),
                start: 3.0,
                end: 4.0,
                speaker: Some("A".into()),
            },
        ],
    }
}
#[test]
fn prose_rules_map_utf8_offsets_to_whole_cues() {
    let doc = Document::from_snapshot(b"audio", response()).unwrap();
    let findings = lint_prose(
        &doc,
        &[common::rule(
            "omnicaliber/no-em-dash",
            serde_json::json!({}),
        )],
    )
    .unwrap();
    assert_eq!(findings.len(), 1);
    assert_eq!(doc.evidence(findings[0].span().clone())[0].cue.start, 1.0);
    assert!(doc.evidence(4..5).is_empty()); // Split the accented character.
    assert!(doc.evidence(11..12).is_empty()); // Synthetic separating space.
    assert_eq!(doc.evidence(0..doc.source().len()).len(), 2);
    assert_eq!(doc.provider(), "fixture/v1");
    assert_eq!(doc.language(), Some("fr"));
    assert_eq!(doc.duration(), 5.0);
    assert!(doc.comments().is_empty());
}
#[test]
fn rejects_bad_timing_but_accepts_overlap_and_silence() {
    for (start, end) in [
        (-1.0, 2.0),
        (2.0, 2.0),
        (3.0, 2.0),
        (1.0, 6.0),
        (f64::NAN, 2.0),
        (1.0, f64::INFINITY),
    ] {
        let mut input = response();
        input.cues[0].start = start;
        input.cues[0].end = end;
        assert!(Document::from_transcription(input).is_err());
    }
    let mut input = response();
    input.cues[1].start = 0.0;
    assert!(Document::from_transcription(input).is_err());
    let mut input = response();
    input.cues[1].start = 1.5;
    assert!(Document::from_transcription(input).is_ok());
    let mut input = response();
    input.cues.clear();
    assert_eq!(
        Document::from_transcription(input).unwrap().prose().words(),
        0
    );
    for duration in [-1.0, f64::NAN, f64::INFINITY] {
        let mut input = response();
        input.duration = duration;
        assert!(Document::from_transcription(input).is_err());
    }
    let mut input = response();
    input.cues[0].text = " ".into();
    assert!(Document::from_transcription(input).is_err());
}
#[test]
fn metadata_preserves_scopes_and_ignores_non_audio_streams() {
    let doc = Metadata::from_ffprobe_json(r#"{"format":{"tags":{"TITLE":"Recording"}},"streams":[{"index":0,"codec_type":"video"},{"index":2,"codec_type":"audio","tags":{"title":"Mic"}}]}"#).unwrap();
    assert_eq!(doc.streams.len(), 1);
    assert_eq!(doc.streams[0].index, 2);
    assert_eq!(doc.format.tags["TITLE"], "Recording");
    assert_eq!(doc.streams[0].tags["title"], "Mic");
    assert!(doc.streams[0].sample_rate.is_none());
    for json in ["{}", "not json", r#"{"format":{},"streams":[]}"#] {
        assert!(Metadata::from_ffprobe_json(json).is_err());
    }
}
#[cfg(unix)]
#[test]
fn command_adapters_handle_paths_arguments_and_failures() {
    use omnicaliber_core::audio::{CommandTranscriptProvider, Ffprobe, TranscriptProvider};
    let root = std::env::temp_dir().join(format!("audio-adapters-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let file = root.join("-audio $(false).wav");
    std::fs::write(&file, b"fixture").unwrap();
    let executable = root.join("provider command");
    let script = format!(
        "#!/bin/sh\n[ \"$1\" = '--input' ] && [ -f \"$2\" ] && [ \"$3\" = '--language' ] && [ \"$4\" = 'fr' ] || exit 8\ncat <<'JSON'\n{}\nJSON\n",
        serde_json::to_string(&response()).unwrap()
    );
    common::write_executable(&executable, &script);
    let provider: &dyn TranscriptProvider = &CommandTranscriptProvider::new(&executable);
    assert_eq!(
        provider.transcribe(&file, Some("fr")).unwrap().provider(),
        "fixture/v1"
    );
    assert!(
        provider
            .transcribe(&file, None)
            .unwrap_err()
            .contains("failed")
    );
    let document = provider.transcribe(&file, Some("fr")).unwrap();
    assert!(
        document
            .resolve_evidence(0..document.source().len())
            .is_ok()
    );
    let mutation = format!(
        "#!/bin/sh\nprintf changed > \"$2\"\ncat <<'JSON'\n{}\nJSON\n",
        serde_json::to_string(&response()).unwrap()
    );
    common::write_executable(&executable, &mutation);
    assert!(
        provider
            .transcribe(&file, None)
            .unwrap_err()
            .contains("snapshot changed")
    );
    common::write_executable(&executable, "#!/bin/sh\necho invalid\n");
    assert!(
        provider
            .transcribe(&file, None)
            .unwrap_err()
            .contains("invalid transcript JSON")
    );
    common::write_executable(
        &executable,
        "#!/bin/sh\n[ \"$1\" = '-v' ] && [ -f \"$7\" ] || exit 9\necho '{\"format\":{},\"streams\":[{\"index\":0,\"codec_type\":\"audio\"}]}'\n",
    );
    assert_eq!(
        Ffprobe::new(&executable)
            .inspect(&file)
            .unwrap()
            .streams
            .len(),
        1
    );
    assert!(Ffprobe::default().inspect(&root).is_err());
    assert!(
        CommandTranscriptProvider::new(root.join("missing"))
            .transcribe(&file, None)
            .is_err()
    );
    std::fs::remove_dir_all(root).unwrap();
}

/// Run one rule over audio bytes through `lint_file`, with the
/// `audio-transcript` extractor set to a `/bin/sh` script, or disabled.
#[cfg(unix)]
async fn lint_audio_rule(
    rule: &str,
    script: Option<&str>,
    cancel: &omnicaliber_core::cancellation::Cancellation,
) -> omnicaliber_core::execution::run_results::RunReport {
    use omnicaliber_core::{
        artifacts::structured::Selection,
        execution::views::{FileInput, FileRequest, HostServices, lint_file},
        extractors::ExtractorConfig,
        formats::Format,
    };
    let dir = tempfile::tempdir().unwrap();
    let extractor = script.map(|script| {
        let command = dir.path().join("transcribe");
        common::write_executable(&command, &format!("#!/bin/sh\n{script}\n"));
        serde_json::json!({"backend": "command", "command": command})
    });
    let config: ExtractorConfig =
        serde_json::from_value(serde_json::json!({"audio-transcript": extractor})).unwrap();
    let extractors = config
        .resolve(
            dir.path(),
            omnicaliber_core::extractors::ConfiguredPrograms::Allowed,
        )
        .unwrap();
    let rules = [common::rule(rule, serde_json::json!({}))];
    let selection = Selection::default().compile().unwrap();
    lint_file(
        FileRequest {
            format: Format::Audio,
            input: FileInput::Bytes(b"RIFF audio"),
            rules: &rules,
            selection: &selection,
            types: None,
            project: None,
            workers: None,
            left_out: &[],
            unread_is_reported: false,
            file_sets: None,
            linked: None,
        },
        HostServices {
            extractors: Some(&extractors),
            ..HostServices::default()
        },
        cancel,
    )
    .await
    .unwrap()
}

/// Run `omnicaliber/no-em-dash` over a provider that prints `transcript`.
#[cfg(unix)]
async fn lint_audio(
    transcript: &Transcription,
    stderr: &str,
    cancel: &omnicaliber_core::cancellation::Cancellation,
) -> omnicaliber_core::execution::run_results::RunReport {
    let script = format!(
        "[ \"$1\" = '--input' ] && [ -f \"$2\" ] || exit 8\n[ -n '{stderr}' ] && echo '{stderr}' >&2\ncat <<'JSON'\n{}\nJSON",
        serde_json::to_string(transcript).unwrap()
    );
    lint_audio_rule("omnicaliber/no-em-dash", Some(&script), cancel).await
}

/// `lint_file` runs prose rules over the configured transcript, locates
/// findings by cue time, and keeps every transcript gap beside them.
#[cfg(unix)]
#[tokio::test]
async fn lint_file_checks_audio_transcripts_and_retains_their_gaps() {
    use omnicaliber_core::{
        artifacts::{audio::Omission, evidence::Location},
        cancellation::Cancellation,
        execution::run_results::{Gate, OutcomeStatus},
    };
    let mut transcript = response();
    transcript.omissions.push(Omission {
        start: 2.0,
        end: 3.0,
        reason: "music".into(),
    });
    let report = lint_audio(&transcript, "model warning", &Cancellation::default()).await;
    let [artifact] = report.artifacts() else {
        panic!("expected one artifact: {report:?}");
    };
    assert!(artifact.failures().is_empty(), "{:?}", artifact.failures());
    let [finding] = artifact.findings() else {
        panic!("expected one finding: {:?}", artifact.findings());
    };
    assert_eq!(finding.derivations, ["audio-transcript"]);
    assert!(matches!(
        finding.primary().evidence.locations(),
        [Location::Audio { start, end, .. }] if *start == 1.0 && *end == 2.0
    ));
    let outcomes: Vec<_> = artifact
        .outcomes()
        .iter()
        .map(|outcome| (outcome.target.as_str(), outcome.status))
        .collect();
    assert_eq!(
        outcomes,
        [
            ("coverage", OutcomeStatus::Inconclusive),
            ("omission-0", OutcomeStatus::Inconclusive),
            ("diagnostic-0", OutcomeStatus::Failed),
        ]
    );
    assert!(
        artifact
            .outcomes()
            .iter()
            .all(|o| o.input == "audio-transcript")
    );
    assert_eq!(artifact.completed(), [""; 0]);
    assert_eq!(report.gate(), Gate::Error);
}

/// A transcript the provider declares complete, with no omissions or
/// diagnostics, supports a clean result.
#[cfg(unix)]
#[tokio::test]
async fn lint_file_completes_a_fully_covered_transcript() {
    use omnicaliber_core::{cancellation::Cancellation, execution::run_results::Gate};
    let mut transcript = response();
    transcript.complete = Some(true);
    transcript.cues[0].text = "café, tea".into();
    let report = lint_audio(&transcript, "", &Cancellation::default()).await;
    let [artifact] = report.artifacts() else {
        panic!("expected one artifact: {report:?}");
    };
    assert!(artifact.outcomes().is_empty(), "{:?}", artifact.outcomes());
    assert!(artifact.findings().is_empty());
    assert_eq!(artifact.completed().len(), 1);
    assert_eq!(report.gate(), Gate::Clean);
}

#[cfg(unix)]
#[tokio::test]
async fn cancelled_audio_transcription_fails_its_route() {
    use omnicaliber_core::cancellation::Cancellation;
    let cancel = Cancellation::default();
    cancel.cancel();
    let report = lint_audio(&response(), "", &cancel).await;
    let failures: Vec<_> = report
        .artifacts()
        .iter()
        .flat_map(omnicaliber_core::execution::run_results::ArtifactReport::failures)
        .map(|failure| failure.message.clone())
        .collect();
    let [message] = failures.as_slice() else {
        panic!("expected one failure: {failures:?}");
    };
    assert!(
        message.starts_with("audio -[audio-transcript]-> text: mapped-prose: "),
        "{message}"
    );
}

/// Cancelling a running provider kills it instead of waiting for its output.
#[cfg(unix)]
#[tokio::test]
async fn cancelling_a_running_transcription_stops_the_provider() {
    use omnicaliber_core::cancellation::Cancellation;
    let dir = tempfile::tempdir().unwrap();
    let started = dir.path().join("started");
    let cancel = Cancellation::default();
    let watcher = {
        let (cancel, started) = (cancel.clone(), started.clone());
        std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while !started.exists() && std::time::Instant::now() < deadline {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            cancel.cancel();
        })
    };
    let script = format!(": > '{}'\nexec sleep 30", started.display());
    let begun = std::time::Instant::now();
    let report = lint_audio_rule("omnicaliber/no-em-dash", Some(&script), &cancel).await;
    watcher.join().unwrap();
    assert!(begun.elapsed() < std::time::Duration::from_secs(20));
    let [artifact] = report.artifacts() else {
        panic!("expected one artifact: {report:?}");
    };
    let [failure] = artifact.failures() else {
        panic!("expected one failure: {:?}", artifact.failures());
    };
    assert!(
        failure.message.ends_with("cancelled"),
        "{}",
        failure.message
    );
    assert_eq!(artifact.completed(), [""; 0]);
}

/// Extracted text holds no suppression comments, so the finalizer alone
/// completes without a transcript, even when no extractor is configured.
#[cfg(unix)]
#[tokio::test]
async fn the_suppression_finalizer_alone_needs_no_transcript() {
    use omnicaliber_core::{cancellation::Cancellation, execution::run_results::Gate};
    for script in [None, Some("exit 9")] {
        let report = lint_audio_rule(
            "omnicaliber/unused-suppression",
            script,
            &Cancellation::default(),
        )
        .await;
        let [artifact] = report.artifacts() else {
            panic!("expected one artifact: {report:?}");
        };
        assert!(artifact.failures().is_empty(), "{:?}", artifact.failures());
        assert_eq!(artifact.completed().len(), 1);
        assert_eq!(report.gate(), Gate::Clean);
    }
}
