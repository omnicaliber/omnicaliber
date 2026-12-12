//! Suppression directives operate on parsed comments and individual occurrences.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;
use common::lint;

use omnicaliber_core::{
    Severity,
    artifacts::markdown::Document,
    execution::{fix::FixSafety, run_results::Diagnostic as Finding},
    rules::Rule,
};

fn count(source: &str) -> usize {
    lint(
        &Document::parse(source),
        &[common::rule(
            "omnicaliber/no-em-dash",
            serde_json::json!({}),
        )],
    )
    .unwrap()
    .len()
}

/// `omnicaliber/unused-suppression` findings from a markdown run with the given rules.
fn unused(source: &str, rules: &[Rule]) -> Vec<Finding> {
    lint(&Document::parse(source), rules)
        .unwrap()
        .into_iter()
        .filter(|finding| finding.rule_id == "omnicaliber/unused-suppression")
        .collect()
}

#[test]
fn reports_only_directives_that_suppressed_nothing() {
    let rules = [
        common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
        common::rule("omnicaliber/unused-suppression", serde_json::json!({})),
    ];
    // A blanket region that hides an em dash fired, so it is not reported.
    assert!(
        unused(
            "before—here\n<!-- omnicaliber-disable -->\nhidden—here\n<!-- omnicaliber-enable -->",
            &rules,
        )
        .is_empty()
    );
    // A next-line directive that hides an em dash fired.
    assert!(
        unused(
            "<!-- omnicaliber-disable-next-line omnicaliber/no-em-dash -->\nhidden—here\nvisible—here",
            &rules,
        )
        .is_empty()
    );
    // A blanket region covering no finding is dead and removable whole.
    let dead = unused(
        "plain line\n<!-- omnicaliber-disable -->\nstill plain",
        &rules,
    );
    assert_eq!(dead.len(), 1);
    assert!(dead[0].fix.is_some());
    // A scoped directive whose only named rule never fires is dead whole.
    let dead = unused(
        "<!-- omnicaliber-disable-next-line omnicaliber/no-em-dash -->\nplain line\nvisible",
        &rules,
    );
    assert_eq!(dead.len(), 1);
    assert!(dead[0].message.contains("omnicaliber/no-em-dash"));
    assert!(dead[0].fix.is_some());
}

#[test]
fn partial_directive_reports_only_the_dead_rule_and_offers_no_whole_fix() {
    let rules = [
        common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
        common::rule("omnicaliber/repeated-sentence", serde_json::json!({})),
        common::rule("omnicaliber/unused-suppression", serde_json::json!({})),
    ];
    // omnicaliber/no-em-dash fires on the em dash; omnicaliber/repeated-sentence never does.
    let findings = unused(
        "<!-- omnicaliber-disable omnicaliber/no-em-dash omnicaliber/repeated-sentence -->\nhidden—here\n<!-- omnicaliber-enable -->",
        &rules,
    );
    assert_eq!(findings.len(), 1);
    assert!(
        findings[0]
            .message
            .contains("omnicaliber/repeated-sentence")
    );
    assert!(!findings[0].message.contains("omnicaliber/no-em-dash"));
    // Surgical removal of one id is follow-up work, so a partial directive is diagnose-only.
    assert!(findings[0].fix.is_none());
}

#[test]
fn a_named_rule_absent_from_the_run_is_left_unjudged() {
    // Only omnicaliber/no-em-dash runs; the directive names omnicaliber/repeated-sentence, which did not,
    // so it is neither used nor reported dead (Hu et al.'s caveat).
    assert!(
        unused(
            "<!-- omnicaliber-disable-next-line omnicaliber/repeated-sentence -->\nplain line\nmore",
            &[common::rule("omnicaliber/no-em-dash", serde_json::json!({})), common::rule("omnicaliber/unused-suppression", serde_json::json!({}))],
        )
        .is_empty()
    );
}

