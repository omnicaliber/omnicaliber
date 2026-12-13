//! MDX parsing, prose, headings, links, comments, and failures.
#![allow(
    clippy::unwrap_used,
    reason = "test fixtures should fail at the broken expectation"
)]
use omnicaliber_core::{
    artifacts::{
        headings::{HeadingArtifact, HeadingLocation},
        markdown::{Document, NodeKind, Syntax},
        text::ProseArtifact,
    },
    finding_management::suppressions::Suppressions,
};

fn parse(source: &str) -> Document<'_> {
    Document::parse_mdx(source).unwrap_or_else(|error| panic!("{source:?}: {error}"))
}

/// The prose, with its blocks separated by `|` and its spaces collapsed.
fn prose(source: &str) -> String {
    let view = parse(source).prose();
    view.blocks()
        .map(|block| {
            view.text()[block]
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .filter(|block| !block.is_empty())
        .collect::<Vec<_>>()
        .join("|")
}

/// The source that backs each match of `pattern`.
fn evidence<'a>(source: &'a str, pattern: &str) -> Vec<(usize, &'a str)> {
    parse(source)
        .prose()
        .find(pattern)
        .unwrap()
        .into_iter()
        .flat_map(|found| found.spans)
        .map(|span| (span.start, &source[span]))
        .collect()
}

#[test]
fn reads_component_children_and_leaves_out_code() {
    for (source, expected) in [
        (
            "import A from 'a'\n\nText <Note>in a note</Note> end.\n",
            "Text in a note end.",
        ),
        (
            "<Tabs>\n  <Tab title=\"Not read\">\n\n    # Head\n\n        Deep text\n  </Tab>\n</Tabs>\n",
            "Head|Deep text",
        ),
        (
            "export const a = {\n\n  b: 'no — text'\n}\n\nText\n",
            "Text",
        ),
        ("One {1 + 1} two\n\n{'no'}\n\nThree\n", "One two|Three"),
        (
            "{'}'} a\n\n{/* } */}\n\n{/[}]/.test(b)}\n\nText\n",
            "a|Text",
        ),
        ("<A b={`}`} {...c} />\n\nText\n", "Text"),
        ("One\n\n```js\nno\n```\n\nTwo `no` three\n", "One|Two three"),
        ("pre<>fix</> and <b>bo</b>ld\n", "prefix and bold"),
        ("a<Kbd>b</Kbd>c\n", "a b c"),
        ("<li>one</li><li>two</li>\n", "one|two"),
        ("- one\n- two\n\n> quoted\n> text\n", "one|two|quoted text"),
        // Elements follow the same lists as HTML. Components don't.
        (
            "a <code>no</code> b <Code>yes</Code>\n\n<pre>\nno\n</pre>\n",
            "a b yes",
        ),
        (
            "<p hidden>no</p>\n\n<p hidden={a}>yes</p>\n\n<Tab hidden>also</Tab>\n",
            "yes|also",
        ),
        (
            "Text[^1] ends\n\n[^1]: A note\n\n    and more\n",
            "Text ends|A note|and more",
        ),
        (
            "![An *image* here](a.png) and [a link][b]\n\n[b]: https://example.com 'no'\n",
            "An image here and a link",
        ),
        ("---\ntitle: Not {read <\n---\n\nText\n", "Text"),
    ] {
        assert_eq!(prose(source), expected, "{source:?}");
    }
}

#[test]
fn evidence_has_original_positions() {
    let source = "---\na: b\n---\n\n<Tabs>\r\n  <Tab>\r\n    é &mdash; \\* x\r\n    > q — r  \r\n    > s\r\n  </Tab>\r\n</Tabs>\r\n";
    let entity = source.find("&mdash;").unwrap();
    let literal = source.find('\u{2014}').unwrap();
    assert_eq!(
        evidence(source, "\u{2014}"),
        [(entity, "&mdash;"), (literal, "\u{2014}")]
    );
    let star = source.find("* x").unwrap();
    assert_eq!(evidence(source, "* x"), [(star, "* x")]);

    assert_eq!(
        evidence("\\\\[a] \u{2014} b\n", "[a] \u{2014}"),
        [(2, "[a] \u{2014}")]
    );

    // A double-encoded entity decodes once.
    assert_eq!(evidence("a &amp;amp; b\n", "&amp;"), [(2, "&amp;amp;")]);
    assert_eq!(
        evidence("\u{feff}![a *b* c](d)\n", "a b c"),
        [(5, "a "), (8, "b"), (10, " c")]
    );
    for node in parse(source).nodes() {
        assert!(source.get(node.span()).is_some(), "{node:?}");
    }
}

#[test]
fn rules_see_markdown_structure() {
    let source = "# One\n\n<Tab>\n  ## Two\n\n  [a][r] [b](c.md 'T') [r][]\n</Tab>\n\n[r]: https://example.com\n[r]: https://example.org\n";
    let document = parse(source);
    assert_eq!(document.syntax(), Syntax::Mdx);
    let facts = document.heading_facts().unwrap();
    let headings: Vec<_> = facts
        .headings()
        .iter()
        .map(|heading| match &heading.location {
            HeadingLocation::Text(span) => (heading.level.get(), source[span.clone()].trim()),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(headings, [(1, "# One"), (2, "## Two")]);
    let links: Vec<_> = document
        .nodes()
        .iter()
        .filter_map(|node| match node.kind() {
            NodeKind::Link(link) => Some((link.destination.as_ref(), &source[node.span()])),
            _ => None,
        })
        .collect();
    assert_eq!(
        links,
        [
            ("https://example.com", "[a][r]"),
            ("c.md", "[b](c.md 'T')"),
            ("https://example.com", "[r][]")
        ]
    );
    assert_eq!(document.reference_definitions().len(), 1);
}

#[test]
fn malformed_input_fails_where_it_starts() {
    for (source, line, message) in [
        ("a\n\n<Tab>\n", 4, "Expected a closing tag for `<Tab>`"),
        ("<A>\n\n<B></A>\n", 3, "Unexpected closing tag `</A>`"),
        ("a\n\n<!-- b -->\n", 3, "use `{/* text */}`"),
        ("<https://example.com>\n", 1, "use `[text](url)`"),
        (
            "a\n\nimport a few words\n\nb\n",
            3,
            "expected a JavaScript `import`",
        ),
        ("a\n\n{b c}\n\nd\n", 3, "expected a JavaScript expression"),
        (
            "{\n  a\n}\n\n{\n  b c\n}\n\nd\n",
            5,
            "expected a JavaScript expression",
        ),
        ("a\n\n{\n", 4, "expected a corresponding closing brace"),
        ("a\n\n<A b={} />\n", 3, "expected a JavaScript expression"),
        ("---\na: [\n---\n", 3, ""),
        ("---\na: b\n", 1, "front matter"),
    ] {
        let error = Document::parse_mdx(source).unwrap_err();
        assert_eq!(error.position.line, line, "{source:?}: {error}");
        assert!(error.message.contains(message), "{source:?}: {error}");
    }
}

/// `markdown` panics on this input in debug builds. A release build accepts it.
#[test]
fn a_parser_crash_is_a_failure() {
    if cfg!(debug_assertions) {
        let error = Document::parse_mdx("a\n\n[<>a](c)\n").unwrap_err();
        assert!(error.message.contains("crashed"), "{error}");
    }
}

#[test]
fn text_in_javascript_is_unread() {
    let source = "{a && <p>Some text</p>}\n\n{a && <B />}\n\nexport const C = () => <p>More</p>\n";
    let document = parse(source);
    let view = document.prose();
    let unread: Vec<_> = view
        .unread()
        .iter()
        .map(|region| &source[region.span.clone()])
        .collect();
    assert_eq!(
        unread,
        [
            "{a && <p>Some text</p>}",
            "export const C = () => <p>More</p>"
        ]
    );
}

#[test]
fn comments_hold_suppressions() {
    let source = "{/* omnicaliber-disable-next-line a/b */}\nbad\n\nbad {/* omnicaliber-disable-line */}\n\n> {/*\n> omnicaliber-disable\n> */}\n>\n> bad\n\n{/* omnicaliber-enable */}\n\nbad {b /* omnicaliber-disable-line */}\n";
    let document = parse(source);
    let suppressions = Suppressions::new(&document);
    assert_eq!(suppressions.errors(), &[] as &[String]);
    let suppressed: Vec<_> = source
        .match_indices("bad")
        .map(|(offset, _)| suppressions.suppressed(&document, "a/b", offset))
        .collect();
    assert_eq!(suppressed, [true, true, true, false]);

    // An unused directive spans its braces, so deleting it leaves valid MDX.
    let source = "a {/* omnicaliber-disable-line */}\n\n{/* omnicaliber-disable-line */ /* b */}\n";
    let document = parse(source);
    let unused = Suppressions::new(&document).unused(&std::collections::HashSet::from(["a/b"]));
    let spans: Vec<_> = unused
        .iter()
        .map(|directive| &source[directive.span.clone()])
        .collect();
    assert_eq!(
        spans,
        [
            "{/* omnicaliber-disable-line */}",
            "/* omnicaliber-disable-line */"
        ]
    );
}

#[test]
fn replacements_keep_the_syntax() {
    let source = "<Tab>\n  utilize {utilize}\n</Tab>\n";
    let document = parse(source);
    let found = document.prose().find("utilize").unwrap();
    assert_eq!(found.len(), 1);
    let replaced = document.prose_replacements(&[(found[0].text.clone(), "use")]);
    assert_eq!(replaced, [Some("use".to_owned())]);
}

#[test]
fn deep_nesting_does_not_overflow_the_stack() {
    let source = format!("{}deep{}\n", "<a>".repeat(3000), "</a>".repeat(3000));
    assert_eq!(prose(&source), "deep");
}

/// The tokenizer asks about this export again at each blank line.
#[test]
fn long_data_exports_are_read() {
    let source = format!(
        "export const a = {{\n{}}}\n\nText\n",
        "\n  b: '}',\n".repeat(400)
    );
    assert_eq!(parse(&source).prose().text().trim(), "Text");
}

/// Each row ends in a brace, where the tokenizer asks whether the prop is done.
#[test]
fn long_props_are_read() {
    let rows = "  {a: 'x', b: <b>it's</b>}, // row\n".repeat(1500);
    for wrapper in ["<T rows={[\n", "<T title=\"(\" rows={[\n"] {
        let source = format!("{wrapper}{rows}]}} />\n\nText\n");
        assert_eq!(parse(&source).prose().text().trim(), "Text");
    }
}

#[test]
fn unmatched_brackets_in_text_do_not_hide_prose() {
    for javascript in [
        "export const a = <p>:(</p>",
        "export const a = 1 // (",
        "{/* ( */}",
        "{<p>:(</p>}",
        "<A b={<p>:(</p>} />",
    ] {
        let source = format!("{javascript}\n\nWords\n\n{{b}}\n\nMore )\n");
        let text = parse(&source).prose().text().to_owned();
        assert!(
            text.contains("Words") && text.contains("More"),
            "{source}: {text:?}"
        );
    }
}

#[test]
fn text_in_props_and_strings_is_unread() {
    for (source, count) in [
        ("<A b={<p>Some text</p>} />\n", 1),
        ("a <A {...{b: <p>Some text</p>}} />\n", 1),
        ("<A>{\"Some text\"}</A>\n", 1),
        ("<A b={1} c=\"text\">{\" \"}</A>\n", 0),
    ] {
        assert_eq!(parse(source).prose().unread().len(), count, "{source}");
    }
}

#[test]
fn errors_after_front_matter_agree_on_positions() {
    let error = Document::parse_mdx("---\na: \u{e9}\n---\n\n<Tab>\n").unwrap_err();
    assert!(error.to_string().contains("(5:1)"), "{error}");
}
