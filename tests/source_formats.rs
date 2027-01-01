//! Format aliases and runner categories remain consistent across hosts.
use omnicaliber_core::formats::{Format, InputKind};
use omnicaliber_syntax::Language;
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
        (
            InputKind::Markdown,
            // Each comment body is read as Markdown.
            [Format::Markdown, Format::Mdx]
                .into_iter()
                .chain(Language::ALL.into_iter().map(Format::Code))
                .collect(),
        ),
        (InputKind::Html, vec![Format::Html]),
        (
            InputKind::Structured,
            vec![
                Format::Json,
                Format::Yaml,
                Format::Jsonl,
                Format::Csv,
                Format::Toml,
            ],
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
    for format in [Format::Markdown, Format::Mdx, Format::Html] {
        assert!(format.capabilities().contains(&"omnicaliber/headings@1"));
    }
    for format in [Format::Json, Format::Yaml] {
        assert!(
            format
                .capabilities()
                .contains(&"omnicaliber/structured-records@1")
        );
    }
    for format in Format::all() {
        assert_eq!(
            format.capabilities().contains(&"omnicaliber/source-text@1"),
            format.is_text()
        );
        if format.is_text() {
            assert!(format.worker_supported());
        }
    }
    assert!(!Format::Image.worker_supported());
    assert!(Format::Audio.worker_supported());
    assert!(Format::Audio.cli_supported());
}

#[test]
fn extension_aliases_share_text_derivations() {
    for (format, name) in [
        (Format::Docx, "docx-text"),
        (Format::Pdf, "pdf-text"),
        (Format::Audio, "audio-transcript"),
    ] {
        for extension in format.extensions() {
            assert_eq!(
                Format::from_extension(extension)
                    .and_then(Format::text_derivation)
                    .map(|derivation| derivation.name),
                Some(name)
            );
        }
    }
    assert!(Format::Text.text_derivation().is_none());
}

#[test]
fn files_need_a_recognized_extension_or_a_named_format() {
    use std::path::Path;
    for format in Format::all() {
        for extension in format.extensions() {
            assert_eq!(
                Format::select(None, Some(Path::new(&format!("a.{extension}")))),
                Ok(format)
            );
        }
    }
    assert_eq!(Format::select(None, None), Ok(Format::Markdown));
    for (path, message) in [
        ("a.tex", "unknown file extension `.tex`"),
        ("a.md.bak", "unknown file extension `.bak`"),
        ("README", "no file extension"),
        (".env", "no file extension"),
    ] {
        let path = Some(Path::new(path));
        let error = Format::select(None, path).err().unwrap_or_default();
        assert!(error.contains(message), "{error}");
        assert!(
            error.contains("--format markdown") && error.contains("--format text"),
            "{error}"
        );
        assert_eq!(Format::select(Some("text"), path), Ok(Format::Text));
        assert_eq!(Format::select(Some("toml"), path), Ok(Format::Toml));
    }
}
