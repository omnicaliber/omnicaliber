//! Email address facts across formats, their gaps, and the policy that reads them.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;
use omnicaliber_core::artifacts::{
    email_addresses::{Context, EmailAddressArtifact, EmailAddressFacts, Form},
    html,
    markdown::Document,
};
use serde_json::json;

const POLICY: &str = "omnicaliber/email-address-policy";

/// Each address with its form, its context, and the source that its span covers.
fn summary<'a>(
    source: &'a str,
    facts: &EmailAddressFacts,
) -> Vec<(String, Form, Context, &'a str)> {
    facts
        .addresses()
        .iter()
        .map(|found| {
            (
                found.address.clone(),
                found.form,
                found.context,
                &source[found.span.clone()],
            )
        })
        .collect()
}

fn spellings<'a>(source: &'a str, facts: &EmailAddressFacts) -> Vec<(String, &'a str)> {
    summary(source, facts)
        .into_iter()
        .map(|(address, _, _, source)| (address, source))
        .collect()
}

fn markdown(source: &str) -> EmailAddressFacts {
    Document::parse(source).email_addresses()
}

fn mdx(source: &str) -> EmailAddressFacts {
    Document::parse_mdx(source).unwrap().email_addresses()
}

fn web(source: &str) -> EmailAddressFacts {
    html::Document::parse(source).unwrap().email_addresses()
}