#[test]
fn not_reported_unless_the_rule_is_selected() {
    let findings = lint(
        &Document::parse("plain\n<!-- omnicaliber-disable -->\nstill plain"),
        &[common::rule(
            "omnicaliber/no-em-dash",
            serde_json::json!({}),
        )],
    )
    .unwrap();
    assert!(
        findings
            .iter()
            .all(|f| f.rule_id != "omnicaliber/unused-suppression")
    );
}

#[test]
fn whole_directive_fix_deletes_the_comment() {
    let rules = [
        common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
        common::rule("omnicaliber/unused-suppression", serde_json::json!({})),
    ];
    // A directive alone on its line: the fix removes the whole line.
    let source = "plain line\n<!-- omnicaliber-disable omnicaliber/no-em-dash -->\nstill plain";
    let findings = unused(source, &rules);
    let fix = findings[0].fix.as_ref().unwrap();
    assert_eq!(fix.safety, FixSafety::Safe);
    let edit = &fix.edits[0];
    let mut fixed = source.to_owned();
    fixed.replace_range(edit.span.clone(), &edit.replacement);
    assert_eq!(fixed, "plain line\nstill plain");

    // An inline directive: the fix removes the comment and its leading space.
    let source = "plain line <!-- omnicaliber-disable-line omnicaliber/no-em-dash -->\nmore";
    let findings = unused(source, &rules);
    let edit = findings[0].fix.as_ref().unwrap().edits[0].clone();
    let mut fixed = source.to_owned();
    fixed.replace_range(edit.span.clone(), &edit.replacement);
    assert_eq!(fixed, "plain line\nmore");
}

#[test]
fn defaults_to_error_and_can_be_self_suppressed() {
    assert_eq!(
        common::registry()
            .get("omnicaliber/unused-suppression")
            .unwrap()
            .metadata()
            .default_severity(),
        Severity::Error
    );
    // A directive disabling the checker over itself is honored, not reported.
    assert!(
        unused(
            "<!-- omnicaliber-disable omnicaliber/unused-suppression -->\nplain\n<!-- omnicaliber-disable -->\nstill plain",
            &[common::rule("omnicaliber/no-em-dash", serde_json::json!({})), common::rule("omnicaliber/unused-suppression", serde_json::json!({}))],
        )
        .is_empty()
    );
}

#[test]
fn regions_lines_and_rule_selection() {
    assert_eq!(
        count(
            "before—here\n<!-- omnicaliber-disable -->\nhidden—here\n<!-- omnicaliber-enable -->\nafter—here"
        ),
        2
    );
    assert_eq!(
        count(
            "<!-- omnicaliber-disable-next-line omnicaliber/no-em-dash -->\nhidden—here\nvisible—here"
        ),
        1
    );
    assert_eq!(
        count("hidden—here <!-- omnicaliber-disable-line -->\nvisible—here"),
        1
    );
    assert_eq!(
        count("<!-- omnicaliber-disable example/other-rule -->\nvisible—here"),
        1
    );
    assert_eq!(
        count(
            "<!-- omnicaliber-disable -->\n<!-- omnicaliber-enable omnicaliber/no-em-dash -->\nvisible—here"
        ),
        1
    );
    assert_eq!(
        count(
            "<!-- omnicaliber-disable omnicaliber/no-em-dash example/other-rule -->\nhidden—here\n<!-- omnicaliber-enable example/other-rule -->\nhidden—again"
        ),
        0
    );
    assert_eq!(
        count("<!-- omnicaliber-disable-next-line -->\n\nvisible—here"),
        1
    );
}

