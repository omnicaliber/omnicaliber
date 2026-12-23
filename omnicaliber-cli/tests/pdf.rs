//! Native PDF geometry, policy, and CLI regression coverage.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
#[path = "../../tests/common/mod.rs"]
mod common;

use omnicaliber_core::{artifacts::pdf::Document, config::Config};
use rules_standard::evaluation::pdf::PdfRule;
use std::{
    fmt::Write as _,
    io::Write as _,
    process::{Command, Stdio},
};

const TEXT: &str = "BT /F1 12 Tf 1 0 0 1 72 72 Tm (SECRET) Tj ET";
const COVER: &str = "0 g 65 65 100 25 re f";

fn stream(content: &str) -> String {
    format!(
        "<< /Length {} >>\nstream\n{content}\nendstream",
        content.len()
    )
}

fn fixture(case: &str) -> Vec<u8> {
    let content = match case {
        "background" => format!("{COVER} {TEXT}"),
        "transparent" => format!("{TEXT} /GS1 gs {COVER}"),
        "outline" => format!("{TEXT} 65 65 100 25 re S"),
        "applied" | "blank" => COVER.into(),
        "annotation" | "attachment" | "inline-attachment" | "title" | "utf16-title"
        | "utf16-blank" | "encrypted" => TEXT.into(),
        "clipped" => format!("{TEXT} q 0 0 20 20 re W n {COVER} Q"),
        "triangle" => format!("{TEXT} 0 g 65 65 m 165 65 l 165 90 l h f"),
        "transformed" => format!("q 0 1 -1 0 250 0 cm {TEXT} {COVER} Q"),
        "form" | "form-no-bbox" | "form-bad-bbox" => format!("{TEXT} /Fm1 Do"),
        "unsupported-font" | "unsupported-font-blank-title" => {
            "BT /Missing 12 Tf 72 72 Td (SECRET) Tj ET".into()
        }
        _ => format!("{TEXT} {COVER}"),
    };
    let annotation = if case == "annotation" {
        " /Annots [8 0 R]"
    } else if case == "bad-redaction-with-attachment" {
        " /Annots [<< /Subtype /Redact >> << /Subtype /FileAttachment >>]"
    } else {
        ""
    };
    let rotation = if case == "rotated" { " /Rotate 90" } else { "" };
    let title = match case {
        "title" | "unsupported-font-blank-title" => "()",
        "utf16-title" => "<FEFF00480069>",
        "utf16-blank" => "<FEFF00200020>",
        _ => "(Test)",
    };
    let eighth = match case {
        "annotation" => "<< /Type /Annot /Subtype /Redact /Rect [65 65 165 90] >>".into(),
        "attachment" => "<< /Type /EmbeddedFile /Length 6 >>\nstream\nSECRET\nendstream".into(),
        "form" => format!("<< /Type /XObject /Subtype /Form /BBox [0 0 300 300] /Length {} >>\nstream\n{COVER}\nendstream", COVER.len()),
        "inline-attachment" => stream("SECRET"),
        "form-no-bbox" => format!("<< /Subtype /Form /Length {} >>\nstream\n{COVER}\nendstream", COVER.len()),
        "form-bad-bbox" => format!("<< /Subtype /Form /BBox [0 0 300] /Length {} >>\nstream\n{COVER}\nendstream", COVER.len()),
        "encrypted" => "<< /Filter /Standard /V 1 /R 2 /Length 40 /P -4 /O <0000000000000000000000000000000000000000000000000000000000000000> /U <0000000000000000000000000000000000000000000000000000000000000000> >>".into(),
        _ => "null".into(),
    };
    let content_stream = if case == "filtered" {
        let mut hex = String::new();
        for byte in content.bytes() {
            write!(hex, "{byte:02X}").unwrap();
        }
        hex.push('>');
        format!(
            "<< /Length {} /Filter /ASCIIHexDecode >>\nstream\n{hex}\nendstream",
            hex.len()
        )
    } else {
        stream(&content)
    };
    let objects = [
        if case == "inline-attachment" {
            "<< /Type /Catalog /Pages 2 0 R /Names << /EmbeddedFiles << /Names [(file) << /Type /Filespec /F (file) /EF << /F 8 0 R >> >>] >> >> >>".into()
        } else {
            "<< /Type /Catalog /Pages 2 0 R >>".into()
        },
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Resources << /Font << /F1 4 0 R >> /ExtGState << /GS1 7 0 R >> /XObject << /Fm1 8 0 R >> >> /Contents 5 0 R{annotation}{rotation} >>"
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        content_stream,
        format!("<< /Title {title} >>"),
        "<< /Type /ExtGState /ca 0.5 >>".into(),
        eighth,
    ];
    assemble(&objects, case == "encrypted")
}

