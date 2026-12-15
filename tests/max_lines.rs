//! `omnicaliber/max-lines`: limit how many lines a text file has.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;

use common::Primary;
use omnicaliber_core::{
    artifacts::structured::Selection,
    cancellation::Cancellation,
    config::Config,
    execution::{
        run_results::{Diagnostic as Finding, RunReport},
        views::{FileInput, FileRequest, HostServices, inapplicable, lint_file},
    },
    finding_management::baseline::Baseline,
    formats::Format,
    rules::Rule,
};
use serde_json::json;

fn max_lines(max: usize) -> Rule {
    common::rule("omnicaliber/max-lines", json!({ "max": max }))
}

fn format(name: &str) -> Format {
    Format::from_name(name).unwrap()
}

fn check(format: Format, source: &[u8], rules: &[Rule]) -> Result<RunReport, String> {
    let selection = Selection::default().compile()?;
    let request = FileRequest {
        format,
        input: FileInput::Bytes(source),
        rules,
        selection: &selection,
        types: None,
        project: None,
        workers: None,
        left_out: &[],
        unread_is_reported: false,
        file_sets: None,
        linked: None,
    };
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(lint_file(
            request,
            HostServices::default(),
            &Cancellation::default(),
        ))
}

fn lint_as(name: &str, source: &str, max: usize) -> Vec<Finding> {
    common::findings(check(format(name), source.as_bytes(), &[max_lines(max)]).unwrap()).unwrap()
}

fn lint(source: &str, max: usize) -> Vec<Finding> {
    lint_as("markdown", source, max)
}

/// `count` numbered lines, without a final line ending.
fn lines(count: usize, ending: &str) -> String {
    (1..=count)
        .map(|line| format!("Line {line}."))
        .collect::<Vec<_>>()
        .join(ending)
}

#[test]
fn only_a_document_past_the_limit_is_reported() {
    for ending in ["\n", "\r\n", "\r"] {
        for last in ["", ending] {
            let at_limit = format!("{}{last}", lines(200, ending));
            assert!(lint(&at_limit, 200).is_empty(), "{ending:?} {last:?}");

            let over = format!("{}{last}", lines(201, ending));
            let findings = lint(&over, 200);
            assert_eq!(findings.len(), 1, "{ending:?} {last:?}");
            assert_eq!(&over[findings[0].span()], "Line 201.");
            assert_eq!(
                findings[0].message,
                "The file's line count is 201, above the configured limit of 200."
            );
        }
    }
}

#[test]
fn one_finding_marks_the_first_line_past_the_limit() {
    let source = lines(9, "\n");
    let findings = lint(&source, 3);
    assert_eq!(findings.len(), 1);
    assert_eq!(&source[findings[0].span()], "Line 4.");
    assert!(findings[0].message.contains("line count is 9"));
}

#[test]
fn an_empty_document_has_no_lines() {
    assert!(lint("", 0).is_empty());
    assert_eq!(lint("\n", 0).len(), 1);
}

#[test]
fn frontmatter_blank_lines_comments_and_code_count() {
    let front_matter = "---\nname: example\ndescription: An example.\n---\n";
    let source = format!("{front_matter}{}\n", lines(497, "\n"));
    assert!(lint(&source, 501).is_empty());
    let findings = lint(&source, 500);
    assert_eq!(findings.len(), 1);
    assert_eq!(&source[findings[0].span()], "Line 497.");

    let source = "Text.\n\n<!-- note -->\n\n```sh\n\nls\n```\n";
    assert!(lint(source, 8).is_empty());
    assert_eq!(lint(source, 7).len(), 1);
}

#[test]
fn a_blank_line_past_the_limit_is_reported_through_the_next_text() {
    for (source, expected) in [
        ("One.\n\n\n  Four.\nFive.\n", "\n\n  Four."),
        ("One.\r\n\r\nThree.", "\r\nThree."),
        ("One.\n\n\n", "\n\n"),
    ] {
        let findings = lint(source, 1);
        assert_eq!(findings.len(), 1);
        assert_eq!(&source[findings[0].span()], expected);
        assert_eq!(findings[0].primary().line, 2);
    }
}

