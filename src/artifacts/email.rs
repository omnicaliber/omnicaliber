//! Decoded MIME email fields with evidence in the original UTF-8 message.
mod addresses;
use std::ops::Range;

use mailparse::{DispositionType, MailHeaderMap, ParsedMail};

use super::{
    html,
    prose::{ProseBuilder, ProseView},
    text::{Position, ProseArtifact, SourceComment, SourceIndex, TextSource},
};

/// A decoded field, backed by an original source envelope.
#[derive(Clone, Debug)]
pub struct Field {
    /// Decoded field value.
    pub text: String,
    /// Original header value, body, or HTML field envelope.
    pub span: Range<usize>,
    literal: bool,
}
impl Field {
    /// Map a decoded match to source, using the whole envelope after decoding.
    #[must_use]
    pub fn location(&self, range: Range<usize>) -> Range<usize> {
        if self.literal && self.text.get(range.clone()).is_some() {
            self.span.start + range.start..self.span.start + range.end
        } else {
            self.span.clone()
        }
    }
}

/// A top-level message header, preserving duplicates and order.
#[derive(Debug)]
pub struct Header {
    /// Lowercase header name.
    pub name: String,
    /// Unfolded and RFC 2047 decoded value.
    pub value: Field,
    /// Valid mailbox count; absent when list parsing failed or is inapplicable.
    pub mailboxes: Option<usize>,
    /// Whether the entire address list parsed and every mailbox has valid syntax.
    pub addresses_valid: bool,
}

/// A relevant HTML attribute in a decoded email body.
#[derive(Debug)]
pub struct Attribute {
    /// Lowercase attribute name.
    pub name: &'static str,
    /// Decoded attribute and its original evidence.
    pub value: Field,
    /// Whether the owning element is an HTML anchor.
    pub link: bool,
}

/// A MIME part, including attachments for content-ID inventory.
#[derive(Debug)]
pub struct Part {
    /// Stable one-based MIME path, starting at `1` for the root.
    pub path: String,
    /// Lowercase media type.
    pub media_type: String,
    /// Whether this part or its ancestor is an attachment.
    pub attachment: bool,
    /// Content-ID without surrounding angle brackets.
    pub content_id: Option<String>,
    /// Decoded text body, only for inline text/plain and text/html leaves.
    pub body: Option<Field>,
    /// Decoded HTML body text, including hidden preheaders and literal examples.
    pub html_text: Option<Field>,
    /// Selected HTML attributes, including alt text and destinations.
    pub attributes: Vec<Attribute>,
    /// Image locations with no alt attribute; empty alt is allowed.
    pub images_without_alt: Vec<Range<usize>>,
    /// Whether the HTML body has eligible prose or an image without a hidden attribute.
    pub has_content: bool,
}

/// An immutable UTF-8 `.eml` snapshot with decoded headers and MIME parts.
#[derive(Debug)]
pub struct Document<'a> {
    source: &'a str,
    headers: Vec<Header>,
    parts: Vec<Part>,
    prose: ProseView,
    lines: SourceIndex,
}
impl<'a> Document<'a> {
    /// Parse MIME and decode text without network access or rendering.
    ///
    /// # Errors
    /// Rejects parser/decoding errors, incomplete multipart boundaries, invalid
    /// HTML mappings, and non-text sources must be converted to UTF-8 by the host.
    pub fn parse(source: &'a str) -> Result<Self, String> {
        let parsed = mailparse::parse_mail(source.as_bytes()).map_err(|error| error.to_string())?;
        let headers = parsed
            .headers
            .iter()
            .map(|header| {
                let name = header.get_key().to_ascii_lowercase();
                let (mailboxes, addresses_valid) = if is_address_header(&name) {
                    address_facts(header)
                } else {
                    (None, false)
                };
                Header {
                    name,
                    value: field(source, header.get_value_raw(), header.get_value()),
                    mailboxes,
                    addresses_valid,
                }
            })
            .collect::<Vec<_>>();
        let mut builder = ProseBuilder::new(source);
        for header in &headers {
            if header.name == "subject" {
                push_field(&mut builder, &header.value)?;
            }
        }
        let mut parts = Vec::new();
        collect(source, &parsed, "1", false, &mut parts, &mut builder)?;
        Ok(Self {
            source,
            headers,
            parts,
            prose: builder.finish(),
            lines: SourceIndex::default(),
        })
    }

