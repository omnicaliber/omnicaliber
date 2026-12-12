//! Markdown regions outside ordinary paragraphs: what prose rules read, and
//! what they report as unread.
#![allow(missing_docs, clippy::unwrap_used)]
use omnicaliber_core::artifacts::markdown::{Document, Node, NodeKind, ProseView};

fn prose(source: &str) -> ProseView {
    Document::parse(source).prose()
}

/// The exact source spelling behind each em dash.
fn dashes(source: &str) -> Vec<(usize, &str)> {
    prose(source)
        .find("\u{2014}")
        .unwrap()
        .into_iter()
        .map(|found| {
            assert_eq!(found.spans.len(), 1);
            (found.spans[0].start, &source[found.spans[0].clone()])
        })
        .collect()
}

#[test]
fn html_block_text_maps_to_original_bytes() {
    for source in [
        "<details>\n<summary>More</summary>\nInside\u{2014}text\n</details>\n",
        "<div>\n\u{e9}t\u{e9} \u{1f600} &amp; tea\u{2014}now\n</div>\n",
        "> <div>\n> quoted \u{e9}\n> text\u{2014}here\n> </div>\n",
        "- item\n\n  <div>\n  listed\u{2014}here\n  </div>\n",
        "<div>\r\none\r\ntwo\u{2014}three\r\n</div>\r\n",
        "</details>\ntail\u{2014}text\n",
    ] {
        assert_eq!(
            dashes(source),
            [(source.find('\u{2014}').unwrap(), "\u{2014}")],
            "{source:?}"
        );
    }
    for entity in ["&mdash;", "&#8212;", "&#x2014;"] {
        let source = format!("<div>\n\u{e9} a{entity}b\n</div>\n");
        assert_eq!(dashes(&source), [(source.find(entity).unwrap(), entity)]);
    }
}

#[test]
fn html_block_text_reads_like_markdown() {
    assert_eq!(
        prose("<details>\n<summary>One <b>bo</b>ld</summary>\n  two\n  three\n</details>\n")
            .text()
            .trim(),
        "One bold two three"
    );
    let view = prose("# Title\n\n<div>First</div>\n\nLast\n");
    let blocks: Vec<_> = view
        .blocks()
        .map(|range| view.text()[range].trim())
        .filter(|block| !block.is_empty())
        .collect();
    assert_eq!(blocks, ["Title", "First", "Last"]);
}

#[test]
fn code_hidden_text_and_comments_in_html_stay_excluded() {
    for source in [
        "<pre>\nx\n\ny</pre>\n",
        "<div><code>x</code></div>\n",
        "<div hidden>x <div>y</div> z</div>\n",
        "<!-- x -->\n",
        "<script>\n\"<p>x</p>\"\n</script>\n",
        "<style>\nx {}\n</style>\n",
        "<div title=\"x\"><img alt=\"x\"></div>\n",
    ] {
        let view = prose(source);
        assert_eq!(view.words(), 0, "{source:?} => {:?}", view.text());
        assert!(view.unread().is_empty(), "{source:?}");
    }
    assert_eq!(
        prose("<div><pre>x</pre>kept <span hidden>x</span>too</div>\n")
            .text()
            .trim(),
        "kept too"
    );
}

#[test]
fn deeply_nested_html_is_read_without_recursion() {
    let source = format!("{}deep\n", "<div>".repeat(50_000));
    assert_eq!(prose(&source).words(), 1);
}

#[test]
fn deeply_nested_admonitions_are_reported_without_recursion() {
    let mut source = String::new();
    for depth in 0..1_500 {
        source.push_str(&"\t".repeat(depth));
        source.push_str("!!! n\n\n");
    }
    assert_eq!(prose(&source).unread().len(), 1);
}

#[test]
fn excluded_html_elements_end_where_html_ends_them() {
    for source in [
        "<p hidden>x\n<p>kept\n",
        "<p hidden><b>x\n<div>kept</div>\n",
        "<ul>\n<li hidden>x\n<li>kept\n</ul>\n",
        "<div><span hidden>x</div>\n<div>kept</div>\n",
        "<dl>\n<dt hidden>x\n<dd>kept\n</dl>\n",
        "<table>\n<tr hidden><td>x\n<tr><td>kept\n</table>\n",
        "<table>\n<tr><td hidden>x<td>kept\n</table>\n",
        "<table>\n<caption hidden>x\n<tr><td>kept\n</table>\n",
        "<div><ruby><rt hidden>x<rt>kept</ruby></div>\n",
        "<div><select><optgroup hidden><option>x<optgroup><option>kept</select></div>\n",
        "<div><svg hidden/>kept</div>\n",
        "<h2 hidden>x<h3>kept</h3>\n",
        "<div><button hidden>x<button>kept</button></div>\n",
        "<ul>\n<li hidden>x<ul><li>x<li>x</ul>x\n<li>kept\n</ul>\n",
    ] {
        assert_eq!(prose(source).text().trim(), "kept", "{source:?}");
    }
}

