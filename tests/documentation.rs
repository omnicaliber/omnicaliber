//! Documentation policies assert findings, evidence, scope, and incomplete checks.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;
use common::{Primary, lint};
use omnicaliber_core::artifacts::markdown::Document;
use rules_standard::evaluation::documentation::DocumentationPolicy;
use serde_json::json;

fn policy(mode: &str) -> DocumentationPolicy {
    serde_json::from_value(
        json!({"edition":"ASD-STE100 Issue 9", "document_type":"technical", "mode":mode}),
    )
    .unwrap()
}
fn check(
    text: &str,
    policy: DocumentationPolicy,
) -> Vec<omnicaliber_core::execution::run_results::Diagnostic> {
    let options = serde_json::to_value(policy).unwrap();
    lint(
        &Document::parse(text),
        &[common::rule(
            "omnicaliber/documentation",
            serde_json::json!({"documentation": options}),
        )],
    )
    .unwrap()
}
#[test]
fn sentence_modes_boundaries_and_section_overrides() {
    let twenty = "one ".repeat(20);
    assert!(check(&twenty, policy("procedural")).is_empty());
    assert_eq!(
        check(&format!("{twenty}extra."), policy("procedural"))[0]
            .finding_code
            .as_deref(),
        Some("sentence-length")
    );
    assert!(check(&format!("{twenty}extra."), policy("descriptive")).is_empty());
    assert_eq!(check(&"word ".repeat(26), policy("descriptive")).len(), 1);
    let mut p = policy("procedural");
    p.section_modes.insert(
        "Context".into(),
        rules_standard::evaluation::documentation::TextMode::Descriptive,
    );
    assert!(check(&format!("## Context\n\n{twenty}extra."), p).is_empty());
}
#[test]
fn ste_atoms_labels_identifiers_parentheses_and_lists() {
    let prefix = "word ".repeat(19);
    for atom in [
        "café",
        "soap-and-water",
        "3.14",
        "10 kg",
        "10 degrees Celsius",
        "10 a.m.",
        "No. 1",
        "36L7",
        "a.m.",
        "\"Service Overview\"",
        "“Service Overview”",
        "`some.long_identifier`",
        "[label](https://example.com/path)",
    ] {
        assert!(
            check(&format!("{prefix}{atom}"), policy("procedural")).is_empty(),
            "{atom}"
        );
        assert!(
            check(&format!("{prefix}{atom} extra"), policy("procedural"))
                .iter()
                .any(|f| f.finding_code.as_deref() == Some("sentence-length")),
            "{atom}"
        );
    }
    let list = format!("{prefix}list:\n\n1. {prefix}item\n2. {prefix}item\n");
    assert!(check(&list, policy("procedural")).is_empty());
    assert_eq!(
        check(
            &format!("Read ({}).", "word ".repeat(21)),
            policy("procedural")
        )
        .len(),
        1
    );
    assert!(check(&format!("{prefix}(short text)"), policy("procedural")).is_empty());
    // A colon in ordinary prose cannot conceal an overlong sentence.
    assert_eq!(
        check(
            &format!("{prefix}word: another word."),
            policy("procedural")
        )
        .len(),
        1
    );
    let mut p = policy("procedural");
    p.atoms.insert(
        "World Health Organization".into(),
        "Rule 8.6 organization name".into(),
    );
    assert!(check(&format!("{prefix}World Health Organization"), p).is_empty());
}
#[test]
fn paragraphs_and_unicode_evidence() {
    assert!(check(&"Text. ".repeat(6), policy("descriptive")).is_empty());
    assert_eq!(
        check(&"Text. ".repeat(7), policy("descriptive"))[0]
            .finding_code
            .as_deref(),
        Some("paragraph-length")
    );
    let source = "Café [can’t](https://example.com); use `don't;` here.\n\n```sh\ndon't;\n```\n";
    let findings = check(source, policy("descriptive"));
    assert_eq!(findings.len(), 2);
    assert!(
        findings
            .iter()
            .any(|f| &source[f.span().clone()] == "can’t")
    );
    assert!(findings.iter().any(|f| &source[f.span().clone()] == ";"));
    let source = "Unicode &#233; can&#39;t work.";
    assert_eq!(
        check(source, policy("descriptive"))[0]
            .finding_code
            .as_deref(),
        Some("contraction")
    );
}
#[test]
fn exceptions_are_exact_quoted_and_do_not_hide_surrounding_prose() {
    use rules_standard::evaluation::documentation::{Exception, ExceptionCategory};
    for category in [
        ExceptionCategory::UiLabel,
        ExceptionCategory::Diagnostic,
        ExceptionCategory::InvalidExample,
        ExceptionCategory::AttributedEvidence,
    ] {
        let mut p = policy("descriptive");
        p.exceptions.push(Exception {text:"Don't; retry".into(), category, reason:"Exact diagnostic from the supplied fixture; expected contraction and semicolon findings".into()});
        assert!(check("Select \"Don't; retry\".", p.clone()).is_empty());
        assert_eq!(check("Don't; retry", p.clone()).len(), 2);
        assert_eq!(check("Select \"Don't; retry\"; don't wait.", p).len(), 2);
    }
    assert_eq!(check("\"Don't; retry\"", policy("descriptive")).len(), 2);
}
#[test]
fn structure_uses_declared_roles_instead_of_magic_headings() {
    let mut p = policy("procedural");
    p.document_type = rules_standard::evaluation::documentation::DocumentType::Tutorial;
    p.structure = true;
    p.roles = [
        ("prerequisites", "Start"),
        ("example", "Start"),
        ("actions", "Try it"),
        ("results", "Observe"),
    ]
    .into_iter()
    .map(|(a, b)| (a.into(), b.into()))
    .collect();
    let text = "---\ndocumentation-type: tutorial\n---\n## Start\n\nUse a browser and the fixed sample.\n\n## Try it\n\n1. Open the sample.\n\n## Observe\n\nThe result appears.\n";
    assert!(check(text, p.clone()).is_empty());
    assert!(
        check(&text.replace("1. Open", "Open"), p.clone())
            .iter()
            .any(|f| f.finding_code.as_deref() == Some("document-structure"))
    );
    assert!(
        check(&text.replace("tutorial", "reference"), p)
            .iter()
            .any(|f| f.finding_code.as_deref() == Some("document-type"))
    );
}
#[test]
fn supplied_dictionary_requires_provenance_and_does_not_approve_every_technical_word() {
    let mut p = policy("descriptive");
    p.dictionary = Some(serde_json::from_value(json!({"edition":p.edition,"source":"test fixture v1", "permission":"original test data", "entries":[{"spelling":"run","part_of_speech":"verb","meaning":"execute","context":"software"}]})).unwrap());
    assert!(check("Run `some_identifier`.", p.clone()).is_empty());
    assert_eq!(
        check("Runs.", p.clone())[0].finding_code.as_deref(),
        Some("vocabulary-spelling")
    );
    p.dictionary.as_mut().unwrap().permission.clear();
    assert!(p.validate().is_err());
}
#[test]
fn invalid_disabled_policy_and_wrong_rule_options_fail_configuration() {
    use omnicaliber_core::config::Config;
    let config: Config = serde_json::from_value(json!({"rules":{"omnicaliber/documentation":{"enabled":false,"options":{"documentation":{"edition":"Issue 8", "mode":"descriptive","document_type":"technical"}}}}})).unwrap();
    assert!(
        config
            .compile(common::registry(), std::path::Path::new("."))
            .is_err()
    );
    let invalid: Config = serde_json::from_value(json!({"rules":{"omnicaliber/documentation":{"options":{"documentation":{"edition":"ASD-STE100 Issue 9", "mode":"descriptive"}}}}})).unwrap();
    assert!(invalid.select(common::registry(), &[]).is_err());
}

