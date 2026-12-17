//! OCR replacement contracts, independent of Tesseract's TSV format.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
#[path = "../../tests/common/mod.rs"]
mod common;

use omnicaliber_core::{
    artifacts::image::{BoundingBox, Document, Recognition, RecognizedWord},
    ocr::OcrBackend,
};

fn recognition() -> Recognition {
    Recognition {
        width: 200,
        height: 100,
        words: vec![RecognizedWord {
            text: "café—tea".into(),
            bounds: BoundingBox {
                x: 10,
                y: 20,
                width: 80,
                height: 15,
            },
            confidence: None,
            line: 0,
        }],
    }
}
struct InMemoryBackend;
impl OcrBackend for InMemoryBackend {
    fn recognize(&self, image: &[u8], language: &str) -> Result<Document, String> {
        if language != "fra" {
            return Err("unsupported language".into());
        }
        Document::from_recognition(recognition())?.with_snapshot(image, "in-memory fixture")
    }
}
#[test]
fn replacement_backend_reuses_prose_rules_and_image_evidence() {
    let backend: &dyn OcrBackend = &InMemoryBackend;
    let document = backend
        .recognize(b"host-specific image representation", "fra")
        .unwrap();
    let findings = common::raw_prose(
        &document,
        &[common::rule(
            "omnicaliber/no-em-dash",
            serde_json::json!({}),
        )],
    );
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].span, 5..8);
    let evidence = document.evidence(findings[0].span.clone());
    assert_eq!(evidence[0].bounds.x, 10);
    assert!(evidence[0].confidence.is_none());
    let mut output = Vec::new();
    omnicaliber_core::reporting::write_image_finding(
        &mut output,
        "image.png",
        &document,
        omnicaliber_core::severity::Severity::Info,
        &findings[0],
    )
    .unwrap();
    assert!(
        String::from_utf8(output)
            .unwrap()
            .contains("OCR confidence=unavailable")
    );
    assert!(backend.recognize(b"", "unknown").is_err());
}
#[test]
fn normalized_evidence_is_validated_for_every_backend() {
    for score in [f64::NAN, f64::INFINITY, -1.0, 100.1] {
        let mut result = recognition();
        result.words[0].confidence = Some(score);
        assert!(Document::from_recognition(result).is_err());
    }
    let mut result = recognition();
    result.words[0].bounds.x = 199;
    assert!(Document::from_recognition(result).is_err());
    let mut result = recognition();
    result.words[0].text = " ".into();
    assert!(Document::from_recognition(result).is_err());
    let mut result = recognition();
    result.width = 0;
    assert!(Document::from_recognition(result).is_err());
}

#[cfg(unix)]
#[test]
fn command_backend_is_selectable_from_cli() {
    use omnicaliber_core::ocr::CommandBackend;
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let root = std::env::temp_dir().join(format!("lint-ocr-command-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let executable = root.join("custom ocr");
    let script = format!(
        "#!/bin/sh\n[ \"$1\" = '--language' ] && [ \"$2\" = 'fra' ] || exit 9\n/bin/cat >/dev/null\n/bin/cat <<'JSON'\n{}\nJSON\n",
        serde_json::to_string(&recognition()).unwrap()
    );
    common::write_executable(&executable, &script);
    let bytes = b"\x89PNG\r\n\x1a\n";
    let mut child = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .current_dir(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .unwrap(),
        )
        .arg("--config")
        .arg(common::config_file(
            &root,
            None,
            &serde_json::json!({
                "rules": {"omnicaliber/no-em-dash": {"severity": "error"}},
                "extractors": {"image-ocr": {
                    "backend": "command", "command": &executable, "language": "fra",
                }},
            }),
        ))
        .args(["--format", "image", "-"])
        .env("PATH", root.join("no-tesseract"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(bytes).unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("omnicaliber/no-em-dash"));
    assert!(stdout.contains("pixels x=10 y=20 width=80 height=15"));
    let backend = CommandBackend::new(&executable);
    assert!(
        backend
            .recognize(bytes, "eng")
            .unwrap_err()
            .contains("OCR command failed")
    );
    common::write_executable(
        &executable,
        "#!/bin/sh\n/bin/cat >/dev/null\necho not-json\n",
    );
    assert!(
        backend
            .recognize(bytes, "fra")
            .unwrap_err()
            .contains("invalid OCR JSON")
    );
    std::fs::remove_dir_all(root).unwrap();
}