#[test]
fn an_entity_after_a_stray_ampersand_keeps_its_source_bytes() {
    for (prefix, entity) in [
        ("a &", "&mdash;"),
        ("a &&& b <", "&#8212;"),
        ("&amp;", "&mdash;"),
        ("a </>", "&mdash;"),
    ] {
        let html = format!("<div>{prefix}{entity} c</div>");
        let start = html.find(entity).unwrap();
        assert_eq!(dashes(&html), [(start, entity)], "{html}");
    }
}

#[test]
fn stray_markup_characters_keep_their_source_bytes() {
    for text in [
        "a & b",
        "a &< b",
        "a <& b",
        "a <\tb",
        "a &\tb",
        "a <&lt; b",
        "a &&amp; b",
        "a &#",
    ] {
        let source = format!("<div>{text}</div>");
        let view = prose(&source);
        for stray in ["&", "<"] {
            for found in view.find(stray).unwrap() {
                let spelled = &source[found.spans[0].clone()];
                assert!(
                    [stray, "&lt;", "&amp;"].contains(&spelled),
                    "{source:?}: {spelled:?}"
                );
            }
        }
    }
}

#[test]
fn text_after_an_invalid_character_reference_is_kept() {
    for text in ["a &#word b", "a &#xword b", "a &#\u{e9}t\u{e9} b"] {
        assert_eq!(prose(&format!("<div>{text}</div>")).text().trim(), text);
    }
}

#[test]
fn text_after_an_empty_end_tag_keeps_its_source_bytes() {
    let source = "<div></>word\u{2014}&&fjlig;</div>";
    let view = prose(source);
    for (text, spelled) in [("word", "word"), ("\u{2014}", "\u{2014}"), ("f", "&fjlig;")] {
        let found = view.find(text).unwrap();
        assert_eq!(&source[found[0].spans[0].clone()], spelled);
    }
}

#[test]
fn footnote_bodies_are_read_whether_or_not_they_are_referenced() {
    for source in [
        "# Title\n\n[^1]: Word\u{2014}dash\n",
        "Text[^1].\n\n[^1]: \u{e9}t\u{e9} word\u{2014}dash\n",
        "Text[^1].\n\n[^1]: First\n\n    Second\u{2014}dash\n",
        "> [^note]: quoted\u{2014}note\n",
    ] {
        assert_eq!(
            dashes(source),
            [(source.find('\u{2014}').unwrap(), "\u{2014}")],
            "{source:?}"
        );
    }
    let document = Document::parse("End.[^a] Next.\n\n[^a]: Note\n\n[link]: target\n");
    assert_eq!(document.prose().text().trim(), "End. Next. Note");
    let kinds: Vec<_> = document.nodes().iter().map(Node::kind).collect();
    assert!(kinds.contains(&&NodeKind::FootnoteReference("a".into())));
    assert!(kinds.contains(&&NodeKind::FootnoteDefinition("a".into())));
    assert_eq!(document.reference_definitions().len(), 1);
}

#[test]
fn indented_text_after_an_admonition_is_reported_as_unread() {
    for (source, body) in [
        ("!!! note\n\n    Body text\n", "Body text"),
        ("!!! note \"Title\"\n    First\n\n    Second\n", "Second"),
        ("??? tip\n\n    Body\n", "Body"),
        ("???+ tip\n\n    Body\n", "Body"),
        ("=== \"Tab\"\n\n    Body\n", "Body"),
        ("!!!note\n\n    Body\n", "Body"),
        ("??? \"Title only\"\n\n    Body\n", "Body"),
        ("- item\n\n  !!! note\n\n      Body\n", "Body"),
        ("> !!! note\n>\n>     Body\n", "Body"),
        ("!!! note\n\n    !!! tip\n\n        Nested\n", "Nested"),
    ] {
        let view = prose(source);
        let [region] = view.unread() else {
            panic!("{source:?}: {:?}", view.unread());
        };
        assert!(source[region.span.clone()].contains(body), "{source:?}");
        assert!(region.reason.contains("admonition"));
    }
}

#[test]
fn ordinary_code_is_not_reported_as_unread() {
    for source in [
        "Text\n\n    code\n",
        "```\n!!! note\n```\n\n    code\n",
        "!!! note\n    Read text\n",
        "!!! note\n    Run:\n\n    ```sh\n    ls files\n    ```\n",
        "!!! note\n\n```\nfenced\n```\n",
        "!!! note\n\n    ```sh\n    ls files\n    ```\n",
        "!!! note\n\nText\n\n    code\n",
        "Wow!!! Really\n\n    code\n",
        "!!!Important!!!\n\n    code\n",
        "???What is this???\n\n    code\n",
        "!!! note\n\n    <!-- comment -->\n",
        "a === \"b\"\n\n    code\n",
    ] {
        assert!(prose(source).unread().is_empty(), "{source:?}");
    }
}
