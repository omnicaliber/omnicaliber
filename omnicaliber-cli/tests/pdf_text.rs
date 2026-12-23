//! PDF native-text provenance, partial coverage, and CLI composition.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
#[path = "../../tests/common/mod.rs"]
mod common;

use omnicaliber_core::artifacts::{
    evidence::Location,
    pdf::text::Document,
    text::{ProseArtifact, TextSource},
};
use std::{path::Path, process::Command};

#[cfg(unix)]
struct TestDir(std::path::PathBuf);
#[cfg(unix)]
impl TestDir {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "lint-pdf-text-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
#[cfg(unix)]
impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const WORDS: &str = r#"<flow><block><line><word xMin="10" yMin="20" xMax="50" yMax="35">{{date}}</word><word xMin="55" yMin="20" xMax="120" yMax="35">café</word></line><line><word xMin="10" yMin="40" xMax="90" yMax="55">&amp; finish.</word></line></block></flow>"#;
fn bbox(pages: &[&str]) -> String {
    use std::fmt::Write as _;
    let mut output = String::from("<!DOCTYPE html><html><body><doc>");
    for body in pages {
        write!(output, r#"<page width="612" height="792">{body}</page>"#).unwrap();
    }
    output.push_str("</doc></body></html>");
    output
}

#[test]
#[allow(
    clippy::float_cmp,
    reason = "coordinates are preserved verbatim, not computed"
)]
fn native_words_preserve_unicode_line_breaks_and_original_page_evidence() {
    let extracted =
        Document::from_bbox(b"original PDF bytes", &bbox(&[WORDS, WORDS]), &[0, 0]).unwrap();
    assert_eq!(extracted.errors, [""; 0]);
    let document = extracted.document;
    assert!(
        document
            .source()
            .contains("{{date}} café\n& finish.\n\n{{date}} café")
    );
    let start = document.source().rfind("café").unwrap();
    let evidence = document
        .resolve_evidence(start..start + "café".len())
        .unwrap();
    assert!(
        matches!(evidence.locations(), [Location::PdfText { page: 2, bounds, page_size }]
        if *bounds == [55.0,20.0,120.0,35.0] && *page_size == [612.0,792.0])
    );
    let json = serde_json::to_value(evidence).unwrap();
    assert_eq!(json["representation"]["kind"], "PdfText");
    assert_ne!(
        json["representation"]["original"],
        json["representation"]["analysis"]
    );
    assert_eq!(
        document.prose_replacements(&[(start..start + 5, "coffee")]),
        vec![None]
    );
    assert!(document.resolve_evidence(start + 4..start + 5).is_err());
}

#[test]
fn unusable_pages_are_errors_without_losing_valid_pages() {
    let bad_mapping = WORDS.replace("café", "\u{fffd}");
    let invalid_box = WORDS.replace("xMax=\"50\"", "xMax=\"NaN\"");
    for bad in ["", &bad_mapping, &invalid_box] {
        let extracted = Document::from_bbox(b"pdf", &bbox(&[bad, WORDS]), &[0, 0]).unwrap();
        assert_eq!(extracted.errors.len(), 1);
        assert!(extracted.errors[0].contains("page 1"));
        assert!(extracted.document.words().iter().all(|word| word.page == 2));
        assert!(
            !common::lint_prose(
                &extracted.document,
                &[common::rule(
                    "omnicaliber/prose-placeholder",
                    serde_json::json!({})
                )]
            )
            .unwrap()
            .is_empty()
        );
    }
    let empty = Document::from_bbox(b"pdf", &bbox(&[""]), &[0]).unwrap();
    assert!(empty.errors[0].contains("OCR was not performed"));
    assert!(
        common::lint_prose(
            &empty.document,
            &[common::rule(
                "omnicaliber/prose-placeholder",
                serde_json::json!({})
            )]
        )
        .unwrap()
        .is_empty()
    );
}

#[test]
fn extraction_requires_a_complete_page_inventory() {
    assert!(Document::from_bbox(b"pdf", "broken", &[0]).is_err());
    assert!(Document::from_bbox(b"pdf", &bbox(&[WORDS]), &[0, 0]).is_err());
    assert!(Document::from_bbox(b"pdf", &bbox(&[]), &[]).is_err());
}

fn example(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../examples/pdf")
        .join(name)
}

/// The publication example with `pdf-text` running `backend`.
#[cfg(unix)]
fn pdf_text_config(directory: &Path, backend: &Path) -> std::path::PathBuf {
    common::config_file(
        directory,
        Some(&example("publication.json")),
        &serde_json::json!({"extractors": {"pdf-text": {"backend": "poppler", "command": backend}}}),
    )
}

