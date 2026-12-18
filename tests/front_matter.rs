//! Front matter values and diagnostics retain the Markdown snapshot's byte offsets.
#![allow(clippy::unwrap_used, reason = "test fixtures must parse")]

use omnicaliber_core::artifacts::markdown::{Document, FrontMatterValue, NodeKind};

#[test]
fn fields_decode_yaml_and_preserve_unicode_source_locations() {
    let source = "---\nTitle: \"Café 😀\"\nCardHeadlines:\n  - 'First headline'\n  - Second headline\nSummary: >-\n  Folded text\n  continues here.\nPublished: true\nCount: 42\n---\n# Body\n\nBody &amp; prose.\n";
    let document = Document::parse_with_front_matter(source).unwrap();
    let metadata = document.front_matter().unwrap();
    let title = metadata.get("Title").unwrap();
    assert_eq!(title.as_str(), Some("Café 😀"));
    assert_eq!(
        document.source_text(title.span.clone()),
        Some("\"Café 😀\"")
    );
    let FrontMatterValue::Sequence(headlines) = &metadata.get("CardHeadlines").unwrap().value
    else {
        panic!("expected headline list");
    };
    assert_eq!(headlines[0].as_str(), Some("First headline"));
    assert_eq!(
        document.source_text(headlines[1].span.clone()),
        Some("Second headline")
    );
    assert_eq!(
        metadata.get("Summary").unwrap().as_str(),
        Some("Folded text continues here.")
    );
    assert!(matches!(
        metadata.get("Published").unwrap().value,
        FrontMatterValue::Boolean(true)
    ));
    assert!(matches!(
        metadata.get("Count").unwrap().value,
        FrontMatterValue::Integer(42)
    ));
    assert_eq!(document.prose().find("headline").unwrap().len(), 0);
    let body = document
        .nodes()
        .iter()
        .find(|node| matches!(node.kind(), NodeKind::Heading(1)))
        .unwrap();
    assert_eq!(document.source_text(body.span()), Some("# Body\n"));
    let prose = document.prose();
    let matches = prose.find("&").unwrap();
    assert_eq!(
        document.source_text(matches[0].spans[0].clone()),
        Some("&amp;")
    );
}

#[test]
fn line_endings_bom_and_references_keep_original_offsets() {
    for newline in ["\n", "\r\n", "\r"] {
        let source = format!(
            "\u{feff}---{newline}Title: Café{newline}...{newline}[link][id]{newline}{newline}[id]: /target{newline}"
        );
        let document = Document::parse_with_front_matter(&source).unwrap();
        let title = document.front_matter().unwrap().get("Title").unwrap();
        assert_eq!(document.source_text(title.span.clone()), Some("Café"));
        assert_eq!(document.position(title.span.start).unwrap().line, 2);
        let definition = &document.reference_definitions()[0];
        assert!(
            document
                .source_text(definition.span.clone())
                .unwrap()
                .starts_with("[id]: /target")
        );
    }
}

#[test]
fn plain_commonmark_is_unchanged_and_empty_metadata_is_supported() {
    let source = "---\nTitle: Example\n---\nBody\n";
    let plain = Document::parse(source);
    assert!(plain.front_matter().is_none());
    assert_ne!(plain.prose().find("Title").unwrap().len(), 0);
    let absent = Document::parse_with_front_matter("# Just Markdown\n").unwrap();
    assert!(absent.front_matter().is_none());
    let empty = Document::parse_with_front_matter("---\n---\nBody\n").unwrap();
    assert!(empty.front_matter().unwrap().get("Title").is_none());
    assert_eq!(empty.prose().words(), 1);
}

