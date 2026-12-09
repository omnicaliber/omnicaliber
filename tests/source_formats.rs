//! Format aliases and runner categories remain consistent across hosts.
use omnicaliber_core::formats::{Format, InputKind};
use std::collections::HashSet;

#[test]
fn extensions_are_unique_and_round_trip_case_insensitively() {
    let mut extensions = HashSet::new();
    for format in Format::all() {
        assert_eq!(Format::from_name(format.name()), Some(format));
        for extension in format.extensions() {
            assert!(extensions.insert(*extension), "duplicate {extension}");
            assert_eq!(Format::from_extension(extension), Some(format));
            assert_eq!(
                Format::from_path(format!("dir/file.{extension}")),
                Some(format)
            );
            assert_eq!(
                Format::from_path(format!("dir/file.{}", extension.to_uppercase())),
                Some(format)
            );
        }
    }
    for path in ["file", ".md", "file.unknown", "file.md.bak"] {
        assert_eq!(Format::from_path(path), None);
    }
}

#[test]
fn input_kinds_have_exactly_the_declared_formats() {
    for (kind, expected) in [
        (InputKind::Markdown, vec![Format::Markdown]),
        (InputKind::Html, vec![Format::Html]),
        (
            InputKind::Structured,
            vec![Format::Json, Format::Yaml, Format::Jsonl, Format::Csv],
        ),
        (InputKind::Pdf, vec![Format::Pdf, Format::Docx]),
        (InputKind::Email, vec![Format::Email]),
        (InputKind::Svg, vec![Format::Svg]),
        (InputKind::Image, vec![Format::Image]),
        (InputKind::Website, vec![Format::Website]),
        (InputKind::Prose, vec![Format::Text, Format::Audio]),
    ] {
        assert_eq!(
            Format::all()
                .filter(|format| format.input_kind() == kind)
                .collect::<Vec<_>>(),
            expected
        );
    }
}

#[test]
fn worker_capabilities_do_not_overstate_runner_support() {
    for format in [Format::Markdown, Format::Html] {
        assert!(format.capabilities().contains(&"omnicaliber/headings@1"));
    }
    for format in [Format::Json, Format::Yaml] {
        assert!(
            format
                .capabilities()
                .contains(&"omnicaliber/structured-records@1")
        );
    }
    for format in [Format::Jsonl, Format::Csv, Format::Image] {
        assert!(!format.worker_supported());
        assert!(format.capabilities().is_empty());
    }
    for format in [Format::Text, Format::Audio] {
        assert!(!format.cli_supported());
        assert!(format.worker_supported());
    }
}

#[test]
fn extractor_aliases_share_configuration_keys() {
    for format in [Format::Docx, Format::Pdf, Format::Audio] {
        assert_eq!(format.extractor_key(), Some(format.name()));
        for extension in format.extensions() {
            assert_eq!(
                Format::from_extension(extension).and_then(Format::extractor_key),
                Some(format.name())
            );
        }
    }
    assert_eq!(Format::Text.extractor_key(), None);
}
