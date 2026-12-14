//! Terminology policy across prose adapters and source-safe fix application.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;
use common::{Primary, lint_prose};

use omnicaliber_core::{
    artifacts::markdown::Document,
    artifacts::{
        html,
        prose::{ProseBuilder, ProseView},
        text::{ProseArtifact, SourceComment, TextSource},
    },
    config::Config,
    execution::fix::{self, Tier},
    rules::Rule,
};
use serde_json::{Value, json};

fn rule(policy: Value) -> Rule {
    let mut value = json!({"rules":{"omnicaliber/preferred-terms":{}}});
    value["rules"]["omnicaliber/preferred-terms"]["options"] = policy;
    let config: Config = serde_json::from_value(value).unwrap();
    config.select(common::registry(), &[]).unwrap().remove(0)
}

fn findings(
    source: &str,
    policy: Value,
) -> Vec<omnicaliber_core::execution::run_results::Diagnostic> {
    lint_prose(&Document::parse(source), &[rule(policy)]).unwrap()
}

#[test]
fn unicode_case_boundaries_and_exact_allowlist() {
    let policy =
        json!({"terms": {"café": "coffee", "utilize": "use", "foo": "bar"}, "allow": ["UTILIZE"]});
    let found = findings("CAFÉ cafés utilize Foo foobar", policy);
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].span(), 0..5);
    assert_eq!(
        findings(
            "Foo foo foobar",
            json!({"terms":{"foo":"bar"}, "case_sensitive":true})
        )
        .len(),
        1
    );
    assert_eq!(
        findings(
            "Foo foobar",
            json!({"terms":{"foo":"bar"}, "whole_words":false})
        )
        .len(),
        2
    );
    assert_eq!(
        findings("e\u{301}lan élan", json!({"terms":{"élan":"energy"}})).len(),
        1
    );
}

#[test]
fn multiword_overlap_is_leftmost_then_longest() {
    let found = findings(
        "in order to utilize in order to",
        json!({"terms":{
            "in order": "for", "in order to": "to", "order to utilize": "use"
        }}),
    );
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].span(), 0..11);
    assert!(
        found
            .iter()
            .all(|finding| finding.message.starts_with("Use \"to\""))
    );
    assert_eq!(
        findings("in  order", json!({"terms":{"in order":"for"}})).len(),
        0
    );
}

#[test]
fn exclusions_entities_and_split_formatting_share_evaluation() {
    let rule = rule(json!({"terms":{"utilize":"use"}}));
    let markdown = Document::parse_with_front_matter("---\ntitle: utilize\n---\nutilize uti**li**ze &#117;tilize `utilize`\n\n```\nutilize\n```\n").unwrap();
    let html = html::Document::parse("<p>utilize uti<em>li</em>ze &#117;tilize</p><code>utilize</code><script>utilize</script><div hidden>utilize</div>").unwrap();
    for document in [&markdown as &dyn ProseArtifact, &html] {
        let found = lint_prose(document, std::slice::from_ref(&rule)).unwrap();
        assert_eq!(found.len(), 3);
        assert!(found[0].fix.is_some());
        assert!(found[1].fix.is_none());
        assert_ne!(found[1].related.len(), 0);
        assert!(found[2].fix.is_none());
        let edit = &found[0].fix.as_ref().unwrap().edits[1];
        assert_eq!(&document.source()[edit.span.clone()], "&#117;tilize");
    }
}

#[test]
fn fixes_require_opt_in_and_recheck_cleanly_without_touching_suppressions() {
    let source = "<!-- omnicaliber-disable-next-line omnicaliber/preferred-terms -->\nutilize\n\nutilize &#117;tilize";
    let rule = rule(json!({"terms":{"utilize":"use"}}));
    let found = lint_prose(&Document::parse(source), std::slice::from_ref(&rule)).unwrap();
    assert_eq!(found.len(), 2);
    let fixes: Vec<_> = found
        .iter()
        .filter_map(|finding| finding.fix.clone())
        .collect();
    assert_eq!(fix::apply_pass(source, &fixes, Tier::Safe).output, source);
    let pass = fix::apply_pass(source, &fixes, Tier::Unsafe);
    assert_eq!(pass.applied, 1);
    assert_eq!(
        pass.output,
        "<!-- omnicaliber-disable-next-line omnicaliber/preferred-terms -->\nutilize\n\nuse use"
    );
    assert!(
        lint_prose(&Document::parse(&pass.output), &[rule])
            .unwrap()
            .is_empty()
    );
}