#[test]
fn invalid_metadata_returns_source_located_errors() {
    for source in [
        "---\nTitle: [bad\n---\n",
        "---\nTitle: one\nTitle: two\n---\n",
        "---\n- root list\n---\n",
        "---\n42: value\n---\n",
        "---\nTitle: unfinished\n",
        "---\nTitle: !custom value\n---\n",
    ] {
        let failure = Document::parse_with_front_matter(source).unwrap_err();
        assert!(source.is_char_boundary(failure.span.start));
        assert!(failure.span.end <= source.len());
    }
    let source = "---\nTitle: Café 😀\nBroken: [\n---\n";
    let failure = Document::parse_with_front_matter(source).unwrap_err();
    assert_eq!(failure.span.start, source.rfind("---").unwrap());
    assert_eq!((failure.position.line, failure.position.column), (4, 1));
    // Columns count bytes, as they do for findings.
    let failure = Document::parse_with_front_matter("---\n\"é\": !x y\n---\n").unwrap_err();
    assert_eq!(
        failure.to_string(),
        "invalid front matter at line 2, column 7: unsupported YAML value"
    );
    let failure = Document::parse_with_front_matter("---\na: 1\n5: 4\n---\n").unwrap_err();
    assert_eq!(
        failure.to_string(),
        "invalid front matter at line 3, column 1: mapping keys must be strings"
    );
}

#[test]
fn escaped_literal_and_nested_values_keep_yaml_semantics() {
    let source = "---\nTitle: \"\\u00e9\"\nSummary: |\n  First line.\n  Second line.\nSocial:\n  Description: &copy Hello\n  Alternate: *copy\n---\n";
    let document = Document::parse_with_front_matter(source).unwrap();
    let metadata = document.front_matter().unwrap();
    let title = metadata.get("Title").unwrap();
    assert_eq!(title.as_str(), Some("é"));
    assert_eq!(
        document.source_text(title.span.clone()),
        Some("\"\\u00e9\"")
    );
    assert_eq!(
        metadata.get("Summary").unwrap().as_str(),
        Some("First line.\nSecond line.\n")
    );
    let alternate = metadata.get("Social").unwrap().get("Alternate").unwrap();
    assert_eq!(alternate.as_str(), Some("Hello"));
    assert_eq!(document.source_text(alternate.span.clone()), Some("*copy"));
}

#[test]
fn prose_uses_decoded_string_fields_in_separate_blocks() {
    let source = "---\nsummary: >-\n  First\n  part\ntitle: \"A \\u2014 B\"\nTitle: 23\nSummary: [skip]\nother: {title: skip}\n---\nBody";
    let document = Document::parse_with_front_matter(source).unwrap();
    assert_eq!(document.prose().text().trim(), "Body");
    let fields = ["summary".to_owned(), "title".to_owned()].into();
    let document = document.with_front_matter_fields(&fields);
    assert_eq!(
        document.parse_alike(source).unwrap().prose().text(),
        document.prose().text()
    );
    let prose = document.prose();
    assert_eq!(prose.unread(), []);
    let blocks: Vec<_> = prose
        .blocks()
        .map(|range| prose.text()[range].trim())
        .collect();
    assert_eq!(blocks, ["First part", "A — B", "Body"]);
    let found = prose.find("—").unwrap();
    assert_eq!(
        document.source_text(found[0].spans[0].clone()),
        Some("\"A \\u2014 B\"")
    );
}

#[test]
fn yaml_properties_keep_literal_offsets_and_aliases_keep_their_spelling() {
    let source = "---\nTitle: &name a — b\nSummary: !!str \"a — b\"\nAlias: *name\n---\n";
    let fields = ["Title".to_owned(), "Summary".to_owned(), "Alias".to_owned()].into();
    let document = Document::parse_with_front_matter(source)
        .unwrap()
        .with_front_matter_fields(&fields);
    let cited: Vec<_> = document
        .prose()
        .find("—")
        .unwrap()
        .iter()
        .map(|occurrence| document.source_text(occurrence.spans[0].clone()).unwrap())
        .collect();
    assert_eq!(cited, ["—", "—", "*name"]);
}