#[test]
fn suppressions_and_atoms_preserve_policy_boundaries() {
    let text = "<!-- omnicaliber-disable omnicaliber/documentation -->\nDon't wait; run.\n<!-- omnicaliber-enable omnicaliber/documentation -->\n\nDon't wait.";
    let findings = check(text, policy("descriptive"));
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].span().start, text.rfind("Don't").unwrap());
    let mut p = policy("procedural");
    p.atoms
        .insert("Don't wait".into(), "Exact label under rule 8.6".into());
    assert!(
        check("Don't wait.", p)
            .iter()
            .any(|f| f.finding_code.as_deref() == Some("contraction"))
    );
}

#[test]
fn parenthesized_identifiers_do_not_create_paragraph_sentences() {
    for identifier in ["10", "IFE", "B/C", "36L7", "a.m.", "No. 1"] {
        let text = format!(
            "Remove the pin ({identifier}). Check the seal. Close the panel. Turn the handle. Start the pump. Check the result."
        );
        assert!(
            check(&text, policy("procedural")).is_empty(),
            "{identifier}"
        );
    }
    let text = "Remove the pin (the label is off). Check the seal. Close the panel. Turn the handle. Start the pump. Check the result.";
    assert!(
        check(text, policy("procedural"))
            .iter()
            .any(|f| f.finding_code.as_deref() == Some("paragraph-length"))
    );
}

#[test]
fn procedure_roles_follow_reading_order() {
    let mut policy = policy("procedural");
    policy.document_type = rules_standard::evaluation::documentation::DocumentType::HowTo;
    policy.structure = true;
    policy.roles = [
        ("prerequisites", "Prepare"),
        ("actions", "Run"),
        ("results", "Verify"),
    ]
    .into_iter()
    .map(|(role, heading)| (role.into(), heading.into()))
    .collect();
    let header = "---\ndocumentation-type: how-to\n---\n";
    let setup = "## Prepare\n\nInstall the CLI.\n\n";
    let action = "## Run\n\nCheck the file.\n\n";
    let result = "## Verify\n\nRead the report.\n";
    let correct = format!("{header}{setup}{action}{result}");
    assert!(check(&correct, policy.clone()).is_empty());
    for text in [
        format!("{header}{action}{setup}{result}"),
        format!("{header}{setup}{result}\n{action}"),
    ] {
        let findings = check(&text, policy.clone());
        assert_eq!(findings.len(), 1);
        assert_eq!(
            findings[0].finding_code.as_deref(),
            Some("document-structure")
        );
        assert_eq!(&text[findings[0].span()], "Check the file.");
    }
    let missing = check(&format!("{header}{setup}{action}"), policy.clone());
    assert_eq!(missing.len(), 1);
    assert!(missing[0].message.contains("missing"));
    policy.roles.insert("results".into(), "Run".into());
    assert!(check(&correct, policy).is_empty());
}
