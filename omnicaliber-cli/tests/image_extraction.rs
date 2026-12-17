//! CLI backend selection and binary-input planning without paid requests.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "test fixtures")]
#[path = "../../tests/common/mod.rs"]
mod common;

use base64::Engine as _;
use std::{
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};

struct Fixture(PathBuf);
impl Fixture {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("lint-extraction-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    /// A planning run of the facet example with `extractors` declared.
    fn command(&self, extractors: &serde_json::Value) -> Command {
        self.command_with(&serde_json::json!({"extractors": extractors}))
    }
    /// A planning run of the facet example with `patch` merged over it.
    fn command_with(&self, patch: &serde_json::Value) -> Command {
        let workspace = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap();
        let config = common::config_file(
            &self.0,
            Some(&workspace.join("examples/conceptual-type-facet.json")),
            patch,
        );
        let mut command = Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        command.arg("check");
        command
            .current_dir(&self.0)
            .args([
                "--no-env-file",
                "--no-cache",
                "--plan",
                "--rule",
                "omnicaliber/image-visual-jev",
                "--config",
            ])
            .arg(config)
            .arg("--budget")
            .arg(workspace.join("examples/budget.json5"));
        command
    }
    fn adapter(&self, errors: &[&str]) -> PathBuf {
        let png = resvg::tiny_skia::Pixmap::new(2, 2)
            .unwrap()
            .encode_png()
            .unwrap();
        let encoded = base64::engine::general_purpose::STANDARD.encode(png);
        let errors = serde_json::to_string(errors).unwrap();
        let script = format!(
            r#"#!/bin/sh
[ "$1" = --format ] || exit 1
cat >/dev/null
if [ "$2" = pdf ]; then
  location='{{"kind":"pdf","page":1,"image":0}}'
else
  location='{{"kind":"docx","part":"word/document.xml","relationship":"image","occurrence":1}}'
fi
printf '%s\n' '{{"version":1,"method":"test extractor","coverage":"embedded_images","images":[{{"data_base64":"{encoded}","location":'"$location"'}}],"errors":{errors}}}'
"#
        );
        let path = self.0.join("extract");
        common::write_executable(&path, &script);
        path
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
#[test]
fn binary_stdin_uses_selected_backend_and_plans_classifier_and_visual_checks() {
    for format in ["pdf", "docx"] {
        let fixture = Fixture::new(format);
        let adapter = fixture.adapter(&[]);
        let backend = serde_json::json!({"backend": "command", "command": adapter});
        let mut child = fixture
            .command(&serde_json::json!({
                "pdf-embedded-images": backend,
                "docx-embedded-images": backend,
            }))
            .args(["--format", format, "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(b"captured binary container")
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let ledger: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(ledger["planning"], true);
        let rules: Vec<_> = ledger["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["context"]["rule_id"].as_str().unwrap())
            .collect();
        assert_eq!(rules, ["conceptual-type", "omnicaliber/image-visual-jev"]);
    }
}
#[test]
fn partial_extraction_failure_keeps_planning_and_exits_two() {
    let fixture = Fixture::new("partial");
    let adapter = fixture.adapter(&["image 2 is corrupt"]);
    let path = fixture.0.join("report.DOCX");
    std::fs::write(&path, b"container").unwrap();
    let output = fixture
        .command(&serde_json::json!({
            "docx-embedded-images": {"backend": "command", "command": adapter},
        }))
        .arg(path)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("image 2 is corrupt"));
    let ledger: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(ledger["entries"].as_array().unwrap().len(), 2);
}
#[test]
fn missing_poppler_is_an_input_error() {
    let fixture = Fixture::new("missing");
    let path = fixture.0.join("report.pdf");
    std::fs::write(&path, b"pdf").unwrap();
    let output = fixture
        .command(&serde_json::json!({
            "pdf-embedded-images": {"backend": "poppler", "command": fixture.0.join("missing-pdfimages")},
        }))
        .arg(path)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("cannot start pdfimages"));
}
#[test]
fn one_rule_reviews_embedded_figures_and_rendered_pages() {
    let fixture = Fixture::new("both-routes");
    let adapter = fixture.adapter(&[]);
    let image = fixture.0.join("page.png");
    std::fs::write(
        &image,
        resvg::tiny_skia::Pixmap::new(2, 2)
            .unwrap()
            .encode_png()
            .unwrap(),
    )
    .unwrap();
    let renderer = fixture.0.join("pdftoppm");
    common::write_executable(
        &renderer,
        &format!(
            "#!/bin/sh\nfor last; do :; done\ncp '{}' \"$last.png\"\n",
            image.display()
        ),
    );
    let pdf =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/pdf/mixed-pages.pdf");
    // Plan entries don't name their route, so count visual reviews per run:
    // one embedded figure, one review per rendered page, and both together.
    let reviews = |derivations: &[&str]| {
        let output = fixture
            .command_with(&serde_json::json!({
                "rules": {"omnicaliber/image-visual-jev": {"derivations": derivations}},
                "extractors": {
                    "pdf-embedded-images": {"backend": "command", "command": adapter},
                    "pdf-rendered-pages": {"backend": "poppler", "command": renderer},
                },
            }))
            .arg(&pdf)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let ledger: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        ledger["entries"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|entry| entry["context"]["rule_id"] == "omnicaliber/image-visual-jev")
            .count()
    };
    let figures = reviews(&["pdf-embedded-images"]);
    let pages = reviews(&["pdf-rendered-pages"]);
    assert_eq!((figures, pages), (1, 2));
    assert_eq!(
        reviews(&["pdf-embedded-images", "pdf-rendered-pages"]),
        figures + pages
    );
}

/// A `pdftoppm` stand-in that renders every page as one 2x2 PNG and appends
/// a line to `renders.log` per page, so tests can count extractions.
fn page_renderer(fixture: &Fixture) -> PathBuf {
    let image = fixture.0.join("page.png");
    std::fs::write(
        &image,
        resvg::tiny_skia::Pixmap::new(2, 2)
            .unwrap()
            .encode_png()
            .unwrap(),
    )
    .unwrap();
    let renderer = fixture.0.join("pdftoppm");
    common::write_executable(
        &renderer,
        &format!(
            "#!/bin/sh\necho page >> '{}'\nfor last; do :; done\ncp '{}' \"$last.png\"\n",
            fixture.0.join("renders.log").display(),
            image.display()
        ),
    );
    renderer
}

/// An OCR adapter that reads every image as the word `a—b`.
fn ocr_adapter(fixture: &Fixture) -> PathBuf {
    let recognition = serde_json::json!({
        "width": 2, "height": 2,
        "words": [{"text": "a—b", "bounds": {"x": 0, "y": 0, "width": 2, "height": 2}, "confidence": null, "line": 0}],
    });
    let path = fixture.0.join("ocr");
    common::write_executable(
        &path,
        &format!("#!/bin/sh\ncat >/dev/null\nprintf '%s\\n' '{recognition}'\n"),
    );
    path
}

fn mixed_pages() -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/pdf/mixed-pages.pdf")
}

#[test]
fn ocr_over_rendered_pages_traces_findings_to_their_page() {
    let fixture = Fixture::new("chained-ocr");
    let config = common::config_file(
        &fixture.0,
        None,
        &serde_json::json!({
            "rules": {"omnicaliber/no-em-dash": {
                "severity": "error",
                "derivations": ["pdf-rendered-pages", "image-ocr"],
            }},
            "extractors": {
                "pdf-rendered-pages": {"backend": "poppler", "command": page_renderer(&fixture)},
                "image-ocr": {"backend": "command", "command": ocr_adapter(&fixture)},
            },
        }),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
        .arg("check")
        .args([
            "--no-env-file",
            "--rule",
            "omnicaliber/no-em-dash",
            "--output-format",
            "json",
            "--config",
        ])
        .arg(config)
        .arg(mixed_pages())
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
    assert_eq!(findings.len(), 2, "one finding per rendered page: {report}");
    for (page, finding) in (1..).zip(&findings) {
        assert_eq!(
            finding["derivations"],
            serde_json::json!(["pdf-rendered-pages", "image-ocr"])
        );
        // Hop one: the word box in the page image. Hop two: the page in the PDF.
        assert!(
            finding["fragments"][0]["evidence"]["locations"]
                .as_array()
                .is_some_and(|locations| !locations.is_empty()),
            "{finding}"
        );
        assert_eq!(finding["origin"]["location"]["page"], page, "{finding}");
        assert_eq!(finding["origin"]["coverage"], "rendered_pages", "{finding}");
    }
}

#[test]
fn pixel_and_ocr_rules_share_one_rendering() {
    let fixture = Fixture::new("shared-rendering");
    let renderer = page_renderer(&fixture);
    let ocr = ocr_adapter(&fixture);
    let output = fixture
        .command_with(&serde_json::json!({
            "rules": {
                "omnicaliber/image-visual-jev": {"derivations": ["pdf-rendered-pages"]},
                "omnicaliber/no-em-dash": {"derivations": ["pdf-rendered-pages", "image-ocr"]},
            },
            "extractors": {
                "pdf-rendered-pages": {"backend": "poppler", "command": renderer},
                "image-ocr": {"backend": "command", "command": ocr},
            },
        }))
        .args(["--rule", "omnicaliber/no-em-dash"])
        .arg(mixed_pages())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let ledger: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let reviews = ledger["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["context"]["rule_id"] == "omnicaliber/image-visual-jev")
        .count();
    assert_eq!(reviews, 2, "the pixel rule reviews both pages: {ledger}");
    let renders = std::fs::read_to_string(fixture.0.join("renders.log")).unwrap();
    assert_eq!(renders.lines().count(), 2, "each of two pages renders once");
}

#[test]
fn a_missing_ocr_extractor_fails_only_the_ocr_route() {
    let fixture = Fixture::new("missing-ocr");
    let output = fixture
        .command_with(&serde_json::json!({
            "rules": {
                "omnicaliber/image-visual-jev": {"derivations": ["pdf-rendered-pages"]},
                "omnicaliber/no-em-dash": {"derivations": ["pdf-rendered-pages", "image-ocr"]},
            },
            "extractors": {
                "pdf-rendered-pages": {"backend": "poppler", "command": page_renderer(&fixture)},
                "image-ocr": null,
            },
        }))
        .args(["--rule", "omnicaliber/no-em-dash"])
        .arg(mixed_pages())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{stderr}");
    assert!(
        stderr.contains(
            "pdf -[pdf-rendered-pages]-> image -[image-ocr]-> text: mapped-prose unavailable: no extractor is configured for image-ocr"
        ),
        "{stderr}"
    );
    let ledger: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let reviews = ledger["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["context"]["rule_id"] == "omnicaliber/image-visual-jev")
        .count();
    assert_eq!(reviews, 2, "pixel review still plans both pages: {ledger}");
}

#[tokio::test]
async fn rule_coverage_requires_an_eligible_image() {
    let fixture = Fixture::new("coverage");
    let adapter = fixture.adapter(&[]);
    let id = "omnicaliber/no-em-dash";
    let config = common::config_file(
        &fixture.0,
        None,
        &serde_json::json!({
            "rules": {id: {
                "severity": "error",
                "derivations": ["pdf-embedded-images", "image-ocr"],
            }},
            "extractors": {
                "pdf-embedded-images": {"backend": "command", "command": adapter},
                "image-ocr": {"backend": "command", "command": ocr_adapter(&fixture)},
            },
        }),
    );
    for (status, code) in [("checked", 1), ("empty", 0)] {
        if code == 0 {
            common::write_executable(
                &adapter,
                r#"#!/bin/sh
cat >/dev/null
echo '{"version":1,"method":"test extractor","coverage":"embedded_images","images":[],"errors":[]}'
"#,
            );
        }
        let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        command.arg("check");
        command
            .args([
                "--no-env-file",
                "--rule-coverage",
                "--rule",
                id,
                "--output-format",
                "json",
                "--config",
            ])
            .arg(&config)
            .arg(mixed_pages())
            .kill_on_drop(true);
        let output = tokio::time::timeout(std::time::Duration::from_secs(30), command.output())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(output.status.code(), Some(code), "{output:?}");
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["rule_coverage"][id]["status"], status, "{report}");
    }
}