#[test]
fn a_baseline_accepts_an_unchanged_document() {
    for source in ["One.\nTwo.\n", "One.\n\nThree.\n", "One.\n\n\n"] {
        let run = || {
            let mut report = check(format("markdown"), source.as_bytes(), &[max_lines(1)]).unwrap();
            report.identify("doc.md");
            report
        };
        let baseline = Baseline::from_report(&run()).unwrap();
        let mut report = run();
        baseline.apply(&mut report).unwrap();
        let findings = report.artifacts()[0].findings();
        assert_eq!(findings.len(), 1);
        assert!(findings[0].accepted(), "{source:?}");
    }
}

#[test]
fn a_directive_applies_at_the_first_line_past_the_limit() {
    let disable = "<!-- omnicaliber-disable omnicaliber/max-lines -->\n";
    let enable = "<!-- omnicaliber-enable omnicaliber/max-lines -->\n";
    let body = lines(5, "\n");
    assert!(lint(&format!("{disable}{body}"), 3).is_empty());
    assert_eq!(lint(&format!("{disable}{enable}{body}"), 3).len(), 1);
    // A directive below the reported line is too late.
    assert_eq!(lint(&format!("{body}\n{disable}"), 3).len(), 1);
}

#[test]
fn overrides_give_paths_different_limits() {
    let config: Config = serde_json::from_value(json!({"rules": {}, "overrides": [
        {"files": ["AGENTS.md"], "rules": {"omnicaliber/max-lines": {"options": {"max": 2}}}},
        {"files": ["skills/*/SKILL.md"], "rules": {"omnicaliber/max-lines": {"options": {"max": 4}}}},
    ]}))
    .unwrap();
    let root = std::env::current_dir().unwrap();
    let compiled = config.compile(common::registry(), &root).unwrap();
    let source = lines(3, "\n");
    for (path, expected) in [
        ("AGENTS.md", 1),
        ("skills/example/SKILL.md", 0),
        ("README.md", 0),
    ] {
        let rules: Vec<_> = compiled
            .select(Some(&root.join(path)), &[])
            .unwrap()
            .builtin
            .into_iter()
            .filter(|rule| rule.id() == "omnicaliber/max-lines")
            .collect();
        let report = check(format("markdown"), source.as_bytes(), &rules).unwrap();
        let findings = common::findings(report).unwrap();
        assert_eq!(findings.len(), expected, "{path}");
    }
}

#[test]
fn the_limit_is_required_and_cannot_be_negative() {
    for options in [json!({}), json!({"max": -1}), json!({"max": 1.5})] {
        assert!(
            common::registry()
                .validate("omnicaliber/max-lines", options.clone())
                .is_err(),
            "{options}"
        );
    }
}

/// Three lines in every text format, with the third line's text.
const THREE_LINES: [(&str, &str, &str); 13] = [
    ("markdown", "One.\n\nThree.\n", "Three."),
    ("mdx", "One.\n\nThree.\n", "Three."),
    ("text", "One.\n\nThree.\n", "Three."),
    (
        "html",
        "<!doctype html>\n<title>T</title>\n<p>Text.</p>\n",
        "<p>Text.</p>",
    ),
    ("json", "{\n  \"a\": 1\n}\n", "}"),
    (
        "jsonl",
        "{\"a\": 1}\n{\"a\": 2}\n{\"a\": 3}\n",
        "{\"a\": 3}",
    ),
    ("yaml", "a: 1\nb: 2\nc: 3\n", "c: 3"),
    ("toml", "a = 1\nb = 2\nc = 3\n", "c = 3"),
    ("csv", "a,b\n1,2\n3,4\n", "3,4"),
    ("email", "From: a@example.com\n\nText.\n", "Text."),
    (
        "svg",
        "<svg xmlns=\"http://www.w3.org/2000/svg\">\n<g/>\n</svg>\n",
        "</svg>",
    ),
    ("rust", "fn a() {\n    b();\n}\n", "}"),
    ("python", "a = 1\nb = 2\nc = 3\n", "c = 3"),
];

#[test]
fn every_text_format_counts_the_lines_of_the_file() {
    for (name, source, third) in THREE_LINES {
        assert!(lint_as(name, source, 3).is_empty(), "{name}");
        let findings = lint_as(name, source, 2);
        assert_eq!(findings.len(), 1, "{name}");
        assert_eq!(&source[findings[0].span()], third, "{name}");
        assert_eq!(findings[0].primary().line, 3, "{name}");
    }
}

#[test]
fn every_format_either_counts_lines_or_skips_the_rule() {
    for format in Format::all() {
        let skipped = inapplicable(format, None, &[max_lines(1)], false).unwrap();
        assert_eq!(skipped.is_empty(), format.is_text(), "{}", format.name());
    }
    // Text extracted from a PDF has lines that the file doesn't.
    for name in ["pdf", "docx", "image", "audio", "website"] {
        assert!(!format(name).is_text(), "{name}");
    }
}