#[cfg(unix)]
fn command(directory: &Path, body: &str) -> std::path::PathBuf {
    let path = directory.join("pdftotext");
    common::write_executable(&path, &format!("#!/bin/sh\ncat >/dev/null\n{body}\n"));
    path
}

#[cfg(unix)]
#[test]
fn cli_composes_prose_and_native_redaction_findings_with_pdf_locations() {
    let directory = TestDir::new();
    let xml = bbox(&[WORDS]);
    let backend = command(directory.path(), &format!("cat <<'OUTPUT'\n{xml}\nOUTPUT"));
    let config = pdf_text_config(directory.path(), &backend);
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .arg("--config")
        .arg(config)
        .args([
            "--no-env-file",
            "--rule",
            "omnicaliber/pdf-covered-text,omnicaliber/prose-placeholder",
            "--output-format",
            "json",
        ])
        .arg(example("unsafe-redaction.pdf"))
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let findings: Vec<_> = report["artifacts"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|artifact| artifact["findings"].as_array().unwrap())
        .collect();
    for rule in [
        "omnicaliber/pdf-covered-text",
        "omnicaliber/prose-placeholder",
    ] {
        let finding = findings.iter().find(|f| f["rule_id"] == rule).unwrap();
        let derivations = if rule == "omnicaliber/prose-placeholder" {
            serde_json::json!(["pdf-text"])
        } else {
            serde_json::Value::Null
        };
        assert_eq!(finding["derivations"], derivations, "{rule}");
        assert!(finding.get("span").is_none());
        assert!(finding.get("line").is_none());
        assert!(finding.get("fingerprint").is_none());
        assert!(
            finding["fragments"][0]["evidence"]["locations"]
                .as_array()
                .is_some_and(|a| !a.is_empty())
        );
    }
    let verbose = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .arg("--config")
        .arg(pdf_text_config(directory.path(), &backend))
        .args([
            "--no-env-file",
            "--verbose",
            "--rule",
            "omnicaliber/prose-placeholder",
        ])
        .arg(example("unsafe-redaction.pdf"))
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&verbose.stdout);
    assert!(text.contains("producer: builtin; via pdf-text"), "{text}");
    let readable = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .arg("--config")
        .arg(pdf_text_config(directory.path(), &backend))
        .args(["--no-env-file", "--rule", "omnicaliber/prose-placeholder"])
        .arg(example("unsafe-redaction.pdf"))
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&readable.stdout);
    assert!(text.contains(": page 1, within ["), "{text}");
    assert!(!text.contains("UTF-8 bytes"), "{text}");
}

#[cfg(unix)]
#[test]
fn cli_reports_extraction_warnings_and_keeps_independent_findings() {
    let directory = TestDir::new();
    for body in [
        format!(
            "cat <<'OUTPUT'\n{}\nOUTPUT\necho 'font mapping warning' >&2",
            bbox(&[WORDS])
        ),
        "echo 'broken extraction' >&2; exit 1".into(),
        format!("cat <<'OUTPUT'\n{}\nOUTPUT", bbox(&[""])),
    ] {
        let backend = command(directory.path(), &body);
        let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg("check")
            .arg("--config")
            .arg(pdf_text_config(directory.path(), &backend))
            .args([
                "--no-env-file",
                "--rule",
                "omnicaliber/pdf-covered-text,omnicaliber/prose-placeholder",
            ])
            .arg(example("unsafe-redaction.pdf"))
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&output.stdout).contains("omnicaliber/pdf-covered-text"));
        assert_ne!(output.stderr.len(), 0);
    }
}

#[cfg(unix)]
#[test]
fn native_checks_do_not_invoke_the_text_backend() {
    let directory = TestDir::new();
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .arg("--config")
        .arg(pdf_text_config(
            directory.path(),
            &directory.path().join("missing"),
        ))
        .args(["--no-env-file", "--rule", "omnicaliber/pdf-covered-text"])
        .arg(example("unsafe-redaction.pdf"))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
}