struct Coarse;
impl TextSource for Coarse {
    fn source(&self) -> &'static str {
        "utilize other"
    }
    fn original_snapshot(&self) -> Result<omnicaliber_core::artifacts::evidence::Snapshot, String> {
        Ok(omnicaliber_core::artifacts::evidence::Snapshot::new(
            self.source().as_bytes(),
        ))
    }
    fn resolve_evidence(
        &self,
        span: std::ops::Range<usize>,
    ) -> Result<omnicaliber_core::artifacts::evidence::Evidence, String> {
        omnicaliber_core::artifacts::evidence::source(self.source(), span)
    }
}
impl ProseArtifact for Coarse {
    fn prose(&self) -> ProseView {
        let mut builder = ProseBuilder::new(self.source());
        builder.push("utilize", 0..12).unwrap();
        builder.finish()
    }
    fn comments(&self) -> Vec<SourceComment> {
        Vec::new()
    }
}

#[test]
fn coarse_and_syntax_bearing_replacements_remain_diagnostics() {
    let rule = rule(json!({"terms":{"utilize":"use"}}));
    let found = lint_prose(&Coarse, &[rule]).unwrap();
    assert_eq!(found.len(), 1);
    assert!(found[0].fix.is_none());
    for replacement in ["<use>", "a & b", "*use*", "use\nthis"] {
        let found = findings("utilize", json!({"terms":{"utilize":replacement}}));
        assert_eq!(found.len(), 1);
        assert!(found[0].fix.is_none());
        assert!(found[0].message.contains("Use"));
    }
}

#[test]
fn invalid_and_cyclic_policies_fail_configuration() {
    for policy in [
        json!({"terms":{}}),
        json!({"terms":{"":"use"}}),
        json!({"terms":{"utilize":""}}),
        json!({"terms":{"foo":"bar","bar":"foo"}}),
        json!({"terms":{"foo":"bar","bar":"baz"}}),
        json!({"terms":{"foo":"foo"}}),
        json!({"terms":{"Foo":"bar","foo":"baz"}}),
    ] {
        let config: Config = serde_json::from_value(
            json!({"rules":{"omnicaliber/preferred-terms":{ "options": policy }}}),
        )
        .unwrap();
        assert!(config.select(common::registry(), &[]).is_err());
    }
}

#[test]
fn path_overrides_replace_policy_and_selection_respects_enabled_state() {
    let config: Config = serde_json::from_value(json!({
        "rules":{"omnicaliber/preferred-terms":{ "options": {"terms":{"utilize":"use"} } }},
        "overrides":[{"files":["special/**"],"rules":{"omnicaliber/preferred-terms":{ "options": {"terms":{"foo":"bar"} } }}}, {"files":["excluded/**"],"rules":{"omnicaliber/preferred-terms":{"enabled":false}}}]
    }))
    .unwrap();
    let root = std::env::current_dir().unwrap();
    let scoped = config.compile(common::registry(), &root).unwrap();
    let selected = ["omnicaliber/preferred-terms".to_owned()];
    let rules = scoped
        .select(Some(&root.join("special/test.md")), &selected)
        .unwrap()
        .builtin;
    let found = lint_prose(&Document::parse("utilize foo"), &rules).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].span(), 8..11);
    assert!(
        scoped
            .select(Some(&root.join("excluded/test.md")), &selected)
            .is_err()
    );
    assert_eq!(
        scoped
            .select(Some(&root.join("test.md")), &selected)
            .unwrap()
            .builtin
            .len(),
        1
    );
}

#[test]
fn markdown_replacements_cannot_create_list_syntax() {
    let found = findings("word. sentence", json!({"terms":{"word":"1"}}));
    assert_eq!(found.len(), 1);
    assert!(found[0].fix.is_none());
}

#[test]
fn overlapping_candidates_survive_a_different_earlier_mapping() {
    let found = findings("x a a a", json!({"terms":{"x a":"y", "a a":"z"}}));
    assert_eq!(
        found
            .iter()
            .map(|finding| finding.span().clone())
            .collect::<Vec<_>>(),
        [0..3, 4..7]
    );
}

