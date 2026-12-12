//! Email checks operate on decoded fields and retain original message evidence.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;
use common::Primary;

use base64::{Engine, engine::general_purpose::STANDARD};
use omnicaliber_core::{
    artifacts::{
        email::Document,
        text::{ProseArtifact, TextSource},
    },
    config::Config,
    execution::run_results::Diagnostic,
};
use rules_standard::evaluation::email::EmailRule;

fn check(source: &str, selected: &[EmailRule]) -> Vec<Diagnostic> {
    common::lint_email(
        &Document::parse(source).unwrap(),
        &selected
            .iter()
            .copied()
            .map(common::email)
            .collect::<Vec<_>>(),
    )
    .unwrap()
}

fn multipart(kind: &str, parts: &[&str]) -> String {
    format!(
        "From: sender@example.com\nTo: recipient@example.net\nSubject: Hello\nContent-Type: multipart/{kind}; boundary=outer\n\n--outer\n{}\n--outer--\n",
        parts.join("\n--outer\n")
    )
}

#[test]
fn a_complete_plain_message_passes_every_email_policy() {
    let source = "From: Ada <ada@example.com>\r\nTo: Team: bob@example.net, eve@example.net;\r\nSubject: Hello\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nWelcome, friends.\r\n";
    assert!(check(source, &EmailRule::ALL).is_empty());
}

#[test]
fn required_headers_and_body_have_independent_findings() {
    let rules = [
        EmailRule::SubjectRequired,
        EmailRule::SenderRequired,
        EmailRule::RecipientRequired,
        EmailRule::BodyRequired,
    ];
    let findings = check("", &rules);
    assert_eq!(findings.len(), 4);
    assert!(findings.iter().all(|finding| finding.span() == (0..0)));
    assert_eq!(
        check("Subject: \r\n\t \r\n\r\n", &[EmailRule::SubjectRequired]).len(),
        1
    );
    assert!(
        check(
            "Bcc: hidden@example.com\n\n",
            &[EmailRule::RecipientRequired]
        )
        .is_empty()
    );
    assert_eq!(
        check(
            "To: Undisclosed recipients:;\n\n",
            &[EmailRule::RecipientRequired]
        )
        .len(),
        1
    );
}

#[test]
fn mailbox_syntax_checks_groups_empty_bcc_and_sender_cardinality() {
    let valid = "From: \"Doe, Jane\" <jane@example.com>\nTo: Group: a@example.com, b@example.com;\nBcc:\nReply-To: support@example.com\n\n";
    assert!(check(valid, &[EmailRule::AddressValid]).is_empty());
    for source in [
        "From: invalid\n\n",
        "To: @example.com\n\n",
        "To: user@\n\n",
        "To: a@@example.com\n\n",
        "To: <broken\n\n",
        "Sender: a@example.com, b@example.com\n\n",
        "From: Nobody:;\n\n",
    ] {
        assert_eq!(
            check(source, &[EmailRule::AddressValid]).len(),
            1,
            "{source}"
        );
    }
}

#[test]
fn singleton_headers_are_case_insensitive_and_trace_headers_can_repeat() {
    let source = "Subject: first\r\nsUbJeCt: second\r\nReceived: trace one\r\nReceived: trace two\r\n\r\nBody";
    let findings = check(source, &[EmailRule::UniqueHeaders]);
    assert_eq!(findings.len(), 1);
    assert_eq!(&source[findings[0].span().clone()], "second");
}

#[test]
fn literal_placeholders_keep_exact_unicode_and_crlf_coordinates() {
    let source = "Subject: Hi {{first_name}}\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nCafé *|FNAME|*, {{{value}}}.";
    let findings = check(
        source,
        &[EmailRule::UnresolvedTemplate, EmailRule::UnresolvedTemplate],
    );
    assert_eq!(findings.len(), 3);
    assert_eq!(
        findings
            .iter()
            .map(|finding| &source[finding.span().clone()])
            .collect::<Vec<_>>(),
        ["{{first_name}}", "*|FNAME|*", "{{{value}}}"]
    );
    let document = Document::parse(source).unwrap();
    assert_eq!(document.position(findings[1].span().start).unwrap().line, 4);
    assert_eq!(
        document.position(findings[1].span().start).unwrap().column,
        7
    );
    assert!(
        check(
            "Subject: [First name]\n\nHello ,",
            &[EmailRule::UnresolvedTemplate]
        )
        .is_empty()
    );
}

#[test]
fn encoded_and_folded_headers_keep_their_original_envelope() {
    for value in [
        "=?UTF-8?Q?Hi_=7B=7Bname=7D=7D?=",
        "Hi {{first\r\n name}}",
        "=?UTF-8?B?SGkge3tuYW1lfX0=?=",
    ] {
        let source = format!("Subject: {value}\r\n\r\nBody");
        let findings = check(&source, &[EmailRule::UnresolvedTemplate]);
        assert_eq!(findings.len(), 1, "{value}");
        assert_eq!(&source[findings[0].span().clone()], value);
    }
}