#[test]
#[ignore = "requires installed Poppler pdftotext and pdftoppm"]
fn real_poppler_examples_recover_hidden_text_and_preserve_rendered_page_identity() {
    use omnicaliber_core::image_extraction::{
        Coverage, Format, ImageExtractor as _, Location, PdfPages,
    };
    let backend = omnicaliber_core::pdf_text::Poppler::default();
    let unsafe_bytes = std::fs::read(example("unsafe-redaction.pdf")).unwrap();
    let unsafe_text = backend.extract(&unsafe_bytes).unwrap();
    assert!(unsafe_text.errors.is_empty(), "{:?}", unsafe_text.errors);
    assert!(
        unsafe_text
            .document
            .source()
            .contains("CONFIDENTIAL account 1234-5678")
    );
    let removed = backend
        .extract(&std::fs::read(example("removed-text.pdf")).unwrap())
        .unwrap();
    assert_eq!(removed.errors, [""; 0]);
    assert!(!removed.document.source().contains("CONFIDENTIAL"));
    let mixed = backend
        .extract(&std::fs::read(example("mixed-pages.pdf")).unwrap())
        .unwrap();
    assert_eq!(mixed.errors.len(), 1);
    assert!(mixed.document.source().contains("{{announcement}}"));
    let rotated = backend
        .extract(&std::fs::read(example("rotated.pdf")).unwrap())
        .unwrap();
    assert_eq!(rotated.errors, [""; 0]);
    let word = &rotated.document.words()[0];
    assert!((word.page_size[0] - 792.0).abs() < f64::EPSILON);
    assert!((word.page_size[1] - 612.0).abs() < f64::EPSILON);
    assert!(word.bounds[0] > 612.0 && word.bounds[2] < 792.0);
    let columns = backend
        .extract(&std::fs::read(example("two-columns.pdf")).unwrap())
        .unwrap();
    assert_eq!(columns.errors, [""; 0]);
    assert!(
        columns
            .document
            .source()
            .contains("Left column starts here.")
    );
    assert!(
        columns
            .document
            .source()
            .contains("Right column starts here.")
    );
    let pages = PdfPages::new("pdftoppm")
        .extract(&unsafe_bytes, Format::Pdf)
        .unwrap();
    assert_eq!(pages.errors, [""; 0]);
    assert_eq!(pages.coverage, Coverage::RenderedPages);
    assert_eq!(pages.images.len(), 1);
    assert_eq!(pages.images[0].location, Location::PdfPage { page: 1 });
    let image = omnicaliber_core::visual::Image::from_png(pages.images[0].png.clone()).unwrap();
    assert_eq!(image.dimensions().1, 1568);
}

#[cfg(unix)]
#[test]
fn page_render_failure_preserves_other_pages_without_reusing_stale_pixels() {
    use omnicaliber_core::image_extraction::{Format, ImageExtractor as _, Location, PdfPages};
    let directory = TestDir::new();
    let png = resvg::tiny_skia::Pixmap::new(2, 2)
        .unwrap()
        .encode_png()
        .unwrap();
    let image = directory.path().join("fixture.png");
    std::fs::write(&image, png).unwrap();
    let renderer = directory.path().join("render");
    common::write_executable(
        &renderer,
        &format!(
            "#!/bin/sh\nif [ \"$2\" = 2 ]; then echo 'page two failed' >&2; exit 1; fi\nfor last; do :; done\ncp '{}' \"$last.png\"\n",
            image.display()
        ),
    );
    let bytes = std::fs::read(example("mixed-pages.pdf")).unwrap();
    let extracted = PdfPages::new(&renderer)
        .extract(&bytes, Format::Pdf)
        .unwrap();
    assert_eq!(extracted.images.len(), 1);
    assert_eq!(extracted.images[0].location, Location::PdfPage { page: 1 });
    assert_eq!(extracted.errors.len(), 1);
    assert!(extracted.errors[0].contains("page 2"));
    assert!(extracted.errors[0].contains("page two failed"));
}

#[cfg(unix)]
#[test]
fn whole_page_visual_planning_uses_rendered_pages_without_native_text_extraction() {
    let directory = TestDir::new();
    let image = directory.path().join("page.png");
    std::fs::write(
        &image,
        resvg::tiny_skia::Pixmap::new(2, 2)
            .unwrap()
            .encode_png()
            .unwrap(),
    )
    .unwrap();
    let renderer = directory.path().join("render");
    common::write_executable(
        &renderer,
        &format!(
            "#!/bin/sh\nfor last; do :; done\ncp '{}' \"$last.png\"\n",
            image.display()
        ),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .args(["--no-env-file", "--no-cache", "--plan", "--budget"])
        .arg(example("../budget.json5"))
        .arg("--config")
        .arg(common::config_file(
            directory.path(),
            Some(&example("visual.json")),
            &serde_json::json!({
                "extractors": {
                    "pdf-rendered-pages": {"backend": "poppler", "command": renderer},
                    "pdf-text": {"backend": "poppler", "command": directory.path().join("missing")},
                },
            }),
        ))
        .args(["--rule", "omnicaliber/image-visual-decision-model"])
        .arg(example("mixed-pages.pdf"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let plan: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(plan["planning"], true);
    assert_eq!(plan["entries"].as_array().unwrap().len(), 2);
    assert!(
        plan["entries"]
            .as_array()
            .unwrap()
            .iter()
            .all(|entry| entry["context"]["rule_id"] == "omnicaliber/image-visual-decision-model")
    );
}