#[test]
fn partial_entity_and_html_suppression_keep_edits_off() {
    let rule = rule(json!({"terms":{"f":"letter"},"whole_words":false}));
    let document = html::Document::parse("<p>&fjlig;</p>").unwrap();
    let found = lint_prose(&document, &[rule]).unwrap();
    assert_eq!(found.len(), 1);
    assert!(found[0].fix.is_none());
    let rule = self::rule(json!({"terms":{"utilize":"use"}}));
    let document = html::Document::parse(
        "<!-- omnicaliber-disable omnicaliber/preferred-terms --><p>utilize</p>",
    )
    .unwrap();
    assert!(lint_prose(&document, &[rule]).unwrap().is_empty());
}

#[test]
fn allowance_is_for_a_key_not_a_surrounding_phrase() {
    assert_eq!(
        findings(
            "utilize this",
            json!({"terms":{"utilize":"use"},"allow":["utilize this"]})
        )
        .len(),
        1
    );
    let found = findings(
        "in order to",
        json!({"terms":{"in order to":"to","order":"sequence"},"allow":["in order to"]}),
    );
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].span(), 3..8);
}

#[test]
fn markdown_fixes_preserve_link_destinations_and_reference_identity() {
    for source in [
        "[utilize]\n\n[utilize]: https://old.example\n[use]: https://new.example\n",
        "[utilize][]\n\n[utilize]: https://old.example\n[use]: https://new.example\n",
        "![utilize]\n\n[utilize]: old.png\n[use]: new.png\n",
        "<https://utilize.example>",
        "<utilize@example.com>",
        "[utilize]\n\n[use]: https://new.example\n",
    ] {
        let found = findings(source, json!({"terms":{"utilize":"use"}}));
        assert_eq!(found.len(), 1, "{source}");
        assert!(found[0].fix.is_none(), "{source}");
    }
    for source in [
        "[utilize](https://target.example)",
        "![utilize](image.png)",
        "[utilize][target]\n\n[target]: https://target.example\n",
    ] {
        let found = findings(source, json!({"terms":{"utilize":"use"}}));
        assert_eq!(found.len(), 1, "{source}");
        assert!(found[0].fix.is_some(), "{source}");
    }
}

#[test]
fn a_syntax_changing_batch_keeps_all_suggestions_diagnostic_only() {
    let found = findings(
        "word. sentence\n\nutilize",
        json!({"terms":{"word":"1", "utilize":"use"}}),
    );
    assert_eq!(found.len(), 2);
    assert!(found.iter().all(|finding| finding.fix.is_none()));
}

#[test]
fn batch_approval_handles_many_occurrences() {
    let source = "We utilize this tool.\n\n".repeat(1000);
    let found = findings(&source, json!({"terms":{"utilize":"use"}}));
    assert_eq!(found.len(), 1000);
    let fixes: Vec<_> = found
        .into_iter()
        .filter_map(|finding| finding.fix)
        .collect();
    assert_eq!(fixes.len(), 1);
    assert_eq!(fixes[0].edits.len(), 1000);
    assert_eq!(
        fix::apply_pass(&source, &fixes, Tier::Unsafe).output,
        "We use this tool.\n\n".repeat(1000)
    );
}

#[test]
fn selecting_one_quick_fix_keeps_the_approved_batch_atomic() {
    let source = "word. sentence";
    let found = findings(
        source,
        json!({"terms":{"word":"1", ".":"point"}, "whole_words":false}),
    );
    assert_eq!(found.len(), 2);
    let batch = found[0].fix.as_ref().unwrap();
    assert_eq!(batch.edits.len(), 2);
    assert!(found[0].message.contains("all eligible"));
    assert!(found[1].fix.is_none());
    assert_eq!(
        fix::apply_pass(source, std::slice::from_ref(batch), Tier::Unsafe).output,
        "1point sentence"
    );
    let conflict = fix::Fix {
        safety: fix::FixSafety::Unsafe,
        edits: vec![fix::Edit {
            span: 0..4,
            replacement: "another".into(),
        }],
    };
    let pass = fix::apply_pass(source, &[conflict, batch.clone()], Tier::Unsafe);
    assert_eq!(pass.output, "another. sentence");
    assert_eq!(pass.deferred, 1);
}

