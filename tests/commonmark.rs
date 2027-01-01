//! CommonMark conformance and source-location contracts.
#![allow(
    clippy::unwrap_used,
    reason = "test failures should identify invalid fixtures"
)]

use omnicaliber_core::artifacts::markdown::{Document, LinkKind, NodeKind, Position};

fn validate_tree(document: &Document<'_>) {
    assert_eq!(document.nodes()[0].span(), 0..document.source().len());
    for (id, node) in document.nodes().iter().enumerate() {
        assert!(
            document.source_text(node.span()).is_some(),
            "{id}: {node:?}"
        );
        if let Some(parent) = node.parent() {
            assert!(parent < id);
            let parent_node = &document.nodes()[parent];
            assert!(parent_node.span().start <= node.span().start);
            assert!(parent_node.span().end >= node.span().end);
            assert!(
                document
                    .children(parent)
                    .any(|child| std::ptr::eq(child, node))
            );
        } else {
            assert_eq!(id, document.root());
        }
    }
}

#[test]
fn commonmark_spec_examples() {
    let spec = include_str!("fixtures/commonmark/spec.txt");
    let fence = "````````````````````````````````";
    let marker = format!("{fence} example\n");
    let mut count = 0;
    for example in spec.split(&marker).skip(1) {
        let (body, _) = example.split_once(fence).unwrap();
        let (markdown, expected) = body.split_once("\n.\n").unwrap();
        let markdown = format!("{}\n", markdown.replace('→', "\t"));
        let mut actual = String::new();
        pulldown_cmark::html::push_html(&mut actual, pulldown_cmark::Parser::new(&markdown));
        assert_eq!(
            actual.replace(">\n<", "><"),
            expected.replace('→', "\t").replace(">\n<", "><"),
            "CommonMark example {}: {markdown:?}",
            count + 1
        );
        validate_tree(&Document::parse(&markdown));
        count += 1;
    }
    assert_eq!(count, 652, "do not silently skip or drop spec examples");
}

#[test]
fn nested_structure_and_exact_spelling() {
    let source = "# Héllo *world*\r\n\r\n> 3. **one**\r\n>    - two\r\n\r\nSetext\r\n------\r\n";
    let doc = Document::parse(source);
    validate_tree(&doc);
    let headings: Vec<_> = doc
        .nodes()
        .iter()
        .filter(|node| matches!(node.kind(), NodeKind::Heading(_)))
        .collect();
    assert_eq!(headings.len(), 2);
    assert_eq!(headings[0].kind(), &NodeKind::Heading(1));
    assert_eq!(
        doc.source_text(headings[0].span()),
        Some("# Héllo *world*\r\n")
    );
    assert_eq!(headings[1].kind(), &NodeKind::Heading(2));
    assert_eq!(doc.children(doc.root()).count(), 3);
    assert!(
        doc.nodes()
            .iter()
            .any(|n| n.kind() == &NodeKind::List(Some(3)))
    );
    let emphasis = doc
        .nodes()
        .iter()
        .find(|n| n.kind() == &NodeKind::Emphasis)
        .unwrap();
    assert_eq!(doc.source_text(emphasis.span()), Some("*world*"));
    assert_eq!(
        doc.position(emphasis.span().start),
        Some(Position {
            line: 1,
            column: 10
        })
    );
}

#[test]
fn semantic_text_is_not_an_edit_offset() {
    let doc = Document::parse("A &amp; \\* ` a\n b `\n");
    validate_tree(&doc);
    let entity = doc
        .nodes()
        .iter()
        .find(|n| matches!(n.kind(), NodeKind::Text(t) if t == "&"))
        .unwrap();
    assert_eq!(doc.source_text(entity.span()), Some("&amp;"));
    let code = doc
        .nodes()
        .iter()
        .find(|n| matches!(n.kind(), NodeKind::Code(_)))
        .unwrap();
    assert_eq!(code.kind(), &NodeKind::Code("a  b".into()));
    assert_eq!(doc.source_text(code.span()), Some("` a\n b `"));
}