fn owned(found: &[(&str, &'static str)]) -> Vec<(String, &'static str)> {
    found
        .iter()
        .map(|(address, source)| ((*address).to_owned(), *source))
        .collect()
}

#[test]
fn markdown_links_autolinks_and_text_keep_their_own_locations() {
    let source = "Write <a@example.com>, [mail](mailto:a@example.com), or a@example.com. \
                  See [notes](a@example.md).\n";
    let facts = markdown(source);
    assert_eq!(
        summary(source, &facts),
        [
            (
                "a@example.com".into(),
                Form::Autolink,
                Context::Prose,
                "<a@example.com>"
            ),
            (
                "a@example.com".into(),
                Form::Mailto,
                Context::Prose,
                "[mail](mailto:a@example.com)"
            ),
            (
                "a@example.com".into(),
                Form::Text,
                Context::Prose,
                "a@example.com"
            ),
        ]
    );
    let ids: Vec<_> = facts.addresses().iter().map(|found| &found.id).collect();
    assert_eq!(ids, ["address-0", "address-1", "address-2"]);
    assert_eq!(facts.gaps(), []);
}

#[test]
fn a_link_label_repeats_only_its_own_address() {
    for (source, expected) in [
        (
            "[a@example.com](mailto:A@example.com)",
            &[("A@example.com", "[a@example.com](mailto:A@example.com)")][..],
        ),
        (
            "[b@example.com](mailto:a@example.com)",
            &[
                ("a@example.com", "[b@example.com](mailto:a@example.com)"),
                ("b@example.com", "b@example.com"),
            ],
        ),
        (
            "<a href=\"mailto:a@example.com\">a@example.com</a> a@example.com",
            &[
                ("a@example.com", "href=\"mailto:a@example.com\""),
                ("a@example.com", "a@example.com"),
            ],
        ),
    ] {
        assert_eq!(
            spellings(source, &markdown(source)),
            owned(expected),
            "{source}"
        );
    }
}

#[test]
fn markdown_text_is_read_as_a_reader_sees_it() {
    for (source, expected) in [
        (
            "a**b**@example.com",
            ("ab@example.com", "a**b**@example.com"),
        ),
        ("a&#64;example.com", ("a@example.com", "a&#64;example.com")),
        (
            "a\\_b@example.com",
            ("a_b@example.com", "a\\_b@example.com"),
        ),
    ] {
        assert_eq!(
            spellings(source, &markdown(source)),
            owned(&[expected]),
            "{source}"
        );
    }
}

#[test]
fn markdown_code_is_labeled() {
    let source = "`a@example.com`\n\n    b@example.com\n\n> ```\n> x\n> c@example.com\n> ```\n\n\
                  <pre>d@example.com <a href='mailto:e@example.com'>e</a></pre>\n";
    let facts = markdown(source);
    let found = summary(source, &facts);
    assert!(
        found.iter().all(|found| found.2 == Context::Code),
        "{found:?}"
    );
    let expected = [
        ("a@example.com", "a@example.com"),
        ("b@example.com", "b@example.com"),
        ("c@example.com", "c@example.com"),
        ("d@example.com", "d@example.com"),
        ("e@example.com", "href='mailto:e@example.com'"),
    ];
    assert_eq!(spellings(source, &facts), owned(&expected));
}

#[test]
fn markdown_omits_text_that_readers_do_not_see() {
    let source = "---\nowner: a@example.com\n---\n\n<!-- b@example.com -->\n\n\
                  <p hidden>c@example.com <a href=\"mailto:d@example.com\">d</a></p>\n\n\
                  <script>\"e@example.com\"</script>\n\n[unused]: mailto:f@example.com\n";
    let facts = Document::parse_with_front_matter(source)
        .unwrap()
        .email_addresses();
    assert!(facts.addresses().is_empty(), "{facts:?}");
    assert!(facts.gaps().is_empty(), "{facts:?}");
}

#[test]
fn an_indented_admonition_is_code_that_may_be_prose() {
    let source = "!!! note\n\n    Ask a@example.com.\n";
    let facts = markdown(source);
    assert_eq!(facts.addresses()[0].context, Context::Code);
    assert_eq!(facts.unread().len(), 1);
    assert_eq!(facts.gaps(), []);
    assert_eq!(markdown("!!! note\n\n    No address.\n").unread(), []);
}

#[test]
fn html_links_text_and_code_keep_their_own_locations() {
    let source = "<!doctype html><title>T</title><p><a href=\"mailto:a@example.com\">Mail</a> \
                  b&#64;example.com</p><pre>c@example.com</pre><kbd><a href='MAILTO:d@example.com'>d</a></kbd>\
                  <area href='mailto:e@example.com'><a href=\"notes@example.md\">x</a>\
                  <p hidden>f@example.com<a href='mailto:g@example.com'>g</a></p>\
                  <template><a href='mailto:h@example.com'>h</a></template><script>'i@example.com'</script>";
    let facts = web(source);
    assert_eq!(
        summary(source, &facts),
        [
            (
                "a@example.com".into(),
                Form::Mailto,
                Context::Prose,
                "href=\"mailto:a@example.com\""
            ),
            (
                "b@example.com".into(),
                Form::Text,
                Context::Prose,
                "b&#64;example.com"
            ),
            (
                "c@example.com".into(),
                Form::Text,
                Context::Code,
                "c@example.com"
            ),
            (
                "d@example.com".into(),
                Form::Mailto,
                Context::Code,
                "href='MAILTO:d@example.com'"
            ),
            (
                "e@example.com".into(),
                Form::Mailto,
                Context::Prose,
                "href='mailto:e@example.com'"
            ),
        ]
    );
    assert_eq!(facts.gaps(), []);
}

#[test]
fn mdx_reads_literal_links_and_reports_the_rest() {
    let source = "<a href=\"mailto:a@example.com\">a</a> <a href={'mailto:b@example.com'}>b</a> \
                  <a href={`mailto:${who}`}>c</a> <a href={page}>d</a>\n\n\
                  <Tab label={<b>e@example.com</b>}>f@example.com</Tab>\n\n{\"g@example.com\"}\n";
    let facts = mdx(source);
    let found: Vec<_> = facts
        .addresses()
        .iter()
        .map(|found| (found.address.as_str(), found.context))
        .collect();
    assert_eq!(
        found,
        [
            ("a@example.com", Context::Prose),
            ("b@example.com", Context::Prose),
            ("f@example.com", Context::Prose),
            ("g@example.com", Context::Code),
        ]
    );
    let gaps: Vec<_> = facts
        .gaps()
        .iter()
        .map(|gap| &source[gap.span.clone()])
        .collect();
    assert_eq!(gaps.len(), 2, "{gaps:?}");
    assert!(
        gaps[0].starts_with("<a href={`mailto:${who}`}>"),
        "{gaps:?}"
    );
    assert!(gaps[1].contains("e@example.com"), "{gaps:?}");
}

#[test]
fn code_indented_with_tabs_in_containers_keeps_exact_locations() {
    for source in [
        "- item\n\n\t\tcode a@example.com\n",
        "1. step\n\n\t\trun a@example.com\n",
        ">\t\tcode a@example.com\n",
        "- x\n\n  ```\n\ta@example.com\n  ```\n",
        "- > ~~~\r\n  > \ta@example.com\r\n  > ~~~\r\n",
    ] {
        let facts = markdown(source);
        assert!(facts.gaps().is_empty(), "{source:?}: {facts:?}");
        assert_eq!(
            summary(source, &facts),
            [(
                "a@example.com".into(),
                Form::Text,
                Context::Code,
                "a@example.com"
            )],
            "{source:?}"
        );
    }
    assert_eq!(markdown("- item\n\n\t\tcode\n").gaps(), []);
}

#[test]
fn mdx_code_in_containers_keeps_exact_locations() {
    let source = "> ```js a@example.com\n> x a@example.com\n> b@example.com\n> ```\n";
    let facts = mdx(source);
    let spans: Vec<_> = facts
        .addresses()
        .iter()
        .map(|found| found.span.clone())
        .collect();
    let a = source.rfind("a@").unwrap();
    let b = source.find("b@").unwrap();
    assert_eq!(spans, [a..a + 13, b..b + 13]);
}

#[test]
fn mdx_addresses_hidden_in_jsx_are_gaps() {
    for source in [
        "<Foo x={<p>a@example.com</p>}>\n\n```\nb@example.com\n```\n\n</Foo>",
        "<Foo x={<a href=\"mailto:a@example.com\"/>}/>",
        "<Foo x={<p>a&#64;example.com</p>}/>",
        "{<a href={`mailto:${who}`}>mail</a>}",
        "{<p>a&commat;example.com</p>}",
        "{<a href=\"mailto:a@example.com?cc=b%40example.com\">mail</a>}",
        "{<a href={`mailto:a@example.com,${other}`}>mail</a>}",
        "{<a href={\"mailto:a@example.com,\" + other}>mail</a>}",
    ] {
        assert_eq!(mdx(source).gaps().len(), 1, "{source}");
    }
    for source in [
        "<Foo x={<p>Hello</p>}/>",
        "{link.startsWith(\"mailto:\")}",
        "{links.filter(l => l.length < 5 && l.startsWith(\"mailto:\"))}",
        "{<a href=\"mailto:?subject=Hi\">Share</a>}",
        "<Foo f={() => a < b && go(\"a@example.com\")}/>",
        "{<a href=\"mailto:a@example.com\">mail</a>}",
    ] {
        assert!(mdx(source).gaps().is_empty(), "{source}");
    }
}

#[test]
fn recovered_and_uppercase_links_count_once() {
    let source = "<A HREF=\"mailto:a@example.com\"><abbr>x</abbr> a@example.com</A>";
    assert_eq!(markdown(source).addresses().len(), 1);
    assert_eq!(web(source).addresses().len(), 1);
    let area = "<area href=\"mailto:a@example.com\"> a@example.com <a href=\"/\">x</a>";
    assert_eq!(markdown(area).addresses().len(), 2);
    let copied = "<b><a href=\"mailto:a@example.com\"><div>x</b>y</div></a>";
    assert_eq!(web(copied).addresses().len(), 1);
}

#[test]
fn markdown_front_matter_is_text_unless_the_document_reads_it() {
    let source = "---\nauthor: a@example.com\n---\n\nText\n";
    assert_eq!(markdown(source).addresses().len(), 1);
    assert_eq!(mdx(source).addresses(), []);
}

/// The addresses that the policy reports.
fn reported(source: &str, options: serde_json::Value) -> Vec<String> {
    let document = Document::parse(source);
    common::lint(&document, &[common::rule(POLICY, options)])
        .unwrap()
        .into_iter()
        .map(|finding| finding.message.split('"').nth(1).unwrap().to_owned())
        .collect()
}

#[test]
fn the_denylist_always_wins_and_the_allowlist_admits_only_matches() {
    let source = "help@acme.com Old@Acme.com a@mail.acme.com a@notacme.com [x](mailto:bad@)\n";
    for (options, expected) in [
        (
            json!({"allowlist": ["ACME.com"]}),
            &["a@mail.acme.com", "a@notacme.com", "bad@"][..],
        ),
        (
            json!({"allowlist": ["*.acme.com"]}),
            &["help@acme.com", "Old@Acme.com", "a@notacme.com", "bad@"],
        ),
        (json!({"denylist": ["old@acme.com"]}), &["Old@Acme.com"]),
        (
            json!({"allowlist": ["acme.com", "*.acme.com"], "denylist": ["old@acme.com"]}),
            &["Old@Acme.com", "a@notacme.com", "bad@"],
        ),
    ] {
        assert_eq!(reported(source, options.clone()), expected, "{options}");
    }
}

#[test]
fn the_policy_reads_code_on_request() {
    let source = "a@example.com `b@example.com`\n";
    let policy = |code| json!({"denylist": ["example.com"], "include_code": code});
    assert_eq!(reported(source, policy(false)), ["a@example.com"]);
    assert_eq!(
        reported(source, policy(true)),
        ["a@example.com", "b@example.com"]
    );
}

#[test]
fn the_policy_honors_suppressions() {
    let source = format!(
        "<!-- omnicaliber-disable-next-line {POLICY} -->\na@example.com\n\nb@example.com\n"
    );
    assert_eq!(
        reported(&source, json!({"denylist": ["example.com"]})),
        ["b@example.com"]
    );
}