#[test]
fn structural_exceptions_preserve_definitions_and_nested_sections() {
    let policy = json!({"terms":{"primitive":"building block"}, "scope":{
        "exclude":["quotation", {"section":"Technical definitions"}]
    }});
    let markdown = Document::parse(
        "Our primitive makes work easier.\n\n> Our primitive makes work easier.\n\n## Technical definitions\nA choice decision is a primitive.\n### Details\nA primitive.\n## Marketing\nOur primitive makes work easier.",
    );
    let html = html::Document::parse("<p>Our primitive makes work easier.</p><blockquote>Our primitive makes work easier.</blockquote><h2>Technical definitions</h2><p>A choice decision is a primitive.</p><h3>Details</h3><p>A primitive.</p><h2>Marketing</h2><p>Our primitive makes work easier.</p>").unwrap();
    for doc in [&markdown as &dyn ProseArtifact, &html] {
        let found = lint_prose(doc, &[rule(policy.clone())]).unwrap();
        assert_eq!(found.len(), 2);
        let edits = &found[0].fix.as_ref().unwrap().edits;
        assert_eq!(edits.len(), 2);
        assert_eq!(edits[0].span, found[0].span());
        assert_eq!(edits[1].span, found[1].span());
        assert!(
            found
                .iter()
                .all(|finding| &doc.source()[finding.span().clone()] == "primitive")
        );
    }
}

#[test]
fn scoped_evidence_keeps_unicode_entities_and_inline_markup() {
    let policy = json!({"terms":{"café":"coffee"},"scope":{
        "include":[{"section":"Café policy"}], "exclude":["quotation"]
    }});
    let markdown = Document::parse(
        "# C&#97;fé **policy**\ncafé ca**fé** c&#97;fé\n\n> café\n\n# Elsewhere\ncafé",
    );
    let html = html::Document::parse("<h1>C&#97;fé <em>policy</em></h1><p>café ca<em>fé</em> c&#97;fé</p><q>café</q><h1>Elsewhere</h1><p>café</p>").unwrap();
    for doc in [&markdown as &dyn ProseArtifact, &html] {
        let found = lint_prose(doc, &[rule(policy.clone())]).unwrap();
        assert_eq!(found.len(), 4); // The heading is part of its section.
        assert_eq!(&doc.source()[found[1].span().clone()], "café");
        assert_ne!(found[2].related.len(), 0);
        let edits: Vec<_> = found
            .iter()
            .filter_map(|finding| finding.fix.as_ref())
            .flat_map(|fix| &fix.edits)
            .collect();
        assert_eq!(edits.len(), 3);
        assert_eq!(&doc.source()[edits[2].span.clone()], "c&#97;fé");
    }
}

#[test]
fn fixes_apply_inside_html_blocks_and_footnotes() {
    let source =
        "One utilize[^1].\n\n<div class=\"utilize\">\nTwo &amp; utilize\n</div>\n\n[^1]: utilize\n";
    let doc = Document::parse(source);
    let found = lint_prose(&doc, &[rule(json!({"terms": {"utilize": "use"}}))]).unwrap();
    assert_eq!(found.len(), 3);
    let spans: Vec<_> = found[0]
        .fix
        .as_ref()
        .unwrap()
        .edits
        .iter()
        .map(|edit| &source[edit.span.clone()])
        .collect();
    assert_eq!(spans, ["utilize"; 3]);
}

#[test]
fn scope_filters_before_overlap_and_never_matches_across_exceptions() {
    let policy =
        json!({"terms":{"alpha beta":"first", "beta":"second"},"scope":{"exclude":["quotation"]}});
    let doc = html::Document::parse("<p><q>alpha</q> beta</p>").unwrap();
    let found = lint_prose(&doc, &[rule(policy)]).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(&doc.source()[found[0].span().clone()], "beta");
}

