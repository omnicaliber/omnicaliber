//! Deterministic pre-send policies for decoded email snapshots.
use std::{collections::HashSet, ops::Range, sync::LazyLock};

use regex::Regex;

use omnicaliber_core::{
    artifacts::email::{Document, Field, is_address_header},
    execution::Finding,
    finding_management::suppressions::Suppressions,
};

/// Independently selectable checks for rendered outgoing email.
#[derive(Clone, Copy, Debug)]
pub enum EmailRule {
    /// Require a nonempty subject.
    SubjectRequired,
    /// Require a nonempty From header.
    SenderRequired,
    /// Require a mailbox in To, Cc, or Bcc.
    RecipientRequired,
    /// Validate supported address-header syntax.
    AddressValid,
    /// Reject repeated singleton headers, while allowing repeatable trace headers.
    UniqueHeaders,
    /// Require nonempty inline plain text or HTML text/image content.
    BodyRequired,
    /// Require a nonempty inline plain-text alternative when HTML is present.
    PlainTextAlternative,
    /// Detect remaining curly-brace and Mailchimp template fields.
    UnresolvedTemplate,
    /// Require MIME Content-IDs for cid: HTML destinations.
    BrokenCid,
    /// Reject empty or hash-only HTML anchor destinations.
    PlaceholderLink,
    /// Require alt attributes on HTML images, allowing empty decorative alt.
    ImageAlt,
}
impl EmailRule {
    /// All email policies; hosts still explicitly select which ones to enable.
    pub const ALL: [Self; 11] = [
        Self::SubjectRequired,
        Self::SenderRequired,
        Self::RecipientRequired,
        Self::AddressValid,
        Self::UniqueHeaders,
        Self::BodyRequired,
        Self::PlainTextAlternative,
        Self::UnresolvedTemplate,
        Self::BrokenCid,
        Self::PlaceholderLink,
        Self::ImageAlt,
    ];

    /// Stable configuration and diagnostic identifier.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::SubjectRequired => "omnicaliber/email-subject-required",
            Self::SenderRequired => "omnicaliber/email-sender-required",
            Self::RecipientRequired => "omnicaliber/email-recipient-required",
            Self::AddressValid => "omnicaliber/email-address-valid",
            Self::UniqueHeaders => "omnicaliber/email-unique-headers",
            Self::BodyRequired => "omnicaliber/email-body-required",
            Self::PlainTextAlternative => "omnicaliber/email-plain-text-alternative",
            Self::UnresolvedTemplate => "omnicaliber/email-unresolved-template",
            Self::BrokenCid => "omnicaliber/email-broken-cid",
            Self::PlaceholderLink => "omnicaliber/email-placeholder-link",
            Self::ImageAlt => "omnicaliber/email-img-alt",
        }
    }
}
impl EmailRule {
    /// Evaluate this policy against the prepared source and shared suppressions.
    #[must_use]
    pub fn check(
        self,
        document: &Document<'_>,
        suppressions: &Suppressions,
    ) -> omnicaliber_core::rules::CheckResult {
        let mut findings = Vec::new();
        let mut emit = |message: String, span: std::ops::Range<usize>| {
            if !suppressions.suppressed(document, self.id(), span.start) {
                findings.push(Finding {
                    rule_id: omnicaliber_core::rule_id::RuleId::from_static(self.id()),
                    finding_code: None,
                    reference_type: None,
                    structured: None,
                    message,
                    span,
                    related: Vec::new(),
                    frequency: None,
                    confidence: None,
                    fix: None,
                });
            }
        };
        self.evaluate(document, &mut emit);
        omnicaliber_core::rules::CheckResult {
            findings,
            ..omnicaliber_core::rules::CheckResult::default()
        }
    }
}

impl EmailRule {
    /// Emit this policy's findings for `document`: the rule is its own evaluator,
    /// so `lint` dispatches by looping over selected rules rather than matching
    /// them against a central table (internal/161).
    fn evaluate(self, document: &Document<'_>, emit: &mut impl FnMut(String, Range<usize>)) {
        match self {
            EmailRule::SubjectRequired
            | EmailRule::SenderRequired
            | EmailRule::RecipientRequired
            | EmailRule::AddressValid
            | EmailRule::UniqueHeaders => header_checks(document, self, emit),
            EmailRule::BodyRequired => {
                let present = document.parts().iter().any(|part| {
                    part.body.as_ref().is_some_and(|body| {
                        if part.media_type == "text/html" {
                            part.has_content
                        } else {
                            !body.text.trim().is_empty()
                        }
                    })
                });
                if !present {
                    emit("Add nonempty inline text or HTML content; attachments do not supply the message body.".into(), 0..0);
                }
            }
            EmailRule::PlainTextAlternative => {
                for html in document
                    .parts()
                    .iter()
                    .filter(|part| part.media_type == "text/html" && part.body.is_some())
                {
                    let alternative = document
                        .parts()
                        .iter()
                        .filter(|part| part.media_type == "multipart/alternative")
                        .any(|group| {
                            let prefix = format!("{}.", group.path);
                            html.path.starts_with(&prefix)
                                && document.parts().iter().any(|part| {
                                    part.path.starts_with(&prefix)
                                        && part.media_type == "text/plain"
                                        && part
                                            .body
                                            .as_ref()
                                            .is_some_and(|body| !body.text.trim().is_empty())
                                })
                        });
                    if !alternative && let Some(body) = &html.body {
                        emit(
                            format!(
                                "Include a nonempty text/plain body in a shared multipart/alternative with HTML part {}.",
                                html.path
                            ),
                            body.span.clone(),
                        );
                    }
                }
            }
            EmailRule::UnresolvedTemplate => {
                for header in document
                    .headers()
                    .iter()
                    .filter(|header| header.name == "subject" || is_address_header(&header.name))
                {
                    templates(&header.value, &header.name, emit);
                }
                for part in document.parts() {
                    if let Some(field) = if part.media_type == "text/html" {
                        part.html_text.as_ref()
                    } else {
                        part.body.as_ref()
                    } {
                        templates(field, &format!("MIME part {}", part.path), emit);
                    }
                    for attribute in &part.attributes {
                        templates(
                            &attribute.value,
                            &format!("{} in MIME part {}", attribute.name, part.path),
                            emit,
                        );
                    }
                }
            }
            EmailRule::BrokenCid | EmailRule::PlaceholderLink | EmailRule::ImageAlt => {
                html_checks(document, self, emit);
            }
        }
    }
}