#[test]
fn malformed_input_keeps_its_line_count_beside_the_parse_error() {
    for (name, source) in [
        ("json", "{\n\"a\":\n"),
        ("yaml", "a: [\nb: 2\n"),
        ("mdx", "One.\n\n<Open>\n"),
        ("svg", "<svg>\n<g>\n"),
    ] {
        let report = check(format(name), source.as_bytes(), &[max_lines(1)]).unwrap();
        let [artifact] = report.artifacts() else {
            panic!("{name}: one artifact");
        };
        assert_eq!(artifact.findings().len(), 1, "{name}");
        assert_eq!(artifact.failures().len(), 1, "{name}");
        assert!(!artifact.is_complete(), "{name}");
    }
}

#[test]
fn a_file_that_is_not_utf8_fails() {
    // No view decodes TOML, so the file itself has to fail.
    for name in ["text", "toml"] {
        let error = check(format(name), b"One.\n\xff\n", &[max_lines(1)]);
        assert!(error.unwrap_err().contains("utf-8"), "{name}");
    }
}

#[test]
fn a_directive_exempts_every_format_with_comments() {
    for (name, comment, body) in [
        ("mdx", "{/* @ */}", "\nOne.\n\nTwo.\n"),
        ("html", "<!-- @ -->", "<p>One.</p>\n<p>Two.</p>\n"),
        (
            "svg",
            "<!-- @ -->",
            "<svg xmlns=\"http://www.w3.org/2000/svg\">\n</svg>\n",
        ),
        ("yaml", "# @", "a: 1\nb: 2\n"),
        ("yaml", "# <!-- @ -->", "a: 1\nb: 2\n"),
        ("toml", "# <!-- @ -->", "a = 1\nb = 2\n"),
        ("toml", "# @", "a = 1\nb = 2\n"),
        ("python", "# @", "a = 1\nb = 2\n"),
        ("python", "# <!-- @ -->", "a = 1\nb = 2\n"),
        ("rust", "/* <!-- @ --> */", "fn a() {\n}\n"),
        ("rust", "// @", "fn a() {\n}\n"),
    ] {
        let source = |directive: &str| format!("{}\n{body}", comment.replace('@', directive));
        assert_eq!(lint_as(name, &source("A note."), 2).len(), 1, "{name}");
        for directive in [
            "omnicaliber-disable omnicaliber/max-lines",
            "omnicaliber-disable",
        ] {
            let source = source(directive);
            assert!(lint_as(name, &source, 2).is_empty(), "{name} {directive}");
            // A used directive isn't reported as unused.
            let rules = [
                max_lines(2),
                common::rule("omnicaliber/unused-suppression", json!({})),
            ];
            if inapplicable(format(name), None, &rules, false)
                .unwrap()
                .is_empty()
            {
                let report = check(format(name), source.as_bytes(), &rules).unwrap();
                let findings = common::findings(report).unwrap();
                assert!(findings.is_empty(), "{name} {directive}: {findings:?}");
            }
        }
    }
}

#[test]
fn a_document_directive_that_hides_nothing_is_unused() {
    let rules = [
        max_lines(9),
        common::rule("omnicaliber/unused-suppression", json!({})),
    ];
    for name in ["markdown", "html"] {
        let source = "<!-- omnicaliber-disable omnicaliber/max-lines -->\n\n<p>Text.</p>\n";
        let findings =
            common::findings(check(format(name), source.as_bytes(), &rules).unwrap()).unwrap();
        assert_eq!(findings.len(), 1, "{name}");
        assert_eq!(
            findings[0].rule_id.as_str(),
            "omnicaliber/unused-suppression"
        );
    }
}

#[test]
fn an_invalid_directive_is_reported_once_and_hides_nothing() {
    for (name, comment) in [
        ("markdown", "<!-- omnicaliber-disable Bad! -->\n"),
        ("toml", "# omnicaliber-disable Bad!\n"),
        ("python", "# omnicaliber-disable Bad!\n"),
    ] {
        let source = format!("{comment}\n\n\n");
        let report = check(format(name), source.as_bytes(), &[max_lines(1)]).unwrap();
        let artifact = &report.artifacts()[0];
        assert_eq!(artifact.findings().len(), 1, "{name}");
        assert_eq!(artifact.failures().len(), 1, "{name}");
    }
}