#[test]
fn only_real_comments_control_suppression() {
    for source in [
        "`<!-- omnicaliber-disable -->`\nvisible—here",
        "```html\n<!-- omnicaliber-disable -->\n```\nvisible—here",
        "    <!-- omnicaliber-disable -->\n\nvisible—here",
        "&lt;!-- omnicaliber-disable -->\nvisible—here",
        "<!-- ordinary comment mentioning omnicaliber-disable -->\nvisible—here",
    ] {
        assert_eq!(count(source), 1, "{source}");
    }
    assert_eq!(
        count("<!--\nomnicaliber-disable\nomnicaliber/no-em-dash\n-->\nhidden—here"),
        0
    );
    assert_eq!(
        count("<!-- omnicaliber-disable-next-line -->\r\ncafé&mdash;tea\r\nvisible—here"),
        1
    );
    let source = "<!-- omnicaliber-disable-next-line -->\rcafé&mdash;tea\rvisible—here";
    let document = Document::parse(source);
    let suppressions =
        omnicaliber_core::finding_management::suppressions::Suppressions::new(&document);
    assert!(suppressions.suppressed(
        &document,
        "omnicaliber/no-em-dash",
        source.find("café").unwrap()
    ));
    assert!(!suppressions.suppressed(
        &document,
        "omnicaliber/no-em-dash",
        source.find("visible").unwrap()
    ));
}

#[test]
fn aggregate_excludes_suppressed_occurrences_but_retains_word_denominator() {
    let source = "<!-- omnicaliber-disable-next-line omnicaliber/em-dash-frequency -->\nhidden—here\nvisible—here";
    let document = Document::parse(source);
    let findings = lint(
        &document,
        &[
            common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
            common::frequency(0.0).unwrap(),
        ],
    )
    .unwrap();
    assert_eq!(findings.len(), 3);
    let frequency = findings
        .iter()
        .find_map(|finding| finding.frequency.as_ref())
        .unwrap();
    assert_eq!(frequency.count, 1);
    assert_eq!(frequency.words, 4);
    assert_eq!(
        frequency.occurrences.as_ref().unwrap()[0].spans[0].start,
        source.rfind('—').unwrap()
    );
    let findings = lint(
        &Document::parse("<!-- omnicaliber-disable -->\nhidden—here"),
        &[common::frequency(0.0).unwrap()],
    )
    .unwrap();
    assert!(findings.is_empty());
}

#[test]
fn html_strings_are_not_directives() {
    for source in [
        "<span title=\"<!-- omnicaliber-disable -->\">label</span>\n\nvisible—here",
        "<script>const text = '<!-- omnicaliber-disable -->';</script>\n\nvisible—here",
        "<style>/* <!-- omnicaliber-disable --> */</style>\n\nvisible—here",
        "<textarea><!-- omnicaliber-disable --></textarea>\n\nvisible—here",
    ] {
        assert_eq!(count(source), 1, "{source}");
    }
    assert_eq!(
        count(
            "<div title=\"<!-- omnicaliber-enable -->\">\n<!-- omnicaliber-disable -->\n</div>\n\nhidden—here"
        ),
        0
    );
}

#[test]
fn multiline_comments_in_markdown_containers() {
    for source in [
        "> <!--\n> omnicaliber-disable\n> -->\n> hidden—here",
        "- <!--\n  omnicaliber-disable\n  -->\n\n  hidden—here",
        "> <!--\n> omnicaliber-disable omnicaliber/no-em-dash\n> -->\n> hidden—here\n> <!-- omnicaliber-enable -->\n> visible—here",
    ] {
        assert_eq!(
            count(source),
            usize::from(source.contains("visible")),
            "{source}"
        );
    }
}

#[test]
fn literal_less_than_in_html_does_not_hide_a_comment() {
    assert_eq!(
        count("<div>\n2 < 3\n<!-- omnicaliber-disable -->\n</div>\n\nhidden—here"),
        0
    );
}

#[test]
fn obsolete_rule_identities_fail_suppression_parsing() {
    for identity in ["no-em-dash", "builtin/no-em-dash"] {
        let source = format!("<!-- omnicaliber-disable {identity} -->\nvisible—here");
        let result = lint(
            &Document::parse(&source),
            &[common::rule(
                "omnicaliber/no-em-dash",
                serde_json::json!({}),
            )],
        );
        assert!(result.is_err(), "obsolete identity {identity} must fail");
    }
}