#[test]
fn reusable_selection_explains_overlap_empty_and_excluded_regions() {
    use omnicaliber_core::artifacts::scopes::{ProseScope, ProseSelector};
    let doc = Document::parse("# Policy\nvery\n## Detail\nvery\n\n> very\n\n# Other\nvery");
    let prose = doc.prose();
    let scope = ProseScope {
        include: vec![
            ProseSelector::Section("Policy".into()),
            ProseSelector::Section("Detail".into()),
        ],
        exclude: vec![ProseSelector::Quotation],
    };
    let selected = scope.select(&doc, &prose).unwrap();
    assert_eq!(selected.included().len(), 2);
    assert_eq!(selected.excluded().len(), 1);
    assert_eq!(selected.regions().len(), 4);
    // A custom editorial detector reuses extraction, with its own vocabulary.
    let matches: Vec<_> = prose
        .find("very")
        .unwrap()
        .into_iter()
        .filter_map(|occurrence| selected.occurrence(occurrence.text).unwrap())
        .collect();
    assert_eq!(matches.len(), 2);
    let empty = ProseScope {
        include: vec![ProseSelector::Section("Missing".into())],
        exclude: vec![],
    };
    assert_eq!(
        empty.select(&doc, &prose).unwrap().included(),
        [] as [std::ops::Range<usize>; 0]
    );
}

#[test]
fn unknown_scope_and_concept_requests_are_configuration_errors() {
    for scope in [
        json!({"exclude":["unknown"]}),
        json!({"exclude":[{"concept":"technical/definition@1"}]}),
        json!({"exclude":[{"section":" "}]}),
    ] {
        let parsed = serde_json::from_value::<Config>(
            json!({"rules":{"omnicaliber/preferred-terms":{ "options": {"terms":{"primitive":"building block"},"scope":scope } }}}),
        );
        assert!(parsed.is_err() || parsed.unwrap().select(common::registry(), &[]).is_err());
    }
}

#[tokio::test]
async fn partial_scopes_retain_sibling_findings() {
    struct Partial<'a>(&'a str);
    impl TextSource for Partial<'_> {
        fn resolve_evidence(
            &self,
            span: std::ops::Range<usize>,
        ) -> Result<omnicaliber_core::artifacts::evidence::Evidence, String> {
            omnicaliber_core::artifacts::evidence::source(self.0, span)
        }
        fn source(&self) -> &str {
            self.0
        }
    }
    impl ProseArtifact for Partial<'_> {
        fn prose(&self) -> ProseView {
            let mut builder = ProseBuilder::new(self.0);
            builder.push(self.0, 0..self.0.len()).unwrap();
            builder.finish()
        }
        fn comments(&self) -> Vec<SourceComment> {
            vec![]
        }
        fn prose_regions(
            &self,
        ) -> Result<
            Vec<omnicaliber_core::artifacts::scopes::ProseRegion>,
            omnicaliber_core::artifacts::prose::ProseError,
        > {
            Err(omnicaliber_core::artifacts::prose::ProseError(
                "partial structural extraction".into(),
            ))
        }
    }
    let rules = [
        rule(json!({"terms":{"primitive":"building block"},"scope":{"exclude":["quotation"]}})),
        common::rule("omnicaliber/no-em-dash", serde_json::json!({})),
    ];
    let doc = Partial("A primitive — here.");
    let outcome = omnicaliber_core::semantic::lint_prose_async(&doc, &rules, None).await;
    assert!(!outcome.planned());
    let report = outcome.into_artifacts().remove(0);
    assert_eq!(report.execution_errors().len(), 1);
    assert!(
        report.execution_errors()[0]
            .to_string()
            .contains("partial structural extraction")
    );
    assert_eq!(report.findings().len(), 1);
    assert_eq!(report.findings()[0].rule_id, "omnicaliber/no-em-dash");
}

#[test]
fn unsupported_adapters_reject_requested_scope_even_without_matches() {
    let scoped = rule(json!({"terms":{"absent":"present"},"scope":{"exclude":["quotation"]}}));
    let error = lint_prose(&Coarse, &[scoped]).unwrap_err().join("; ");
    assert!(error.contains("unsupported"));
}

#[test]
fn selection_recomputes_after_heading_and_policy_changes() {
    let policy = json!({"terms":{"primitive":"building block"},"scope":{"exclude":[{"section":"Definition"}]}});
    assert!(findings("# Definition\nprimitive", policy.clone()).is_empty());
    assert_eq!(findings("# Marketing\nprimitive", policy).len(), 1);
    assert_eq!(
        findings(
            "# Definition\nprimitive",
            json!({"terms":{"primitive":"building block"}})
        )
        .len(),
        1
    );
}