#[test]
fn encoded_bodies_decode_before_checking_and_preserve_evidence() {
    for (encoding, body) in [
        ("base64", STANDARD.encode("Hi {{name}}")),
        ("quoted-printable", "Hi =7B=7Bname=7D=7D".into()),
    ] {
        let source = format!(
            "Content-Type: text/plain; charset=utf-8\nContent-Transfer-Encoding: {encoding}\n\n{body}"
        );
        let findings = check(&source, &[EmailRule::UnresolvedTemplate]);
        assert_eq!(findings.len(), 1);
        assert_eq!(&source[findings[0].span().clone()], body);
    }
    let source = "Content-Type: text/plain; charset=iso-8859-1\nContent-Transfer-Encoding: quoted-printable\n\nCaf=E9 {{name}}";
    assert!(
        Document::parse(source)
            .unwrap()
            .prose()
            .text()
            .contains("Café")
    );
    assert_eq!(check(source, &[EmailRule::UnresolvedTemplate]).len(), 1);
}

#[test]
fn html_checks_decode_entities_and_inspect_preheaders_and_attributes() {
    let source = "Content-Type: text/html; charset=utf-8\n\n<div hidden>&#123;&#123;name&#125;&#125;</div><p>Hello</p><a href=\"https://example.com/{{token}}\">Go</a><img alt=\"{{description}}\" src=\"logo.png\">";
    let findings = check(source, &[EmailRule::UnresolvedTemplate]);
    assert_eq!(findings.len(), 3);
    assert!(
        findings
            .iter()
            .any(|finding| source[finding.span().clone()].contains("&#123;"))
    );
    assert!(
        findings
            .iter()
            .any(|finding| &source[finding.span().clone()] == "alt=\"{{description}}\"")
    );
}

#[test]
fn html_link_and_alt_checks_allow_decorative_images_and_real_fragments() {
    let source = "Content-Type: text/html\n\n<a href=\"&#35;\">unfinished</a><a href=\"\">empty</a><a href=\"#section\">section</a><a>no href</a><img src=\"logo\"><img alt=\"\">";
    let findings = check(source, &[EmailRule::PlaceholderLink, EmailRule::ImageAlt]);
    assert_eq!(findings.len(), 3);
    assert_eq!(&source[findings[0].span().clone()], "href=\"&#35;\"");
    assert_eq!(
        findings
            .iter()
            .filter(|finding| finding.rule_id == "omnicaliber/email-img-alt")
            .count(),
        1
    );
}

#[test]
fn html_requires_a_real_mime_alternative_and_attachments_do_not_supply_it() {
    let html = "Content-Type: text/html\n\n<p>Hello</p>";
    let plain = "Content-Type: text/plain\n\nHello";
    assert!(
        check(
            &multipart("alternative", &[plain, html]),
            &[EmailRule::PlainTextAlternative]
        )
        .is_empty()
    );
    for source in [
        multipart("mixed", &[plain, html]),
        multipart(
            "alternative",
            &[
                "Content-Type: text/plain\nContent-Disposition: attachment; filename=note.txt\n\nHello",
                html,
            ],
        ),
        multipart("alternative", &["Content-Type: text/plain\n\n  ", html]),
        html.into(),
    ] {
        assert_eq!(check(&source, &[EmailRule::PlainTextAlternative]).len(), 1);
    }
}

#[test]
fn attachment_content_and_forwarded_messages_are_excluded() {
    let source = multipart(
        "mixed",
        &[
            "Content-Type: text/plain\n\nHello",
            "Content-Type: text/plain\nContent-Disposition: attachment; filename=example.txt\n\n{{name}}",
            "Content-Type: message/rfc822\n\nSubject: {{forwarded}}\n\n{{history}}",
        ],
    );
    assert!(check(&source, &[EmailRule::UnresolvedTemplate]).is_empty());
    assert_eq!(
        check(
            "Content-Type: text/plain\nContent-Disposition: attachment; filename=note.txt\n\nHello",
            &[EmailRule::BodyRequired]
        )
        .len(),
        1
    );
}

#[test]
fn empty_html_and_script_content_do_not_supply_a_body() {
    for body in [
        "",
        "<p>&nbsp;</p>",
        "<!-- Hello -->",
        "<script>Hello</script>",
        "<div hidden>Hello</div>",
    ] {
        assert_eq!(
            check(
                &format!("Content-Type: text/html\n\n{body}"),
                &[EmailRule::BodyRequired]
            )
            .len(),
            1,
            "{body}"
        );
    }
    assert!(
        check(
            "Content-Type: text/html\n\n<img alt=\"Logo\" src=\"logo.png\">",
            &[EmailRule::BodyRequired]
        )
        .is_empty()
    );
}