fn header_checks(
    document: &Document<'_>,
    rule: EmailRule,
    emit: &mut impl FnMut(String, Range<usize>),
) {
    match rule {
        EmailRule::SubjectRequired | EmailRule::SenderRequired => {
            let name = if matches!(rule, EmailRule::SubjectRequired) {
                "subject"
            } else {
                "from"
            };
            let headers: Vec<_> = document
                .headers()
                .iter()
                .filter(|header| header.name == name)
                .collect();
            if headers.is_empty() {
                emit(format!("Add a nonempty {name} header."), 0..0);
            }
            for header in headers {
                if header.value.text.trim().is_empty() {
                    emit(
                        format!("Use a nonempty {name} header."),
                        header.value.span.clone(),
                    );
                }
            }
        }
        EmailRule::RecipientRequired => {
            if !document.headers().iter().any(|header| {
                matches!(header.name.as_str(), "to" | "cc" | "bcc")
                    && header.mailboxes.is_some_and(|count| count > 0)
            }) {
                emit("Add a recipient mailbox in To, Cc, or Bcc. Envelope-only recipients require disabling this policy.".into(), 0..0);
            }
        }
        EmailRule::AddressValid => {
            for header in document
                .headers()
                .iter()
                .filter(|header| is_address_header(&header.name))
            {
                let empty_allowed = matches!(header.name.as_str(), "bcc" | "to" | "cc");
                if !header.addresses_valid
                    || (!empty_allowed && header.mailboxes == Some(0))
                    || (header.name == "sender" && header.mailboxes != Some(1))
                {
                    emit(
                        format!(
                            "Use a valid mailbox list in {}. This checks syntax, not deliverability.",
                            header.name
                        ),
                        header.value.span.clone(),
                    );
                }
            }
        }
        EmailRule::UniqueHeaders => {
            let mut seen = HashSet::new();
            for header in document.headers() {
                if matches!(
                    header.name.as_str(),
                    "subject"
                        | "from"
                        | "sender"
                        | "reply-to"
                        | "to"
                        | "cc"
                        | "bcc"
                        | "date"
                        | "message-id"
                        | "mime-version"
                        | "content-type"
                        | "content-transfer-encoding"
                ) && !seen.insert(&header.name)
                {
                    emit(
                        format!("Use only one {} header.", header.name),
                        header.value.span.clone(),
                    );
                }
            }
        }
        _ => {}
    }
}

fn templates(field: &Field, label: &str, emit: &mut impl FnMut(String, Range<usize>)) {
    static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\{\{\{?[^{}\r\n]+\}\}\}?|\*\|[A-Za-z][A-Za-z0-9_:.-]*\|\*")
            .unwrap_or_else(|error| panic!("invalid template field pattern: {error}"))
    });
    for token in TOKENS.find_iter(&field.text) {
        emit(
            format!(
                "Unresolved template field {} in {label}; supply a value or an intentional fallback before sending.",
                token.as_str()
            ),
            field.location(token.range()),
        );
    }
}

fn html_checks(
    document: &Document<'_>,
    rule: EmailRule,
    emit: &mut impl FnMut(String, Range<usize>),
) {
    let ids: HashSet<_> = document
        .parts()
        .iter()
        .filter_map(|part| part.content_id.as_deref())
        .collect();
    for part in document.parts() {
        if matches!(rule, EmailRule::ImageAlt) {
            for span in &part.images_without_alt {
                emit(
                    format!(
                        "Add an alt attribute to the image in MIME part {}; use empty alt for decoration.",
                        part.path
                    ),
                    span.clone(),
                );
            }
        }
        for attribute in &part.attributes {
            let value = attribute.value.text.trim();
            if matches!(rule, EmailRule::PlaceholderLink)
                && attribute.link
                && attribute.name == "href"
                && matches!(value, "" | "#")
            {
                emit(
                    format!(
                        "Supply a link destination in MIME part {}; the current destination is empty or #.",
                        part.path
                    ),
                    attribute.value.span.clone(),
                );
            }
            if matches!(rule, EmailRule::BrokenCid)
                && matches!(attribute.name, "src" | "href")
                && value
                    .get(..4)
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case("cid:"))
            {
                let id = decode_cid(&value[4..]);
                if id
                    .as_deref()
                    .is_none_or(|id| id.is_empty() || !ids.contains(id))
                {
                    emit(
                        format!(
                            "CID destination {value} in MIME part {} has no matching MIME Content-ID.",
                            part.path
                        ),
                        attribute.value.span.clone(),
                    );
                }
            }
        }
    }
}

fn decode_cid(value: &str) -> Option<String> {
    let mut decoded = Vec::new();
    let mut bytes = value.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let high = char::from(bytes.next()?).to_digit(16)?;
            let low = char::from(bytes.next()?).to_digit(16)?;
            decoded.push(u8::try_from(high * 16 + low).ok()?);
        } else {
            decoded.push(byte);
        }
    }
    String::from_utf8(decoded).ok()
}
