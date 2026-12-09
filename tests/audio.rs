//! Audio metadata and transcript provider contracts.
#![allow(
    clippy::unwrap_used,
    clippy::float_cmp,
    reason = "test fixtures and exact preservation of supplied timestamps"
)]
mod common;

use omnicaliber_core::{
    artifacts::{
        audio::{Cue, Document, Metadata, Transcription},
        text::{ProseArtifact, TextSource},
    },
    rules::lint_prose,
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
    let doc = Document::from_transcription(response()).unwrap();
    let findings = lint_prose(
        &doc,
        &[common::rule(
            "omnicaliber/no-em-dash",
            serde_json::json!({}),
        )],
    )
    .unwrap();
    assert_eq!(findings.len(), 1);
    assert_eq!(doc.evidence(findings[0].span.clone())[0].cue.start, 1.0);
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
    use std::os::unix::fs::PermissionsExt;
    let root = std::env::temp_dir().join(format!("audio-adapters-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let file = root.join("-audio $(false).wav");
    std::fs::write(&file, b"fixture").unwrap();
    let executable = root.join("provider command");
    let script = format!(
        "#!/bin/sh\n[ \"$1\" = '--input' ] && [ -f \"$2\" ] && [ \"$3\" = '--language' ] && [ \"$4\" = 'fr' ] || exit 8\ncat <<'JSON'\n{}\nJSON\n",
        serde_json::to_string(&response()).unwrap()
    );
    std::fs::write(&executable, script).unwrap();
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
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
    std::fs::write(&executable, mutation).unwrap();
    assert!(
        provider
            .transcribe(&file, None)
            .unwrap_err()
            .contains("snapshot changed")
    );
    std::fs::write(&executable, "#!/bin/sh\necho invalid\n").unwrap();
    assert!(
        provider
            .transcribe(&file, None)
            .unwrap_err()
            .contains("invalid transcript JSON")
    );
    std::fs::write(&executable, "#!/bin/sh\n[ \"$1\" = '-v' ] && [ -f \"$7\" ] || exit 9\necho '{\"format\":{},\"streams\":[{\"index\":0,\"codec_type\":\"audio\"}]}'\n").unwrap();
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