#[test]
fn cid_checks_use_attachment_inventory_and_percent_decode_identifiers() {
    let source = multipart(
        "related",
        &[
            "Content-Type: text/html\n\n<img src=\"CID:logo%40example\" alt=\"\"><img src=\"cid:missing\" alt=\"\">",
            "Content-Type: image/png\nContent-ID: <logo@example>\nContent-Disposition: inline; filename=logo.png\nContent-Transfer-Encoding: base64\n\naGVsbG8=",
        ],
    );
    let findings = check(&source, &[EmailRule::BrokenCid]);
    assert_eq!(findings.len(), 1);
    assert_eq!(&source[findings[0].span().clone()], "src=\"cid:missing\"");
}

#[test]
fn malformed_mime_and_unknown_encodings_fail_instead_of_passing() {
    for source in [
        "Content-Type: multipart/mixed\n\nBody",
        "Content-Type: multipart/alternative; boundary=x\n\n--x\n\nBody",
        "Content-Transfer-Encoding: unknown\n\n{{name}}",
        "Content-Transfer-Encoding: base64\n\n%%%",
    ] {
        assert!(Document::parse(source).is_err(), "{source}");
    }
}

#[test]
fn shared_prose_maps_html_entities_and_rejects_other_format_rules() {
    let source = "Subject: Hello\nContent-Type: text/html; charset=utf-8\n\n<p>one&mdash;two</p>";
    let document = Document::parse(source).unwrap();
    let findings = common::lint_email(
        &document,
        &[common::rule(
            "omnicaliber/no-em-dash",
            serde_json::json!({}),
        )],
    )
    .unwrap();
    assert_eq!(findings.len(), 1);
    assert_eq!(&source[findings[0].span().clone()], "&mdash;");
    assert!(
        common::lint_email(
            &document,
            &[common::rule(
                "omnicaliber/svg-viewbox",
                serde_json::json!({})
            )]
        )
        .is_err()
    );
    assert!(
        common::lint(
            &omnicaliber_core::artifacts::markdown::Document::parse("text"),
            &[common::email(EmailRule::SubjectRequired)]
        )
        .is_err()
    );
}

#[test]
fn every_email_rule_is_selectable_and_rejects_unsupported_options() {
    for rule in EmailRule::ALL {
        let config: Config =
            serde_json::from_value(serde_json::json!({"rules": {rule.id(): {}}})).unwrap();
        assert_eq!(
            config.select(common::registry(), &[]).unwrap()[0].id(),
            rule.id()
        );
        for options in [
            serde_json::json!({"max_chars": 10}),
            serde_json::json!({"max_per_1000_words": 10}),
            serde_json::json!({"schema": {}}),
        ] {
            let config: Config = serde_json::from_value(
                serde_json::json!({"rules": {rule.id(): {"options": options}}}),
            )
            .unwrap();
            assert!(config.select(common::registry(), &[]).is_err());
        }
    }
    let config: Config = serde_json::from_str(r#"{"rules":{"email-unknown":{}}}"#).unwrap();
    assert!(config.select(common::registry(), &[]).is_err());
}

#[test]
fn quoted_local_parts_are_valid_with_or_without_angle_brackets() {
    for address in [
        r#""foo bar"@example.com"#,
        r#""foo@bar"@example.com"#,
        r#"<"foo bar"@example.com>"#,
    ] {
        let source = format!("From: {address}\nTo: {address}\n\nHello");
        assert!(
            check(
                &source,
                &[EmailRule::AddressValid, EmailRule::RecipientRequired]
            )
            .is_empty(),
            "{source}"
        );
    }
}

#[test]
fn a_bad_mailbox_does_not_hide_a_valid_recipient() {
    for recipients in ["alice@example.com, bad@", "Group: alice@example.com, bad@;"] {
        let source = format!("To: {recipients}\n\nHello");
        let findings = check(
            &source,
            &[EmailRule::AddressValid, EmailRule::RecipientRequired],
        );
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].rule_id, "omnicaliber/email-address-valid");
    }
}

#[test]
fn quoted_mailboxes_work_in_lists_and_groups_without_changing_display_names() {
    for recipients in [
        r#""foo bar"@example.com, alice@example.com"#,
        r#"Group: "foo@bar"@example.com;"#,
        r#""Team, Inc": "foo,bar"@example.com, (comment) "foo bar"@example.com;"#,
        r#""Quoted name" <alice@example.com>, "foo bar"@example.com"#,
        r#"=?UTF-8?Q?Doe=2C_Jane?= <jane@example.com>, "foo bar"@example.com"#,
    ] {
        let source = format!("To: {recipients}\n\nHello");
        assert!(
            check(
                &source,
                &[EmailRule::AddressValid, EmailRule::RecipientRequired]
            )
            .is_empty(),
            "{source}"
        );
    }
    for recipients in [
        r#""bad local"@"#,
        r#""name" garbage"#,
        r#""unterminated@example.com"#,
    ] {
        let source = format!("To: {recipients}\n\nHello");
        assert_eq!(
            check(&source, &[EmailRule::AddressValid]).len(),
            1,
            "{source}"
        );
    }
}