#[test]
fn reference_definitions_and_link_forms() {
    let source = "[Text][ID] [id][] [id] ![alt](img \"title\") <https://example.com> <a@b.com>\n\n[id]: /first \"First\"\n[id]: /ignored\n[z]: /last\n";
    let doc = Document::parse(source);
    validate_tree(&doc);
    let definitions = doc.reference_definitions();
    assert_eq!(definitions.len(), 2);
    assert_eq!(definitions[0].destination, "/first");
    assert_eq!(definitions[0].title.as_deref(), Some("First"));
    assert!(
        doc.source_text(definitions[0].span.clone())
            .unwrap()
            .starts_with("[id]: /first")
    );
    assert!(definitions[0].span.start < definitions[1].span.start);
    let kinds: Vec<_> = doc
        .nodes()
        .iter()
        .filter_map(|n| match n.kind() {
            NodeKind::Link(link) | NodeKind::Image(link) => {
                if link.kind == LinkKind::Collapsed {
                    assert_eq!(doc.source_text(n.span()), Some("[id][]"));
                    assert_eq!(link.destination, definitions[0].destination);
                }
                Some(link.kind)
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        kinds,
        [
            LinkKind::Reference,
            LinkKind::Collapsed,
            LinkKind::Shortcut,
            LinkKind::Inline,
            LinkKind::Autolink,
            LinkKind::Email
        ]
    );
    assert_eq!(doc.source(), source);
}

#[test]
fn locations_handle_all_line_endings_and_utf8_boundaries() {
    let doc = Document::parse("é\r\n😀\rx\ny");
    for (offset, line, column) in [
        (0, 1, 1),
        (2, 1, 3),
        (4, 2, 1),
        (9, 3, 1),
        (11, 4, 1),
        (12, 4, 2),
    ] {
        assert_eq!(doc.position(offset), Some(Position { line, column }));
    }
    for offset in [1, 5, 6, 7, 13, usize::MAX] {
        assert_eq!(doc.position(offset), None);
    }
    assert_eq!(doc.source_text(1..2), None);
    assert_eq!(doc.source_text(0..usize::MAX), None);
    let empty = Document::parse("");
    assert_eq!(empty.nodes().len(), 1);
    assert_eq!(empty.position(0), Some(Position { line: 1, column: 1 }));
    assert_eq!(empty.children(usize::MAX).count(), 0);
    assert_eq!(
        Document::parse("\n").position(1),
        Some(Position { line: 2, column: 1 })
    );
}

#[test]
fn markdown_extensions_and_code_html_boundaries() {
    let doc = Document::parse(
        "---\n\n~~plain~~ $math$\n\n| a | b |\n| - | - |\n\n- [x] task\n\n```rust\n*literal*\n```\n\n    indented\n\n<div>raw</div>\n\ntext <b>inline</b>  \nnext\nsoft\n",
    );
    validate_tree(&doc);
    assert!(
        doc.nodes()
            .iter()
            .any(|n| n.kind() == &NodeKind::CodeBlock(Some("rust".into())))
    );
    assert!(
        doc.nodes()
            .iter()
            .any(|n| n.kind() == &NodeKind::CodeBlock(None))
    );
    assert!(doc.nodes().iter().any(|n| n.kind() == &NodeKind::HtmlBlock));
    assert!(
        doc.nodes()
            .iter()
            .any(|n| matches!(n.kind(), NodeKind::InlineHtml(_)))
    );
    assert!(doc.nodes().iter().any(|n| n.kind() == &NodeKind::HardBreak));
    assert!(doc.nodes().iter().any(|n| n.kind() == &NodeKind::SoftBreak));
    let text: String = doc
        .nodes()
        .iter()
        .filter_map(|n| match n.kind() {
            NodeKind::Text(t) => Some(t.as_ref()),
            _ => None,
        })
        .collect();
    assert!(text.contains("~~plain~~ $math$"));
    assert!(text.contains("[x] task"));
    assert!(doc.nodes().iter().any(|n| n.kind() == &NodeKind::TableHead));
}

#[test]
fn deep_nesting_and_large_plain_text() {
    let source = format!("{}leaf\n", "> ".repeat(1_000));
    let doc = Document::parse(&source);
    validate_tree(&doc);
    assert_eq!(
        doc.nodes()
            .iter()
            .filter(|n| n.kind() == &NodeKind::BlockQuote)
            .count(),
        1_000
    );
    let source = "a".repeat(1_000_000);
    let doc = Document::parse(&source);
    assert_eq!(doc.nodes().len(), 3);
    assert!(matches!(
        doc.nodes()[2].kind(),
        NodeKind::Text(std::borrow::Cow::Borrowed(_))
    ));
}

#[test]
fn table_cells_preserve_source_and_leave_ordinary_pipes_alone() {
    let source = "Use a | b here.\n\n| Key | Value |\n| --- | --- |\n| é | A \\| B |\n";
    let doc = Document::parse(source);
    validate_tree(&doc);
    let structure = doc
        .nodes()
        .iter()
        .filter_map(|node| match node.kind() {
            NodeKind::Table | NodeKind::TableHead | NodeKind::TableRow | NodeKind::TableCell => {
                Some((node.kind(), source[node.span()].trim()))
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        structure,
        [
            (
                &NodeKind::Table,
                source.split_once("\n\n").unwrap().1.trim()
            ),
            (&NodeKind::TableHead, "| Key | Value |"),
            (&NodeKind::TableCell, "Key"),
            (&NodeKind::TableCell, "Value"),
            (&NodeKind::TableRow, "| é | A \\| B |"),
            (&NodeKind::TableCell, "é"),
            (&NodeKind::TableCell, "A \\| B"),
        ]
    );
    let prose = doc.prose();
    assert_eq!(
        prose
            .blocks()
            .map(|range| prose.text()[range].trim())
            .collect::<Vec<_>>(),
        ["Use a | b here.", "Key", "Value", "é", "A | B"]
    );
}
