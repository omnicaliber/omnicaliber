//! `omnicaliber/suppression-reason`, and the reasons that directives give.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;

use common::Primary;
use omnicaliber_core::{
    artifacts::structured::Selection,
    cancellation::Cancellation,
    execution::{
        run_results::RunReport,
        views::{FileInput, FileRequest, HostServices, lint_file},
    },
    formats::Format,
    rules::Rule,
};
use serde_json::json;

fn rule(id: &str) -> Rule {
    common::rule(id, json!({}))
}

fn check(format: &str, source: &str, rules: &[Rule]) -> RunReport {
    let selection = Selection::default().compile().unwrap();
    let request = FileRequest {
        format: Format::from_name(format).unwrap(),
        input: FileInput::Bytes(source.as_bytes()),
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
        .unwrap()
}

/// The text that each `suppression-reason` finding marks.
fn missing(format: &str, source: &str) -> Vec<String> {
    let report = check(format, source, &[rule("omnicaliber/suppression-reason")]);
    common::findings(report)
        .unwrap()
        .iter()
        .map(|finding| source[finding.span()].to_owned())
        .collect()
}

fn failures(format: &str, source: &str, rules: &[Rule]) -> Vec<String> {
    common::findings(check(format, source, rules)).unwrap_err()
}

#[test]
fn each_comment_form_needs_a_reason() {
    let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\">@</svg>\n";
    for (format, template) in [
        ("markdown", "<!-- @ -->\n\nText.\n"),
        ("markdown", "Text. <!--@-->\n"),
        ("mdx", "{/* @ */}\n\nText.\n"),
        // Only comment rules read these two.
        ("mdx", "export const a = 1;\n// @\n\nText.\n"),
        ("mdx", "Text {a /* @ */}\n"),
        ("html", "<!-- @ --><p>Text.</p>\n"),
        ("svg", &svg.replace('@', "<!-- @ -->")),
        ("yaml", "# @\na: 1\n"),
        ("toml", "# @\na = 1\n"),
        ("python", "# @\na = 1\n"),
        ("python", "# <!-- @ -->\na = 1\n"),
        ("rust", "// @\nfn a() {}\n"),
        ("rust", "/* @ */\nfn a() {}\n"),
    ] {
        for directive in [
            "omnicaliber-disable",
            "omnicaliber-disable-line",
            "omnicaliber-disable-next-line omnicaliber/no-em-dash omnicaliber/todo-date",
        ] {
            for empty in ["", ":", " : "] {
                let source = template.replace('@', &format!("{directive}{empty}"));
                assert_eq!(missing(format, &source), [directive], "{format} {source}");
            }
            for reason in [": quoted text", " : see https://example.com/a:b", ":x"] {
                let source = template.replace('@', &format!("{directive}{reason}"));
                assert!(missing(format, &source).is_empty(), "{format} {source}");
            }
        }
    }
}

#[test]
fn enabling_needs_no_reason_and_can_give_one() {
    for source in [
        "<!-- omnicaliber-enable -->\n",
        "<!-- omnicaliber-enable omnicaliber/no-em-dash: the quotation ends -->\n",
        "`<!-- omnicaliber-disable -->`\n",
        "Use omnicaliber-disable to hide a finding.\n",
    ] {
        assert!(missing("markdown", source).is_empty(), "{source}");
    }
}

#[test]
fn a_reason_does_not_change_what_the_directive_hides() {
    let count = |source: &str| {
        common::findings(check(
            "markdown",
            source,
            &[
                rule("omnicaliber/no-em-dash"),
                rule("omnicaliber/unused-suppression"),
            ],
        ))
        .unwrap()
        .len()
    };
    for source in [
        "<!-- omnicaliber-disable-next-line omnicaliber/no-em-dash: quoted -->\nhidden—here\n",
        "hidden—here <!-- omnicaliber-disable-line: quoted -->\n",
        "<!-- omnicaliber-disable: quoted -->\nhidden—here\n<!-- omnicaliber-enable: done -->\n",
        // The reason can name a rule without applying to it.
        "hidden—here <!-- omnicaliber-disable-line omnicaliber/no-em-dash: not omnicaliber/repeated-sentence -->\n",
        // A wrapped reason moves the next line.
        "<!-- omnicaliber-disable-next-line omnicaliber/no-em-dash: quoted from\na style guide -->\nhidden—here\n",
        "> <!-- omnicaliber-disable-next-line: quoted from\n> a style guide -->\n> hidden—here\n",
    ] {
        assert_eq!(count(source), 0, "{source}");
    }
    assert_eq!(
        count(
            "<!-- omnicaliber-disable-next-line omnicaliber/no-em-dash: quoted -->\nhidden—here\n\nvisible—here\n"
        ),
        1
    );
}

#[test]
fn a_directive_without_a_reason_still_hides_its_finding() {
    let source = "hidden—here <!-- omnicaliber-disable-line omnicaliber/no-em-dash -->\n";
    let rules = [
        rule("omnicaliber/no-em-dash"),
        rule("omnicaliber/suppression-reason"),
    ];
    let findings = common::findings(check("markdown", source, &rules)).unwrap();
    assert_eq!(findings.len(), 1);
    assert_eq!(
        findings[0].rule_id.as_str(),
        "omnicaliber/suppression-reason"
    );
}

#[test]
fn no_directive_excuses_a_missing_reason() {
    for name in ["", " omnicaliber/suppression-reason"] {
        let source = format!("<!-- omnicaliber-disable{name} -->\n\nText.\n");
        assert_eq!(missing("markdown", &source).len(), 1, "{source}");
        let source = format!(
            "<!-- omnicaliber-disable{name}: agreed -->\n\nText. <!-- omnicaliber-disable-line -->\n"
        );
        assert_eq!(
            missing("markdown", &source),
            ["omnicaliber-disable-line"],
            "{source}"
        );
    }
    // Naming the rule does nothing, so the directive is unused.
    let source = "<!-- omnicaliber-disable omnicaliber/suppression-reason: agreed -->\n";
    let rules = [
        rule("omnicaliber/suppression-reason"),
        rule("omnicaliber/unused-suppression"),
    ];
    let findings = common::findings(check("markdown", source, &rules)).unwrap();
    assert_eq!(findings.len(), 1);
    assert_eq!(
        findings[0].rule_id.as_str(),
        "omnicaliber/unused-suppression"
    );
}

#[test]
fn a_reason_after_dashes_is_one_mistake() {
    for dashes in ["--", "-", "—", "--quoted"] {
        let source = format!(
            "hidden <!-- omnicaliber-disable-line omnicaliber/no-em-dash {dashes} quoted from a guide -->\n"
        );
        let failures = failures("markdown", &source, &[rule("omnicaliber/no-em-dash")]);
        assert_eq!(failures.len(), 1, "{failures:?}");
        assert!(failures[0].contains("use a colon"), "{failures:?}");
    }
    let failures = failures(
        "markdown",
        "<!-- omnicaliber-disable-line quoted -->\n",
        &[rule("omnicaliber/no-em-dash")],
    );
    assert!(failures[0].contains("after a colon"), "{failures:?}");
}

#[test]
fn directives_in_email_bodies_and_record_fields_leave_the_rule_incomplete() {
    let directive = "Hi <!-- omnicaliber-disable-line -->";
    let email = format!(
        "From: a@example.org\nTo: b@example.org\nSubject: Hi\nContent-Type: text/html\n\n<p>{directive}</p>\n"
    );
    // The email body is prose that `no-em-dash` reads.
    let rules = [
        rule("omnicaliber/suppression-reason"),
        rule("omnicaliber/no-em-dash"),
    ];
    let failures = failures("email", &email, &rules);
    assert!(failures[0].contains("aren't checked"), "{failures:?}");
    // No rule reads these record fields without a field selection, so their
    // directives hide nothing.
    let rules = [rule("omnicaliber/suppression-reason")];
    for (format, source) in [
        ("json", format!("{{\"a\": \"{directive}\"}}\n")),
        ("csv", format!("a\n{directive}\n")),
        ("email", email),
    ] {
        assert!(
            common::findings(check(format, &source, &rules)).is_ok(),
            "{format}"
        );
    }
}

#[test]
fn source_code_that_does_not_parse_leaves_the_rule_incomplete() {
    let rules = [rule("omnicaliber/suppression-reason")];
    let broken = "// omnicaliber-disable: agreed\nfn broken( {\n";
    let report = check("rust", broken, &rules);
    assert_eq!(report.artifacts()[0].completed().len(), 0);
    assert!(common::findings(report).is_err());
    // Without a directive, no comment matters.
    assert!(common::findings(check("rust", "fn broken( {\n", &rules)).is_ok());
}
