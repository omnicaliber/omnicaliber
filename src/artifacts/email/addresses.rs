//! Preserve quoted addr-specs when adapting mailparse's address-list grammar.
use mailparse::{MailAddrList, MailHeader, MailParseError};

pub(super) fn parse(header: &MailHeader<'_>) -> Result<MailAddrList, MailParseError> {
    let raw = std::str::from_utf8(header.get_value_raw())
        .map_err(|_| MailParseError::Generic("address header is not UTF-8"))?;
    let normalized = bracket_quoted_mailboxes(raw);
    // Keep encoded display names encoded until addrparse_header tokenizes them.
    let source = format!("To: {normalized}");
    let (header, _) = mailparse::parse_header(source.as_bytes())?;
    mailparse::addrparse_header(&header)
}

// mailparse treats a leading quote as a display name even when followed by @.
// Add brackets only around independently validated quoted addr-specs, preserving
// list/group delimiters, comments, display names, and original diagnostic spans.
fn bracket_quoted_mailboxes(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut output = String::new();
    let mut copied = 0;
    let mut cursor = 0;
    let mut comment_depth = 0;
    let mut bracketed = false;
    let mut mailbox_start = true;
    while let Some(&byte) = bytes.get(cursor) {
        if comment_depth > 0 {
            match byte {
                b'\\' => cursor += 1,
                b'(' => comment_depth += 1,
                b')' => comment_depth -= 1,
                _ => {}
            }
        } else {
            match byte {
                b'(' => comment_depth = 1,
                b'<' => {
                    bracketed = true;
                    mailbox_start = false;
                }
                b'>' => bracketed = false,
                b',' | b':' | b';' if !bracketed => mailbox_start = true,
                b'"' => {
                    let Some(quote_end) = quoted_end(bytes, cursor + 1) else {
                        break;
                    };
                    if mailbox_start && !bracketed && bytes.get(quote_end) == Some(&b'@') {
                        let end = bytes[quote_end..]
                            .iter()
                            .position(|byte| {
                                byte.is_ascii_whitespace()
                                    || matches!(byte, b',' | b';' | b'(' | b')' | b'<' | b'>')
                            })
                            .map_or(bytes.len(), |length| quote_end + length);
                        let candidate = &raw[cursor..end];
                        if email_address::EmailAddress::parse_with_options(
                            candidate,
                            email_address::Options {
                                allow_display_text: false,
                                ..email_address::Options::default()
                            },
                        )
                        .is_ok()
                        {
                            output.push_str(&raw[copied..cursor]);
                            output.push('<');
                            output.push_str(candidate);
                            output.push('>');
                            copied = end;
                            cursor = end;
                            mailbox_start = false;
                            continue;
                        }
                    }
                    cursor = quote_end;
                    mailbox_start = false;
                    continue;
                }
                byte if !byte.is_ascii_whitespace() => mailbox_start = false,
                _ => {}
            }
        }
        cursor += 1;
    }
    output.push_str(&raw[copied..]);
    output
}

fn quoted_end(bytes: &[u8], mut cursor: usize) -> Option<usize> {
    while let Some(&byte) = bytes.get(cursor) {
        match byte {
            b'"' => return Some(cursor + 1),
            b'\\' => cursor += 1,
            _ => {}
        }
        cursor += 1;
    }
    None
}