fn assemble(objects: &[String], encrypted: bool) -> Vec<u8> {
    let size = objects.len() + 1;
    let mut source = String::from("%PDF-1.7\n");
    let mut offsets = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        offsets.push(source.len());
        writeln!(source, "{} 0 obj\n{object}\nendobj", index + 1).unwrap();
    }
    let xref = source.len();
    writeln!(source, "xref\n0 {size}\n0000000000 65535 f ").unwrap();
    for offset in offsets {
        writeln!(source, "{offset:010} 00000 n ").unwrap();
    }
    let encrypt = if encrypted {
        " /Encrypt 8 0 R /ID [<00000000000000000000000000000000><00000000000000000000000000000000>]"
    } else {
        ""
    };
    write!(
        source,
        "trailer\n<< /Size {size} /Root 1 0 R /Info 6 0 R{encrypt} >>\nstartxref\n{xref}\n%%EOF\n"
    )
    .unwrap();
    source.into_bytes()
}

#[test]
fn pdf_configuration_selects_all_rules_and_rejects_options() {
    let config: Config =
        serde_json::from_str(include_str!("../../examples/pdf.lint.json")).unwrap();
    assert_eq!(config.select(common::registry(), &[]).unwrap().len(), 4);
    let bad: Config = serde_json::from_str(
        r#"{"rules":{"omnicaliber/pdf-covered-text":{"options": {"max_per_1000_words":1}}}}"#,
    )
    .unwrap();
    assert!(bad.select(common::registry(), &[]).is_err());
}

#[test]
fn invalid_and_encrypted_pdfs_are_errors() {
    assert!(Document::parse(b"not a PDF").is_err());
    assert!(Document::parse(&fixture("encrypted")).is_err());
    assert!(Document::parse(&fixture("unsupported-font")).is_err());
}

#[test]
fn native_pdf_geometry_and_policies() {
    for (case, expected) in [
        ("covered", vec!["omnicaliber/pdf-covered-text"]),
        ("background", vec![]),
        ("transparent", vec![]),
        ("outline", vec![]),
        ("applied", vec![]),
        ("clipped", vec![]),
        ("triangle", vec![]),
        ("annotation", vec!["omnicaliber/pdf-unapplied-redaction"]),
        ("attachment", vec!["omnicaliber/pdf-no-embedded-files"]),
        (
            "inline-attachment",
            vec!["omnicaliber/pdf-no-embedded-files"],
        ),
        ("title", vec!["omnicaliber/pdf-title-required"]),
        ("utf16-title", vec![]),
        ("utf16-blank", vec!["omnicaliber/pdf-title-required"]),
        ("rotated", vec!["omnicaliber/pdf-covered-text"]),
        ("transformed", vec!["omnicaliber/pdf-covered-text"]),
        ("filtered", vec!["omnicaliber/pdf-covered-text"]),
        ("form", vec!["omnicaliber/pdf-covered-text"]),
    ] {
        let doc = Document::parse(&fixture(case)).unwrap();
        let mut rules: Vec<_> = PdfRule::ALL
            .into_iter()
            .map(|rule| common::rule(rule.id(), serde_json::json!({})))
            .collect();
        rules.push(common::rule(
            "omnicaliber/pdf-covered-text",
            serde_json::json!({}),
        ));
        let findings = common::lint_pdf(&doc, &rules).unwrap();
        assert_eq!(
            findings
                .iter()
                .map(|f| f.rule_id.as_str())
                .collect::<Vec<_>>(),
            expected,
            "{case}"
        );
        assert!(findings.iter().all(|f| !f.message.contains("SECRET")));
        assert!(
            common::lint_pdf(
                &doc,
                &[common::rule(
                    "omnicaliber/no-em-dash",
                    serde_json::json!({})
                )]
            )
            .is_err()
        );
    }
}

