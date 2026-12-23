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
    assert!(dead[0].message.contains("targets line 2"));
    let dead = unused(
        "<!-- omnicaliber-disable-next-line: temporary\nexception -->\n\nvisible—dash",
        &rules,
    );
    assert_eq!(dead.len(), 1);
    assert!(dead[0].message.contains("targets line 3"));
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

/// Built-in rules as a configuration selects them, so they know every rule ID.
fn selected(rules: &serde_json::Value) -> Vec<Rule> {
    let config: omnicaliber_core::config::Config =
        serde_json::from_value(serde_json::json!({ "rules": rules })).unwrap();
    config.select(common::registry(), &[]).unwrap()
}

fn em_dash() -> Vec<Rule> {
    selected(&serde_json::json!({"omnicaliber/no-em-dash": {}}))
}

/// Check a file. Return its findings and each mistake in its suppression
/// comments, as the text it covers, its line, and its message.
fn mistakes(
    format: &str,
    source: &str,
    rules: &[Rule],
) -> (Vec<Finding>, Vec<(String, usize, String)>) {
    use omnicaliber_core::execution::{run_results::FailureSubject, views};
    let selection = omnicaliber_core::artifacts::structured::Selection::default()
        .compile()
        .unwrap();
    let request = views::FileRequest {
        format: omnicaliber_core::formats::Format::from_name(format).unwrap(),
        input: views::FileInput::Bytes(source.as_bytes()),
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
    let report = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(views::lint_file(
            request,
            views::HostServices::default(),
            &omnicaliber_core::cancellation::Cancellation::default(),
        ))
        .unwrap();
    let artifact = &report.artifacts()[0];
    let mistakes: Vec<_> = artifact
        .failures()
        .iter()
        .filter(|failure| failure.subject == FailureSubject::Suppressions)
        .map(|failure| {
            let location = failure.location.as_ref().unwrap();
            (
                source[location.span.clone()].to_owned(),
                location.line,
                failure.message.clone(),
            )
        })
        .collect();
    assert!(mistakes.is_empty() || artifact.completed().is_empty());
    (artifact.findings().to_vec(), mistakes)
}

#[test]
fn a_mistake_in_the_enable_that_ends_a_region_fails_the_run() {
    for (enable, word) in [
        (
            "omnicaliber-enabel omnicaliber/no-em-dash",
            "omnicaliber-enabel",
        ),
        (
            "omnicaliber-enable omnicaliber/no-emdash",
            "omnicaliber/no-emdash",
        ),
    ] {
        let source = format!(
            "<!-- omnicaliber-disable omnicaliber/no-em-dash -->\n\nOne—two.\n\n<!-- {enable} -->\n\nThree—four.\n"
        );
        // `unused-suppression` is off, so the report doesn't depend on it.
        let (findings, mistakes) = mistakes("markdown", &source, &em_dash());
        assert!(findings.is_empty());
        assert_eq!(mistakes.len(), 1, "{mistakes:?}");
        assert_eq!((mistakes[0].0.as_str(), mistakes[0].1), (word, 5));
        assert!(mistakes[0].2.contains(word));
    }
}

#[test]
fn a_mistake_in_a_disable_is_reported_beside_the_finding() {
    for (comment, word) in [
        (
            "omnicaliber-disabel omnicaliber/no-em-dash",
            "omnicaliber-disabel",
        ),
        (
            "omnicaliber-disable-file omnicaliber/no-em-dash",
            "omnicaliber-disable-file",
        ),
        (
            "omnicaliber-ignore omnicaliber/no-em-dash",
            "omnicaliber-ignore",
        ),
        ("OmniCaliber-disable", "OmniCaliber-disable"),
        ("omnicaliber-disable omnicaliber/typo", "omnicaliber/typo"),
        ("omnicaliber-disable Bad!", "Bad!"),
    ] {
        for (format, source) in [
            ("markdown", format!("<!-- {comment} -->\n\nOne—two.\n")),
            ("mdx", format!("{{/* {comment} */}}\n\nOne—two.\n")),
            ("html", format!("<!-- {comment} -->\n\n<p>One—two.</p>\n")),
            ("python", format!("# <!-- {comment} -->\n#\n# One—two.\n")),
        ] {
            let (findings, mistakes) = mistakes(format, &source, &em_dash());
            assert_eq!(findings.len(), 1, "{format}: {comment}");
            assert_eq!(mistakes.len(), 1, "{format}: {mistakes:?}");
            assert_eq!((mistakes[0].0.as_str(), mistakes[0].1), (word, 1));
        }
    }
}

#[test]
fn a_rule_name_after_the_colon_fails_the_run() {
    for (comment, word) in [
        ("omnicaliber-disable: no-em-dash", "no-em-dash"),
        ("omnicaliber-enable: no-em-dash", "no-em-dash"),
        (
            "omnicaliber-disable: omnicaliber/no-em-dash",
            "omnicaliber/no-em-dash",
        ),
        (
            "omnicaliber-disable: omnicaliber/no-em-dash, omnicaliber/sync",
            "omnicaliber/no-em-dash",
        ),
    ] {
        let source = format!("<!-- {comment} -->\n\nText.\n");
        let (_, found) = mistakes("markdown", &source, &em_dash());
        assert_eq!(found.len(), 1, "{comment}: {found:?}");
        assert_eq!(found[0].0, word);
        assert!(found[0].2.contains("before the colon"), "{found:?}");
    }
    // A reason can mention a rule, or start with a path or a word that is also
    // a rule's name.
    for comment in [
        "omnicaliber-disable omnicaliber/no-em-dash: no-em-dash is for prose",
        "omnicaliber-disable: generated text",
        "omnicaliber-disable: docs/style.md quotes this",
        "omnicaliber-disable: and/or is the agreed term",
        "omnicaliber-disable: documentation quotes this verbatim",
        "omnicaliber-disable: sync with upstream",
    ] {
        let source = format!("<!-- {comment} -->\n\nOne—two.\n");
        let (findings, found) = mistakes("markdown", &source, &em_dash());
        assert!(findings.is_empty() && found.is_empty(), "{found:?}");
    }
}

#[test]
fn an_unknown_rule_does_not_stop_the_other_rules_in_its_directive() {
    let source =
        "<!-- omnicaliber-disable omnicaliber/typo omnicaliber/no-em-dash -->\n\nOne—two.\n";
    let (findings, mistakes) = mistakes("markdown", source, &em_dash());
    assert!(findings.is_empty());
    assert_eq!(mistakes.len(), 1);
}

#[test]
fn comments_that_are_not_mistakes_are_not_reported() {
    for source in [
        // A rule that is defined but doesn't run.
        "<!-- omnicaliber-disable omnicaliber/max-lines -->",
        // This host reads no plugin manifests, so it can't judge the ID.
        "<!-- omnicaliber-disable team/check -->",
        // `omnicaliber/sync` reads these.
        "<!-- omnicaliber-sync-begin: a.md#b -->",
        "<!-- omnicaliber-label-end -->",
        // Package names.
        "<!-- omnicaliber-cli prints this table. -->",
        "<!-- omnicaliber-core/src has the code. -->",
        "<!-- omnicaliber-cli src/main.rs starts here. -->",
        "<!-- omnicaliber-cli -->",
        "<!-- omnicaliber-enabled repositories run it. -->",
        "`<!-- omnicaliber-disabel -->`",
        "```html\n<!-- omnicaliber-disabel -->\n```",
        "&lt;!-- omnicaliber-disabel --&gt;",
    ] {
        let (findings, mistakes) = mistakes("markdown", source, &em_dash());
        assert_eq!((findings.len(), mistakes), (0, vec![]), "{source}");
    }
}

#[test]
fn a_document_reports_mistakes_when_only_a_source_text_rule_runs() {
    let rules = selected(&serde_json::json!({"omnicaliber/max-lines": {"options": {"max": 9}}}));
    for format in ["markdown", "html"] {
        let source = "<!-- omnicaliber-enabel -->\n<!-- omnicaliber-disable omnicaliber/typo -->\n";
        let (_, mistakes) = mistakes(format, source, &rules);
        assert_eq!(mistakes.len(), 2, "{format}: {mistakes:?}");
    }
}

#[test]
fn unused_suppression_judges_nothing_beside_a_mistake() {
    let rules = selected(
        &serde_json::json!({"omnicaliber/no-em-dash": {}, "omnicaliber/unused-suppression": {}}),
    );
    let source = "<!-- omnicaliber-disable -->\n\nText.\n\n<!-- omnicaliber-enabel -->\n";
    let (findings, mistakes) = mistakes("markdown", source, &rules);
    assert!(findings.is_empty());
    assert_eq!(mistakes.len(), 1);
}

#[test]
fn every_mistake_in_one_directive_is_reported() {
    let source = "<!-- omnicaliber-disable omnicaliber/typo Bad! -->\n";
    let (_, mistakes) = mistakes("markdown", source, &em_dash());
    let words: Vec<_> = mistakes.iter().map(|mistake| mistake.0.as_str()).collect();
    assert_eq!(words, ["omnicaliber/typo", "Bad!"]);
}

#[test]
fn nothing_is_reported_when_no_rule_runs() {
    let source = "<!-- omnicaliber-enabel -->\n<!-- omnicaliber-disable omnicaliber/typo -->\n";
    for format in ["markdown", "mdx", "html", "svg"] {
        let source = match format {
            "mdx" => "{/* omnicaliber-enabel */}\n".to_owned(),
            "svg" => format!("<svg xmlns=\"http://www.w3.org/2000/svg\">{source}</svg>"),
            _ => source.to_owned(),
        };
        assert_eq!(mistakes(format, &source, &[]).1, vec![], "{format}");
    }
}

#[test]
fn protected_source_rules_keep_the_original_and_report_the_directive() {
    let rules = selected(&serde_json::json!({
        "omnicaliber/max-lines": {"allow_inline_suppression": false, "options": {"max": 1}},
        "omnicaliber/unused-suppression": {}
    }));
    for (format, open, close) in [("markdown", "<!-- ", " -->"), ("python", "# ", "")] {
        for action in ["disable", "disable-line", "disable-next-line"] {
            for names in ["", " omnicaliber/max-lines"] {
                let words = format!("omnicaliber-{action}{names}");
                let comment = format!("{open}{words}: fixture{close}");
                let source = if action == "disable-line" {
                    format!("x\n{comment}\n")
                } else {
                    format!("{comment}\nx\n")
                };
                let (found, errors) = mistakes(format, &source, &rules);
                assert!(errors.is_empty(), "{errors:?}");
                assert_eq!(found.len(), 2, "{source}: {found:?}");
                let policy = found
                    .iter()
                    .find(|f| f.rule_id == "omnicaliber/forbidden-suppression")
                    .unwrap();
                assert_eq!(source[policy.primary().span.clone()], words);
                assert_eq!(policy.severity(), Severity::Error);
                if names.is_empty() {
                    assert!(policy.fix.is_none());
                } else {
                    let fix = policy.fix.as_ref().unwrap();
                    assert_eq!(fix.safety, FixSafety::Safe);
                    let edit = &fix.edits[0];
                    let mut fixed = source.clone();
                    fixed.replace_range(edit.span.clone(), &edit.replacement);
                    if format == "markdown" {
                        assert_eq!(fixed, "x\n");
                    } else {
                        assert_eq!(fixed, source.replace(&format!(" {words}"), ""));
                    }
                }
                assert!(found.iter().any(|f| f.rule_id == "omnicaliber/max-lines"));
            }
        }
    }
}

#[test]
fn protected_prose_ignores_bare_disables_while_other_rules_still_use_them() {
    let rules = selected(&serde_json::json!({
        "omnicaliber/no-em-dash": {"allow_inline_suppression": false},
        "omnicaliber/repeated-sentence": {},
        "omnicaliber/unused-suppression": {}
    }));
    let source = "<!-- omnicaliber-disable: example -->\nOne — two. The quick brown fox jumps over the lazy dog. The quick brown fox jumps over the lazy dog.\n<!-- omnicaliber-enable -->";
    let found = lint(&Document::parse(source), &rules).unwrap();
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(found[0].rule_id, "omnicaliber/forbidden-suppression");
    assert_eq!(found[1].rule_id, "omnicaliber/no-em-dash");
    let clean = "<!-- omnicaliber-disable: example -->\nClean.\n";
    assert_eq!(lint(&Document::parse(clean), &rules).unwrap().len(), 1);
}

#[test]
fn protected_and_allowed_rules_share_a_directive_across_stages() {
    let rules = selected(&serde_json::json!({
        "omnicaliber/max-lines": {"allow_inline_suppression": false, "options": {"max": 10}},
        "omnicaliber/no-em-dash": {},
        "omnicaliber/unused-suppression": {}
    }));
    let mixed =
        "<!-- omnicaliber-disable omnicaliber/max-lines omnicaliber/no-em-dash: example -->";
    for (directive, text, count) in [
        (mixed, "Plain.", 2),
        (mixed, "One — two.", 1),
        ("<!-- omnicaliber-disable: example -->", "Plain.", 1),
        ("<!-- omnicaliber-disable: example -->", "One — two.", 1),
    ] {
        let source = format!("{directive}\n{text}\n");
        let (found, errors) = mistakes("markdown", &source, &rules);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(found.len(), count, "{source}: {found:?}");
        assert!(found.iter().all(|finding| finding.fix.is_none()));
        assert!(
            found
                .iter()
                .any(|finding| finding.rule_id == "omnicaliber/forbidden-suppression")
        );
        if count == 2 {
            let unused = found
                .iter()
                .find(|finding| finding.rule_id == "omnicaliber/unused-suppression")
                .unwrap();
            assert!(unused.message.contains("omnicaliber/no-em-dash"));
            assert!(!unused.message.contains("omnicaliber/max-lines"));
        }
    }
}

#[test]
fn a_directive_naming_only_protected_rules_can_be_deleted_across_stages() {
    let mut rules = selected(&serde_json::json!({
        "omnicaliber/max-lines": {"allow_inline_suppression": false, "options": {"max": 10}},
        "omnicaliber/no-em-dash": {"allow_inline_suppression": false},
        "omnicaliber/unused-suppression": {}
    }));
    let source = "<!-- omnicaliber-disable omnicaliber/max-lines omnicaliber/no-em-dash: example -->\nPlain.\n";
    for check_unused in [true, false] {
        if !check_unused {
            rules.retain(|rule| rule.id() != "omnicaliber/unused-suppression");
        }
        let (found, errors) = mistakes("markdown", source, &rules);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(
            found
                .iter()
                .all(|finding| finding.rule_id == "omnicaliber/forbidden-suppression")
        );
        let fix = found
            .iter()
            .find_map(|finding| finding.fix.as_ref())
            .unwrap();
        assert_eq!(fix.edits[0].span, 0..source.find("Plain.").unwrap());
    }
}