    /// Headers in original order, including duplicates.
    #[must_use]
    pub fn headers(&self) -> &[Header] {
        &self.headers
    }

    /// MIME parts in preorder, with attachment content excluded from text analysis.
    #[must_use]
    pub fn parts(&self) -> &[Part] {
        &self.parts
    }
}
impl TextSource for Document<'_> {
    fn resolve_evidence(
        &self,
        span: std::ops::Range<usize>,
    ) -> Result<crate::artifacts::evidence::Evidence, String> {
        let mut evidence = self.lines.evidence(self.source(), span.clone())?;
        let fields =
            self.headers
                .iter()
                .map(|header| &header.value)
                .chain(self.parts.iter().flat_map(|part| {
                    part.body
                        .iter()
                        .chain(part.html_text.iter())
                        .chain(part.attributes.iter().map(|attribute| &attribute.value))
                }));
        if fields.into_iter().any(|field| {
            !field.literal && field.span.start < span.end && span.start < field.span.end
        }) {
            evidence.coarse();
        }
        Ok(evidence)
    }

    fn source(&self) -> &str {
        self.source
    }
    fn position(&self, offset: usize) -> Option<Position> {
        self.lines.position(self.source, offset)
    }
}
impl ProseArtifact for Document<'_> {
    fn prose(&self) -> ProseView {
        self.prose.clone()
    }
    // Encoded MIME destroys source-line correspondence. Email uses configuration
    // and baselines instead of interpreting comment directives as controls.
    fn comments(&self) -> Vec<SourceComment> {
        Vec::new()
    }
}

/// Whether a header carries a mailbox list in the supported message profile.
#[must_use]
pub fn is_address_header(name: &str) -> bool {
    matches!(name, "from" | "sender" | "to" | "cc" | "bcc" | "reply-to")
}

fn address_facts(header: &mailparse::MailHeader<'_>) -> (Option<usize>, bool) {
    let Ok(addresses) = addresses::parse(header) else {
        return (None, false);
    };
    let valid = addresses
        .iter()
        .map(|address| match address {
            mailparse::MailAddr::Single(mailbox) => {
                usize::from(email_address::EmailAddress::is_valid(&mailbox.addr))
            }
            mailparse::MailAddr::Group(group) => group
                .addrs
                .iter()
                .filter(|mailbox| email_address::EmailAddress::is_valid(&mailbox.addr))
                .count(),
        })
        .sum::<usize>();
    (Some(valid), valid == addresses.count_addrs())
}

fn field(source: &str, raw: &[u8], text: String) -> Field {
    // mailparse returns borrowed slices of the input, including unfolded headers.
    let start = raw.as_ptr() as usize - source.as_ptr() as usize;
    let span = start..start + raw.len();
    let literal = source.get(span.clone()) == Some(text.as_str());
    Field {
        text,
        span,
        literal,
    }
}

fn push_field(builder: &mut ProseBuilder<'_>, field: &Field) -> Result<(), String> {
    builder.insert_block_break();
    if !field.text.is_empty() {
        builder
            .push(&field.text, field.span.clone())
            .map_err(|error| error.to_string())?;
    }
    builder.insert_block_break();
    Ok(())
}