#[test]
fn pdf_cli_requires_no_python_or_external_tools() {
    let root = std::env::temp_dir().join(format!("lint-native-pdf-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let file = root.join("input.PDF");
    let bytes = fixture("covered");
    std::fs::write(&file, &bytes).unwrap();
    let command = || {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_omnicaliber"));
        cmd.arg("check");
        cmd.current_dir(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .unwrap(),
        )
        .args(["--config", "examples/pdf.lint.json", "--no-env-file"])
        .env("PATH", "")
        .env("OMNICALIBER_PDF_PYTHON", "/nonexistent/python");
        cmd
    };
    let result = command().arg(&file).output().unwrap();
    assert_eq!(
        result.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(String::from_utf8_lossy(&result.stdout).contains("omnicaliber/pdf-covered-text"));
    assert!(!String::from_utf8_lossy(&result.stdout).contains("SECRET"));
    let mut child = command()
        .args(["--format", "pdf", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(&bytes).unwrap();
    assert_eq!(child.wait_with_output().unwrap().status.code(), Some(1));
    let rejected = command()
        .arg("--write-baseline")
        .arg(root.join("baseline.json"))
        .arg(&file)
        .output()
        .unwrap();
    assert_eq!(rejected.status.code(), Some(2));
    assert!(!root.join("baseline.json").exists());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn malformed_forms_are_errors() {
    for case in ["form-no-bbox", "form-bad-bbox"] {
        let error = Document::parse(&fixture(case)).unwrap_err();
        assert!(error.contains("BBox"), "{case}: {error}");
    }
}

fn expanding_forms(levels: usize) -> Vec<u8> {
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Resources << /XObject << /Next 7 0 R >> >> /Contents 5 0 R >>".into(),
        "null".into(), stream("/Next Do"), "<< /Title (Test) >>".into(),
    ];
    for level in 0..levels {
        let content = if level + 1 == levels {
            COVER
        } else {
            "/Next Do /Next Do"
        };
        let next = level + 8;
        objects.push(format!("<< /Subtype /Form /BBox [0 0 300 300] /Resources << /XObject << /Next {next} 0 R >> >> /Length {} >>\nstream\n{content}\nendstream", content.len()));
    }
    assemble(&objects, false)
}

#[test]
fn expanded_form_work_is_bounded_before_interpretation() {
    // Reuse is valid below the budget, but a compact DAG must not expand forever.
    assert!(Document::parse(&expanding_forms(3)).is_ok());
    let error = Document::parse(&expanding_forms(20)).unwrap_err();
    assert!(error.contains("expanded Form count"), "{error}");
}

#[test]
fn pdf_evidence_identifies_original_snapshot_and_content_free_locations() {
    use omnicaliber_core::{
        artifacts::{evidence::Location, text::TextSource},
        execution::GroundedFinding,
    };
    let bytes = fixture("annotation");
    let document = Document::parse(&bytes).unwrap();
    let evidence = document
        .resolve_evidence(0..document.source().len())
        .unwrap();
    assert!(evidence.locations().iter().any(|location| matches!(
        location,
        Location::Pdf {
            page: Some(1),
            bounds: Some(_)
        }
    )));
    assert!(document.resolve_evidence(1..1).is_err());
    let rule = common::rule("omnicaliber/pdf-unapplied-redaction", serde_json::json!({}));
    let omnicaliber_core::execution::rule_executor::Executor::Pdf { check, .. } = rule.executor()
    else {
        panic!("expected a PDF check");
    };
    // Grounding and reporting consume uncaptured rule output.
    let findings = check(&document).findings;
    let grounded = GroundedFinding::capture(&document, findings[0].clone()).unwrap();
    let mut output = Vec::new();
    omnicaliber_core::reporting::write_finding(
        &mut output,
        "doc.pdf",
        &document,
        omnicaliber_core::severity::Severity::Error,
        &findings[0],
    )
    .unwrap();
    let output = String::from_utf8(output).unwrap();
    assert!(output.contains("PdfInventory"));
    assert!(!output.contains("SECRET"));
    assert!(!output.contains("UTF-8 bytes"));
    let different = Document::parse(&fixture("title")).unwrap();
    assert!(grounded.validate(&different).is_err());
}

#[test]
fn selected_pdf_analyses_retain_independent_results() {
    use omnicaliber_core::{
        artifacts::{
            evidence::{Location, Snapshot},
            pdf::Capability,
            text::TextSource,
        },
        execution::{lint_pdf, prepare_pdf},
    };
    let title = common::rule("omnicaliber/pdf-title-required", serde_json::json!({}));
    let cover = common::rule("omnicaliber/pdf-covered-text", serde_json::json!({}));
    for (case, count) in [("unsupported-font", 0), ("unsupported-font-blank-title", 1)] {
        let bytes = fixture(case);
        let document = prepare_pdf(&bytes, std::slice::from_ref(&title)).unwrap();
        assert!(document.analysis(Capability::CoveredText).is_none());
        let report = lint_pdf(&document, std::slice::from_ref(&title));
        assert!(report.artifacts()[0].execution_errors().is_empty());
        assert_eq!(report.artifacts()[0].findings().len(), count);
        assert!(common::lint_pdf(&document, std::slice::from_ref(&cover)).is_err());
        assert_eq!(
            lint_pdf(&document, std::slice::from_ref(&cover)).artifacts()[0]
                .execution_errors()
                .len(),
            1
        );

        let rules = [cover.clone(), title.clone(), cover.clone(), title.clone()];
        let document = prepare_pdf(&bytes, &rules).unwrap();
        let report = lint_pdf(&document, &rules);
        assert_eq!(report.artifacts()[0].findings().len(), count);
        assert_eq!(report.artifacts()[0].execution_errors().len(), 1);
        assert_eq!(report.exit_code(), 2);
        assert_eq!(
            report.artifacts()[0].completed(),
            ["omnicaliber/pdf-title-required"]
        );
        assert_eq!(report.artifacts()[0].selected().len(), 2);
        let context = report.artifacts()[0].execution_errors()[0]
            .local
            .as_ref()
            .unwrap();
        assert_eq!(context.artifact, Snapshot::new(&bytes));
        assert_eq!(context.rule_ids, ["omnicaliber/pdf-covered-text"]);
        for finding in report.artifacts()[0].findings() {
            assert_eq!(finding.rule_id, "omnicaliber/pdf-title-required");
            let primary = &finding.primary();
            assert_eq!(
                primary.evidence,
                document.resolve_evidence(primary.span.clone()).unwrap()
            );
        }
        if count > 0 {
            let evidence = document
                .resolve_evidence(0..document.source().len())
                .unwrap();
            assert!(evidence.locations().iter().all(|location| matches!(
                location,
                Location::Pdf {
                    page: None,
                    bounds: None
                }
            )));
        }
        assert!(!document.source().contains("SECRET"));
    }
    assert!(prepare_pdf(b"invalid", std::slice::from_ref(&title)).is_err());
    assert!(prepare_pdf(&fixture("encrypted"), &[title]).is_err());
}

#[test]
fn selected_cover_inspection_keeps_resource_limits() {
    use omnicaliber_core::execution::{lint_pdf, prepare_pdf};
    let bytes = expanding_forms(20);
    let title = common::rule("omnicaliber/pdf-title-required", serde_json::json!({}));
    let document = prepare_pdf(&bytes, std::slice::from_ref(&title)).unwrap();
    assert!(
        lint_pdf(&document, std::slice::from_ref(&title)).artifacts()[0]
            .execution_errors()
            .is_empty()
    );
    let rules = [
        title,
        common::rule("omnicaliber/pdf-covered-text", serde_json::json!({})),
    ];
    let document = prepare_pdf(&bytes, &rules).unwrap();
    let report = lint_pdf(&document, &rules);
    assert_eq!(report.artifacts()[0].execution_errors().len(), 1);
    assert!(report.artifacts()[0].execution_errors()[0].contains("expanded Form count"));
}

#[test]
fn selected_pdf_cli_reports_findings_alongside_errors() {
    for (case, rules, status, title_finding) in [
        (
            "unsupported-font",
            "omnicaliber/pdf-title-required",
            0,
            false,
        ),
        // omnicaliber/pdf-title-required defaults to info severity: the finding is reported
        // but does not gate, so the run exits 0.
        (
            "unsupported-font-blank-title",
            "omnicaliber/pdf-title-required",
            0,
            true,
        ),
        (
            "unsupported-font-blank-title",
            "omnicaliber/pdf-title-required,omnicaliber/pdf-covered-text",
            2,
            true,
        ),
    ] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_omnicaliber"))
            .arg("check")
            .current_dir(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .parent()
                    .unwrap(),
            )
            .args([
                "--config",
                "examples/pdf.lint.json",
                "--no-env-file",
                "--rule",
                rules,
                "--format",
                "pdf",
                "-",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(&fixture(case))
            .unwrap();
        let result = child.wait_with_output().unwrap();
        let stdout = String::from_utf8_lossy(&result.stdout);
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert_eq!(result.status.code(), Some(status), "{stdout}\n{stderr}");
        assert_eq!(
            stdout.contains("omnicaliber/pdf-title-required"),
            title_finding
        );
        if status == 2 {
            assert!(stderr.contains("omnicaliber/pdf-covered-text"), "{stderr}");
        }
        assert!(!stdout.contains("SECRET"));
        assert!(!stderr.contains("SECRET"));
    }
}

#[test]
fn annotation_failures_do_not_block_attachments_or_cover_facts() {
    use omnicaliber_core::execution::{lint_pdf, prepare_pdf};
    let bytes = fixture("bad-redaction-with-attachment");
    let rules = [
        common::rule("omnicaliber/pdf-unapplied-redaction", serde_json::json!({})),
        common::rule("omnicaliber/pdf-no-embedded-files", serde_json::json!({})),
        common::rule("omnicaliber/pdf-covered-text", serde_json::json!({})),
    ];
    let document = prepare_pdf(&bytes, &rules).unwrap();
    let report = lint_pdf(&document, &rules);
    assert_eq!(report.artifacts()[0].execution_errors().len(), 1);
    assert_eq!(
        report.artifacts()[0].execution_errors()[0]
            .local
            .as_ref()
            .unwrap()
            .rule_ids,
        ["omnicaliber/pdf-unapplied-redaction"]
    );
    assert_eq!(
        report.artifacts()[0]
            .findings()
            .iter()
            .map(|f| f.rule_id.clone())
            .collect::<Vec<_>>(),
        [
            "omnicaliber/pdf-no-embedded-files",
            "omnicaliber/pdf-covered-text"
        ]
    );
    let mut reordered = rules.to_vec();
    reordered.reverse();
    reordered.extend_from_slice(&rules);
    let other = prepare_pdf(&bytes, &reordered).unwrap();
    let other_report = lint_pdf(&other, &reordered);
    assert_eq!(
        report.artifacts()[0]
            .findings()
            .iter()
            .map(|f| (&f.message, &f.primary().span))
            .collect::<Vec<_>>(),
        other_report.artifacts()[0]
            .findings()
            .iter()
            .map(|f| (&f.message, &f.primary().span))
            .collect::<Vec<_>>()
    );
}

#[test]
fn inventory_work_limit_is_independent_of_metadata() {
    use omnicaliber_core::execution::{lint_pdf, prepare_pdf};
    let objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] >>".into(),
        format!("[{}]", "0 ".repeat(100_001)),
        "null".into(),
        "<< /Title () >>".into(),
    ];
    let bytes = assemble(&objects, false);
    let rules = [
        common::rule("omnicaliber/pdf-title-required", serde_json::json!({})),
        common::rule("omnicaliber/pdf-no-embedded-files", serde_json::json!({})),
    ];
    let document = prepare_pdf(&bytes, &rules).unwrap();
    let report = lint_pdf(&document, &rules);
    assert_eq!(report.artifacts()[0].findings().len(), 1);
    assert_eq!(
        report.artifacts()[0].findings()[0].rule_id,
        "omnicaliber/pdf-title-required"
    );
    assert_eq!(report.artifacts()[0].execution_errors().len(), 1);
    assert!(
        report.artifacts()[0].execution_errors()[0]
            .contains("object inventory exceeds inspection limit")
    );
    let document = prepare_pdf(&bytes, &rules[..1]).unwrap();
    assert!(
        lint_pdf(&document, &rules[..1]).artifacts()[0]
            .execution_errors()
            .is_empty()
    );
}

/// A missing service fails only the routes that need it (ADR 0055): the
/// structure view still completes, and the failure names the derivation chain.
#[tokio::test]
async fn a_missing_text_service_keeps_the_structure_route() -> Result<(), String> {
    use omnicaliber_core::{
        cancellation::Cancellation,
        execution::views::{FileInput, FileRequest, HostServices, lint_file},
        formats::Format,
    };
    let bytes = fixture("title");
    let rules = [
        common::rule("omnicaliber/pdf-title-required", serde_json::json!({})),
        common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
    ];
    let selection = omnicaliber_core::artifacts::structured::Selection::default().compile()?;
    let report = lint_file(
        FileRequest {
            format: Format::Pdf,
            input: FileInput::Bytes(&bytes),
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
        HostServices::default(),
        &Cancellation::default(),
    )
    .await?;
    let [structure, text] = report.artifacts() else {
        return Err(format!("expected one artifact per route: {report:?}"));
    };
    assert_eq!(
        structure.completed(),
        &[omnicaliber_core::rule_id::RuleId::from_static(
            "omnicaliber/pdf-title-required"
        )]
    );
    assert!(structure.failures().is_empty());
    let messages: Vec<_> = text.failures().iter().map(|f| f.message.as_str()).collect();
    assert_eq!(
        messages,
        ["pdf -[pdf-text]-> text: mapped-prose unavailable: the host runs no extractors"]
    );
    Ok(())
}

/// Without OCR, an image's prose route fails by name while its pixel route
/// still runs and reports its own outcome.
#[tokio::test]
async fn a_missing_ocr_service_keeps_the_pixel_route() -> Result<(), String> {
    use omnicaliber_core::{
        cancellation::Cancellation,
        execution::views::{FileInput, FileRequest, HostServices, lint_file},
        formats::Format,
    };
    let rules = [
        common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
        common::rule(
            "omnicaliber/image-visual-decision-model",
            serde_json::json!({}),
        ),
    ];
    let selection = omnicaliber_core::artifacts::structured::Selection::default().compile()?;
    let report = lint_file(
        FileRequest {
            format: Format::Image,
            input: FileInput::Bytes(b"not a PNG"),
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
        HostServices::default(),
        &Cancellation::default(),
    )
    .await?;
    let [text, pixels] = report.artifacts() else {
        return Err(format!("expected one artifact per route: {report:?}"));
    };
    assert!(
        text.failures()
            .iter()
            .all(|f| f.message.starts_with("image -[image-ocr]-> text"))
    );
    assert!(!text.failures().is_empty());
    assert_eq!(
        pixels.selected(),
        &[omnicaliber_core::rule_id::RuleId::from_static(
            "omnicaliber/image-visual-decision-model"
        )]
    );
    assert!(
        pixels
            .failures()
            .iter()
            .all(|f| !f.message.contains("image-ocr")),
        "the pixel route reports its own outcome"
    );
    Ok(())
}
