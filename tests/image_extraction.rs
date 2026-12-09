//! Embedded-picture coverage, failures, and backend interchange.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
#![cfg(not(target_arch = "wasm32"))]
use omnicaliber_core::{
    artifacts::evidence::Snapshot,
    cancellation::Cancellation,
    image_extraction::{CommandBackend, Coverage, Docx, Format, ImageExtractor, Location, Poppler},
};
use std::{
    io::{Cursor, Write},
    time::Duration,
};

fn png() -> Vec<u8> {
    let mut output = Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(3, 2)
        .write_to(&mut output, image::ImageFormat::Png)
        .unwrap();
    output.into_inner()
}
fn package(document: &str, rels: &str, additional: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let root = br#"<Relationships><Relationship Id="main" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
    for (name, data) in [
        ("_rels/.rels", root.as_slice()),
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", rels.as_bytes()),
    ]
    .into_iter()
    .chain(additional.iter().copied())
    {
        writer
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}
fn document(inner: &str) -> String {
    format!(
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">{inner}</w:document>"#
    )
}
fn image_rel(target: &str) -> String {
    format!(
        r#"<Relationship Id="picture" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="{target}"/>"#
    )
}
#[test]
fn docx_preserves_repeated_occurrences_and_parent_identity() {
    let bytes = package(
        &document(r#"<a:blip r:embed="picture"/><a:blip r:embed="picture"/>"#),
        &format!(
            "<Relationships>{}</Relationships>",
            image_rel("media/chart.png")
        ),
        &[
            ("word/media/chart.png", &png()),
            ("word/media/unreferenced.png", b"invalid"),
        ],
    );
    let report = Docx.extract(&bytes, Format::Docx).unwrap();
    assert_eq!(report.parent, Snapshot::new(&bytes));
    assert_eq!(report.coverage, Coverage::EmbeddedImages);
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert_eq!(report.images.len(), 2);
    assert_eq!(report.images[0].png, report.images[1].png);
    assert_eq!(
        report.images[1].location,
        Location::Docx {
            part: "word/document.xml".into(),
            relationship: "picture".into(),
            occurrence: 2
        }
    );
}
#[test]
fn docx_reads_header_images_and_keeps_valid_images_beside_missing_ones() {
    let rels = format!(
        r#"<Relationships>{}<Relationship Id="header" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/header" Target="header1.xml"/></Relationships>"#,
        image_rel("media/chart.png")
    );
    let header = document(r#"<a:blip r:embed="missing"/>"#).replace("w:document", "w:hdr");
    let bytes = package(
        &document(r#"<a:blip r:embed="picture"/>"#),
        &rels,
        &[
            ("word/media/chart.png", &png()),
            ("word/header1.xml", header.as_bytes()),
        ],
    );
    let report = Docx.extract(&bytes, Format::Docx).unwrap();
    assert_eq!(report.images.len(), 1);
    assert_eq!(report.errors.len(), 1);
    assert!(report.errors[0].contains("word/header1.xml"));
}
#[test]
fn docx_reports_external_and_unsupported_images_without_fetching() {
    let rels = r#"<Relationships><Relationship Id="external" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="https://example.invalid/image.png" TargetMode="External"/><Relationship Id="vector" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/chart.emf"/></Relationships>"#;
    let bytes = package(
        &document(r#"<a:blip r:link="external"/><a:blip r:embed="vector"/>"#),
        rels,
        &[("word/media/chart.emf", b"unsupported")],
    );
    let report = Docx.extract(&bytes, Format::Docx).unwrap();
    assert!(report.images.is_empty());
    assert_eq!(report.errors.len(), 2);
    assert!(report.errors[0].contains("external image was not fetched"));
}
#[test]
fn valid_empty_docx_differs_from_invalid_or_missing_document() {
    let bytes = package(&document(""), "<Relationships/>", &[]);
    let report = Docx.extract(&bytes, Format::Docx).unwrap();
    assert!(report.images.is_empty() && report.errors.is_empty());
    assert!(Docx.extract(b"not a zip", Format::Docx).is_err());
    let broken = package("<broken", "<Relationships/>", &[]);
    assert!(
        !Docx
            .extract(&broken, Format::Docx)
            .unwrap()
            .errors
            .is_empty()
    );
}

#[cfg(unix)]
fn executable(directory: &tempfile::TempDir, body: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = directory.path().join("adapter");
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    path
}
#[cfg(unix)]
#[test]
fn command_protocol_keeps_valid_images_and_errors_and_validates_locations() {
    use base64::Engine as _;
    let directory = tempfile::tempdir().unwrap();
    let payload = serde_json::json!({"version":1,"method":"custom local extraction","coverage":"embedded_images","images":[
        {"data_base64":base64::engine::general_purpose::STANDARD.encode(png()),"location":{"kind":"pdf","page":2,"image":0}},
        {"data_base64":"broken","location":{"kind":"pdf","page":0,"image":1}}
    ],"errors":["third image could not decode"]});
    let path = executable(
        &directory,
        &format!(
            "test \"$1\" = --format && test \"$2\" = pdf || exit 3\ncat >/dev/null\ncat <<'JSON'\n{payload}\nJSON"
        ),
    );
    let report = CommandBackend::new(path)
        .extract(b"document bytes", Format::Pdf)
        .unwrap();
    assert_eq!(report.images.len(), 1);
    assert_eq!(report.errors.len(), 2);
    assert_eq!(report.parent, Snapshot::new(b"document bytes"));
    assert_eq!(
        report.images[0].location,
        Location::Pdf { page: 2, image: 0 }
    );
}
#[cfg(unix)]
#[test]
fn command_rejects_wrong_version_missing_fields_and_nonzero_exit() {
    for response in [
        r#"{"version":2,"method":"test","coverage":"embedded_images","images":[],"errors":[]}"#,
        r#"{"version":1,"method":"test","images":[]}"#,
    ] {
        let directory = tempfile::tempdir().unwrap();
        let path = executable(
            &directory,
            &format!("cat >/dev/null\nprintf '%s' '{response}'"),
        );
        assert!(
            CommandBackend::new(path)
                .extract(b"pdf", Format::Pdf)
                .is_err()
        );
    }
    let directory = tempfile::tempdir().unwrap();
    let path = executable(&directory, "cat >/dev/null\necho failed >&2\nexit 1");
    assert!(
        CommandBackend::new(path)
            .extract(b"pdf", Format::Pdf)
            .unwrap_err()
            .contains("failed")
    );
}
#[test]
fn cancelled_and_expired_extraction_cannot_start_missing_executable() {
    let cancel = Cancellation::default();
    cancel.cancel();
    let error = CommandBackend::new("missing-extractor")
        .with_cancellation(cancel)
        .extract(b"pdf", Format::Pdf)
        .unwrap_err();
    assert!(error.contains("cancelled"));
    let error = CommandBackend::new("missing-extractor")
        .with_timeout(Duration::ZERO)
        .extract(b"pdf", Format::Pdf)
        .unwrap_err();
    assert!(error.contains("timed out"));
}
#[cfg(unix)]
#[test]
fn poppler_keeps_completed_images_and_successful_exit_diagnostics() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("fixture.png"), png()).unwrap();
    let body = r#"if [ "$1" = -list ]; then
cat <<'LIST'
page num type width height color comp bpc enc interp object ID x-ppi y-ppi size ratio
--------------------------------------------------------------------------------
1 0 image 3 2 rgb 3 8 image no 4 0 72 72 18B 100%
2 1 image 3 2 rgb 3 8 image no 5 0 72 72 18B 100%
LIST
echo 'damaged content recovered' >&2
else
cp "$(dirname "$0")/fixture.png" "$3-000.png"
exit 1
fi"#;
    let report = Poppler::new(executable(&directory, body))
        .extract(b"pdf", Format::Pdf)
        .unwrap();
    assert_eq!(report.images.len(), 1);
    assert!(
        report
            .errors
            .iter()
            .any(|e| e.contains("damaged content recovered"))
    );
    assert!(report.errors.iter().any(|e| e.contains("page 2, image 1")));
}
#[cfg(unix)]
#[test]
fn poppler_does_not_classify_auxiliary_masks_as_pictures() {
    let directory = tempfile::tempdir().unwrap();
    let body = r#"if [ "$1" = -list ]; then
cat <<'LIST'
page num type width height color comp bpc enc interp object ID x-ppi y-ppi size ratio
--------------------------------------------------------------------------------
1 0 image 3 2 rgb 3 8 image no 4 0 72 72 18B 100%
1 1 smask 3 2 gray 1 8 image no 4 0 72 72 6B 100%
LIST
fi"#;
    let report = Poppler::new(executable(&directory, body))
        .extract(b"pdf", Format::Pdf)
        .unwrap();
    assert!(report.images.is_empty());
    assert!(
        report
            .errors
            .iter()
            .any(|e| e.contains("masked image requires compositing"))
    );
}

fn pdf() -> Vec<u8> {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << /XObject << /Im 4 0 R >> >> /Contents 5 0 R >>",
        "<< /Type /XObject /Subtype /Image /Width 2 /Height 1 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /ASCIIHexDecode /Length 13 >>\nstream\nff000000ff00>\nendstream",
        "<< /Length 27 >>\nstream\nq 20 0 0 10 0 0 cm /Im Do Q\nendstream",
    ];
    let mut bytes = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        offsets.push(bytes.len());
        write!(bytes, "{} 0 obj\n{object}\nendobj\n", index + 1).unwrap();
    }
    let xref = bytes.len();
    write!(bytes, "xref\n0 6\n0000000000 65535 f \n").unwrap();
    for offset in offsets {
        writeln!(bytes, "{offset:010} 00000 n ").unwrap();
    }
    write!(
        bytes,
        "trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n"
    )
    .unwrap();
    bytes
}
#[test]
#[ignore = "requires installed Poppler pdfimages; run explicitly for backend smoke test"]
fn installed_poppler_extracts_original_pdf_pixels() {
    let report = Poppler::default().extract(&pdf(), Format::Pdf).unwrap();
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert_eq!(report.images.len(), 1);
    let pixels = image::load_from_memory(&report.images[0].png)
        .unwrap()
        .to_rgb8();
    assert_eq!(pixels.dimensions(), (2, 1));
    assert_eq!(pixels.get_pixel(0, 0).0, [255, 0, 0]);
    assert_eq!(pixels.get_pixel(1, 0).0, [0, 255, 0]);
}

#[test]
fn malformed_relationship_preserves_independent_images_and_duplicates_are_ambiguous() {
    for extra in [
        r#"<Relationship Id="broken"/>"#.to_owned(),
        image_rel("media/missing.png"),
    ] {
        let rels = format!(
            "<Relationships>{}{extra}</Relationships>",
            image_rel("media/chart.png")
        );
        let bytes = package(
            &document(r#"<a:blip r:embed="picture"/>"#),
            &rels,
            &[("word/media/chart.png", &png())],
        );
        let report = Docx.extract(&bytes, Format::Docx).unwrap();
        assert!(!report.errors.is_empty());
        if extra.contains("broken") {
            assert_eq!(report.images.len(), 1);
        } else {
            assert!(report.images.is_empty());
        }
    }
}
#[test]
fn non_word_package_cannot_be_a_successful_empty_docx() {
    for root in [
        "<garbage/>",
        r#"<document xmlns="urn:other"/>"#,
        r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"/>"#,
    ] {
        let bytes = package(root, "<Relationships/>", &[]);
        let report = Docx.extract(&bytes, Format::Docx).unwrap();
        assert!(
            report
                .errors
                .iter()
                .any(|error| error.contains("expected WordprocessingML document root"))
        );
    }
}
#[test]
fn compatibility_markup_selects_one_supported_picture_branch() {
    for requires in ["a", "extension"] {
        let alternate = format!(
            r#"<mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:extension="urn:unsupported" xmlns:v="urn:schemas-microsoft-com:vml">
<mc:Choice Requires="{requires}"><a:blip r:embed="picture"/></mc:Choice>
<mc:Fallback><v:imagedata r:id="fallback"/></mc:Fallback>
</mc:AlternateContent>"#
        );
        let rels = format!(
            "<Relationships>{}{}</Relationships>",
            image_rel("media/chart.png"),
            image_rel("media/chart.png").replace("picture", "fallback")
        );
        let bytes = package(
            &document(&alternate),
            &rels,
            &[("word/media/chart.png", &png())],
        );
        let report = Docx.extract(&bytes, Format::Docx).unwrap();
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_eq!(report.images.len(), 1);
        let Location::Docx { relationship, .. } = &report.images[0].location else {
            panic!("expected DOCX location")
        };
        assert_eq!(
            relationship,
            if requires == "a" {
                "picture"
            } else {
                "fallback"
            }
        );
    }
}