fn collect(
    source: &str,
    parsed: &ParsedMail<'_>,
    path: &str,
    inherited_attachment: bool,
    parts: &mut Vec<Part>,
    builder: &mut ProseBuilder<'_>,
) -> Result<(), String> {
    let disposition = parsed.get_content_disposition();
    let attachment = inherited_attachment
        || disposition.disposition == DispositionType::Attachment
        || disposition.params.contains_key("filename")
        || parsed.ctype.params.contains_key("name");
    let media_type = parsed.ctype.mimetype.to_ascii_lowercase();
    if media_type.starts_with("multipart/") {
        let boundary = parsed
            .ctype
            .params
            .get("boundary")
            .ok_or("multipart email has no boundary")?;
        let closing = format!("--{boundary}--");
        if boundary.is_empty()
            || parsed.subparts.is_empty()
            || !parsed.raw_bytes.split(|byte| *byte == b'\n').any(|line| {
                std::str::from_utf8(line)
                    .is_ok_and(|line| line.trim_end_matches(['\r', ' ', '\t']) == closing)
            })
        {
            return Err(format!(
                "MIME part {path} has an incomplete multipart boundary"
            ));
        }
    }
    let mut part = Part {
        path: path.to_owned(),
        media_type,
        attachment,
        content_id: parsed.headers.get_first_value("Content-ID").map(|value| {
            value
                .trim()
                .trim_start_matches('<')
                .trim_end_matches('>')
                .to_owned()
        }),
        body: None,
        html_text: None,
        attributes: Vec::new(),
        images_without_alt: Vec::new(),
        has_content: false,
    };
    if !attachment && matches!(part.media_type.as_str(), "text/plain" | "text/html") {
        let encoding = parsed
            .headers
            .get_first_value("Content-Transfer-Encoding")
            .unwrap_or_default();
        if !matches!(
            encoding.trim().to_ascii_lowercase().as_str(),
            "" | "7bit" | "8bit" | "binary" | "base64" | "quoted-printable"
        ) {
            return Err(format!(
                "MIME part {path} has an unsupported transfer encoding"
            ));
        }
        let body = parsed.get_body_encoded();
        let raw = match &body {
            mailparse::body::Body::Base64(body) | mailparse::body::Body::QuotedPrintable(body) => {
                body.get_raw()
            }
            mailparse::body::Body::SevenBit(body) | mailparse::body::Body::EightBit(body) => {
                body.get_raw()
            }
            mailparse::body::Body::Binary(body) => body.get_raw(),
        };
        let decoded = parsed
            .get_body()
            .map_err(|error| format!("MIME part {path}: {error}"))?;
        let body = field(source, raw, decoded);
        if part.media_type == "text/html" {
            inspect_html(&body, &mut part, builder)?;
        } else {
            push_field(builder, &body)?;
        }
        part.body = Some(body);
    }
    parts.push(part);
    for (index, child) in parsed.subparts.iter().enumerate() {
        collect(
            source,
            child,
            &format!("{path}.{}", index + 1),
            attachment,
            parts,
            builder,
        )?;
    }
    Ok(())
}

fn nested_field(body: &Field, value: super::text::TextField) -> Field {
    let range = value.span.unwrap_or(0..body.text.len());
    let literal = body.literal && body.text.get(range.clone()) == Some(value.text.as_str());
    Field {
        text: value.text,
        span: body.location(range),
        literal,
    }
}

fn inspect_html(
    body: &Field,
    part: &mut Part,
    builder: &mut ProseBuilder<'_>,
) -> Result<(), String> {
    let html = html::Document::parse(&body.text).map_err(|error| error.to_string())?;
    let prose = html.prose();
    part.has_content = !prose.text().trim().is_empty();
    builder.insert_block_break();
    let block_starts: std::collections::HashSet<_> =
        prose.blocks().map(|block| block.start).collect();
    // Retain HTML entity/inline evidence for literal MIME bodies; transformed
    // MIME bodies deliberately map to their complete encoded body envelope.
    for (start, character) in prose.text().char_indices() {
        if block_starts.contains(&start) {
            builder.insert_block_break();
        }
        let range = start..start + character.len_utf8();
        if let Ok(occurrence) = prose.occurrence(range.clone()) {
            let span = occurrence.spans[0].start
                ..occurrence
                    .spans
                    .last()
                    .map_or(occurrence.spans[0].end, |span| span.end);
            builder
                .push(&prose.text()[range], body.location(span))
                .map_err(|error| error.to_string())?;
        } else {
            builder.insert_separator();
        }
    }
    builder.insert_block_break();
    for element in html.structure().elements() {
        if element.is_html("body") {
            part.html_text = Some(nested_field(body, element.text()));
        }
        if element.is_html("img") {
            part.has_content |= !element.hidden();
            if element.attribute("alt").is_none() {
                part.images_without_alt
                    .push(body.location(element.span().unwrap_or(0..body.text.len())));
            }
        }
        for name in ["alt", "title", "href", "src"] {
            if let Some(value) = element.attribute(name) {
                part.attributes.push(Attribute {
                    name,
                    value: nested_field(body, value),
                    link: element.is_html("a"),
                });
            }
        }
    }
    Ok(())
}