#[test]
fn another_rule_on_the_comments_does_not_hide_an_invalid_directive() {
    let rules = [
        max_lines(1),
        common::rule("omnicaliber/no-em-dash", json!({})),
    ];
    for comment in [
        "# omnicaliber-disable Bad!",
        "# <!-- omnicaliber-disable Bad! -->",
    ] {
        let source = format!("{comment}\na = 1\n");
        let report = check(format("python"), source.as_bytes(), &rules).unwrap();
        let artifact = &report.artifacts()[0];
        assert_eq!(artifact.findings().len(), 1, "{comment}");
        assert_eq!(artifact.failures().len(), 1, "{comment}");
    }
}

#[test]
fn a_region_can_end_in_the_other_comment_form() {
    let source = "# <!-- omnicaliber-disable -->\n# omnicaliber-enable\na = 1\n";
    assert_eq!(lint_as("python", source, 2).len(), 1);
}

#[test]
fn text_shortens_a_long_excerpt_that_a_baseline_matches_in_full() {
    use omnicaliber_core::reporting::{Detail, write_diagnostic};

    let run = |source: &str| check(format("markdown"), source.as_bytes(), &[max_lines(3)]).unwrap();
    let text = |source: &str, detail| {
        let mut output = Vec::new();
        for finding in common::findings(run(source)).unwrap() {
            write_diagnostic(&mut output, "a.md", &finding, detail).unwrap();
        }
        String::from_utf8(output).unwrap()
    };
    let source = format!("{}\u{e9} last", "\n".repeat(200_000));
    let readable = text(&source, Detail::Readable);
    assert!(readable.len() < 2_000, "{} bytes", readable.len());
    assert!(
        readable.contains(r#"\n" [characters left out: 199363] "\n"#),
        "{readable}"
    );
    assert!(readable.ends_with("\\n\u{e9} last\"\n"), "{readable}");
    assert!(text(&source, Detail::Evidence).len() > 400_000);

    // Only the part that text leaves out differs.
    let changed = format!(
        "{} {}\u{e9} last",
        "\n".repeat(100_000),
        "\n".repeat(99_999)
    );
    assert_eq!(
        text(&changed, Detail::Readable).lines().nth(1),
        readable.lines().nth(1)
    );
    let baseline = Baseline::from_report(&run(&source)).unwrap();
    for (source, accepted) in [(&source, true), (&changed, false)] {
        let mut report = run(source);
        baseline.apply(&mut report).unwrap();
        assert_eq!(report.artifacts()[0].findings()[0].accepted(), accepted);
    }
}

#[test]
fn text_keeps_an_excerpt_at_the_length_limit() {
    for (length, shortened) in [(640, false), (641, true)] {
        let source = format!("a\n{}", "\u{e9}".repeat(length));
        let finding = lint(&source, 1).remove(0);
        let mut output = Vec::new();
        omnicaliber_core::reporting::write_diagnostic(
            &mut output,
            "a.md",
            &finding,
            omnicaliber_core::reporting::Detail::Readable,
        )
        .unwrap();
        let output = String::from_utf8(output).unwrap();
        assert_eq!(output.contains("[characters left out: 1]"), shortened);
        assert_eq!(output.matches('\u{e9}').count(), 640);
    }
}

#[test]
fn protected_rules_have_distinct_baseline_entries_for_a_bare_directive() {
    let run = |allow_dash| {
        let config: Config = serde_json::from_value(json!({"rules": {
            "omnicaliber/max-lines": {"options":{"max":10},"allow_inline_suppression":false},
            "omnicaliber/no-em-dash": {"allow_inline_suppression":allow_dash}
        }}))
        .unwrap();
        let rules = config.select(common::registry(), &[]).unwrap();
        let mut report = check(
            format("markdown"),
            b"<!-- omnicaliber-disable: fixture -->\n",
            &rules,
        )
        .unwrap();
        report.identify("doc.md");
        report
    };
    let baseline = Baseline::from_report(&run(true)).unwrap();
    let mut report = run(false);
    baseline.apply(&mut report).unwrap();
    let findings = report.artifacts()[0].findings();
    assert_eq!(findings.len(), 2);
    for finding in findings {
        assert_eq!(
            finding.accepted(),
            finding.finding_code.as_deref() == Some("omnicaliber/max-lines")
        );
    }
}
