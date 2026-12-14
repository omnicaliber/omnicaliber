//! Email addresses found in a document, with original evidence.
//!
//! An adapter gives its links and its text. This module finds the addresses, so
//! every format follows the same rules for `mailto:` and for bare text.
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    sync::LazyLock,
};

use regex::Regex;

use super::{
    evidence::Snapshot,
    prose::{ProseView, UnreadRegion},
};

/// How a document spells an address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// A Markdown email autolink, such as `<name@example.com>`.
    Autolink,
    /// A recipient of a `mailto:` link.
    Mailto,
    /// Characters that match the pattern for an address, with no link syntax.
    Text,
}

impl Form {
    /// Stable name, shared with the worker protocol.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Autolink => "autolink",
            Self::Mailto => "mailto",
            Self::Text => "text",
        }
    }
}

/// The kind of content that holds an address.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Context {
    /// Text for a reader.
    Prose,
    /// Inline code, a code block, or JavaScript in MDX.
    Code,
}

impl Context {
    /// Stable name, shared with the worker protocol.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Prose => "prose",
            Self::Code => "code",
        }
    }
}

/// One occurrence of an address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmailAddress {
    /// Identity within the snapshot, in document order.
    pub id: String,
    /// Decoded address without `mailto:` or its query. A `mailto:` recipient
    /// that isn't a valid address is kept as written.
    pub address: String,
    /// How the document spells it.
    pub form: Form,
    /// Whether it's in prose or in code.
    pub context: Context,
    /// Whether the syntax is valid. This doesn't show that the mailbox exists.
    pub valid: bool,
    /// Original UTF-8 envelope: the link for a `mailto:` link in Markdown, the
    /// `href` attribute in HTML, the element in MDX, or the text itself.
    /// Recipients of one link share it.
    pub span: Range<usize>,
}

/// The addresses of one snapshot, and the parts that may hold more.
#[derive(Clone, Debug)]
pub struct EmailAddressFacts {
    snapshot: Snapshot,
    addresses: Vec<EmailAddress>,
    gaps: Vec<UnreadRegion>,
    unread: Vec<UnreadRegion>,
}

impl EmailAddressFacts {
    /// Identity of the original bytes to which every span refers.
    #[must_use]
    pub const fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }

    /// Addresses in document order.
    #[must_use]
    pub fn addresses(&self) -> &[EmailAddress] {
        &self.addresses
    }

    /// Regions whose addresses the adapter couldn't read. Without any, an empty
    /// [`Self::addresses`] means that the document has none, apart from the
    /// adapter's documented exclusions.
    #[must_use]
    pub fn gaps(&self) -> &[UnreadRegion] {
        &self.gaps
    }

    /// Regions that hold addresses labeled [`Context::Code`] but that may be
    /// prose, such as an indented admonition.
    #[must_use]
    pub fn unread(&self) -> &[UnreadRegion] {
        &self.unread
    }
}

/// A document whose email addresses can be extracted.
pub trait EmailAddressArtifact {
    /// Every address that the adapter can read, with the parts that it can't.
    fn email_addresses(&self) -> EmailAddressFacts;
}

/// What a link points to, decoded.
pub(in crate::artifacts) enum Target {
    /// The address of an email autolink.
    Address(String),
    /// Any URL. Only a `mailto:` URL gives addresses.
    Url(String),
}

/// A link that an adapter found.
pub(in crate::artifacts) struct Link {
    pub target: Target,
    pub context: Context,
    /// Evidence for the destination.
    pub span: Range<usize>,
    /// Everything between the link's delimiters, including its label.
    pub envelope: Range<usize>,
}

/// Collects one document's links and text.
pub(in crate::artifacts) struct Collector<'a> {
    source: &'a str,
    found: Vec<EmailAddress>,
    /// The links that give each lowercase address, in source order.
    links: HashMap<String, Vec<Range<usize>>>,
    gaps: Vec<UnreadRegion>,
}

impl<'a> Collector<'a> {
    pub(in crate::artifacts) fn new(source: &'a str) -> Self {
        Self {
            source,
            found: Vec::new(),
            links: HashMap::new(),
            gaps: Vec::new(),
        }
    }

    /// Record the addresses of every link. Call this before [`Self::text`], which
    /// leaves out a link's own label.
    pub(in crate::artifacts) fn links(&mut self, mut links: Vec<Link>) {
        links.sort_by_key(|link| link.envelope.start);
        let mut seen = HashSet::new();
        for link in links {
            // HTML recovery can copy an element, with the same source.
            let first = seen.insert((link.span.start, link.span.end));
            let (form, recipients) = match link.target {
                Target::Address(address) => (Form::Autolink, vec![address]),
                Target::Url(url) => (Form::Mailto, recipients(&url)),
            };
            for address in recipients {
                self.links
                    .entry(address.to_ascii_lowercase())
                    .or_default()
                    .push(link.envelope.clone());
                if first {
                    self.push(address, form, link.context, link.span.clone());
                }
            }
        }
    }

    /// Record the addresses in a view's text.
    fn text(&mut self, view: &ProseView, context: Context) {
        for range in bare(view.text()) {
            let address = &view.text()[range.clone()];
            let Some(span) = view.occurrence(range.clone()).ok().and_then(|occurrence| {
                let start = occurrence.spans.iter().map(|span| span.start).min()?;
                let end = occurrence.spans.iter().map(|span| span.end).max()?;
                Some(start..end)
            }) else {
                self.gap(UnreadRegion {
                    span: 0..self.source.len(),
                    reason: format!("{address:?} has no original source span"),
                });
                continue;
            };
            if !self.labels_link(address, &span) {
                self.push(address.to_owned(), Form::Text, context, span);
            }
        }
    }

    /// Record a region whose addresses can't be read.
    pub(in crate::artifacts) fn gap(&mut self, region: UnreadRegion) {
        self.gaps.push(region);
    }

    /// Whether the text is the label of a link to the same address, which
    /// already counts once.
    fn labels_link(&self, address: &str, span: &Range<usize>) -> bool {
        self.links
            .get(&address.to_ascii_lowercase())
            .is_some_and(|links| {
                let next = links.partition_point(|link| link.start <= span.start);
                next > 0 && span.end <= links[next - 1].end
            })
    }

    fn push(&mut self, address: String, form: Form, context: Context, span: Range<usize>) {
        self.found.push(EmailAddress {
            id: String::new(),
            valid: valid(&address),
            address,
            form,
            context,
            span,
        });
    }

    /// Read the text of both views, after every link. `maybe_prose` lists regions
    /// that the code view read but that may be prose.
    pub(in crate::artifacts) fn finish(
        mut self,
        prose: &ProseView,
        code: &ProseView,
        maybe_prose: &[UnreadRegion],
    ) -> EmailAddressFacts {
        self.text(prose, Context::Prose);
        self.text(code, Context::Code);
        for region in code.unread() {
            self.gap(region.clone());
        }
        let mut unread = Vec::new();
        for region in maybe_prose {
            if self.found.iter().any(|found| {
                found.context == Context::Code
                    && region.span.start <= found.span.start
                    && found.span.end <= region.span.end
            }) {
                unread.push(region.clone());
            }
        }
        self.found
            .sort_by_key(|address| (address.span.start, address.span.end));
        for (index, address) in self.found.iter_mut().enumerate() {
            address.id = format!("address-{index}");
        }
        self.gaps.sort_by_key(|region| region.span.start);
        self.gaps.dedup();
        EmailAddressFacts {
            snapshot: Snapshot::new(self.source.as_bytes()),
            addresses: self.found,
            gaps: self.gaps,
            unread,
        }
    }
}

fn valid(address: &str) -> bool {
    email_address::EmailAddress::parse_with_options(
        address,
        email_address::Options {
            allow_display_text: false,
            ..email_address::Options::default()
        },
    )
    .is_ok()
}

/// The URL after `mailto:`, when `destination` has that scheme.
fn after_scheme(destination: &str) -> Option<&str> {
    let destination = destination.trim();
    let (scheme, rest) = destination.split_once(':')?;
    scheme.eq_ignore_ascii_case("mailto").then_some(rest)
}

/// Recipients of a `mailto:` URL (RFC 6068) in its path and its `to`, `cc`, and
/// `bcc` fields. Empty for any other URL.
fn recipients(destination: &str) -> Vec<String> {
    let Some(url) = after_scheme(destination) else {
        return Vec::new();
    };
    let url = url.split_once('#').map_or(url, |(url, _)| url);
    let (path, query) = url.split_once('?').unwrap_or((url, ""));
    let fields = query.split('&').filter_map(|field| {
        let (name, value) = field.split_once('=')?;
        ["to", "cc", "bcc"]
            .iter()
            .any(|known| decode(name).eq_ignore_ascii_case(known))
            .then_some(value)
    });
    std::iter::once(path)
        .chain(fields)
        .flat_map(|list| split(&decode(list)))
        .collect()
}

/// Split a decoded address list at the commas outside quoted local parts.
fn split(list: &str) -> Vec<String> {
    let mut addresses = vec![String::new()];
    let (mut quoted, mut escaped) = (false, false);
    for ch in list.chars() {
        if ch == ',' && !quoted {
            addresses.push(String::new());
            continue;
        }
        if ch == '"' && !escaped {
            quoted = !quoted;
        }
        escaped = ch == '\\' && !escaped;
        if let Some(address) = addresses.last_mut() {
            address.push(ch);
        }
    }
    addresses
        .iter()
        .map(|address| address.trim())
        .filter(|address| !address.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Decode percent escapes. A malformed list stays as written, so that its
/// addresses are invalid instead of missing.
fn decode(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&byte, after)) = rest.split_first() {
        rest = after;
        if byte != b'%' {
            bytes.push(byte);
            continue;
        }
        let escape = after
            .get(..2)
            .filter(|pair| pair.iter().all(u8::is_ascii_hexdigit))
            .and_then(|pair| std::str::from_utf8(pair).ok())
            .and_then(|pair| u8::from_str_radix(pair, 16).ok());
        let Some(escape) = escape else {
            return text.to_owned();
        };
        bytes.push(escape);
        rest = &after[2..];
    }
    String::from_utf8(bytes).unwrap_or_else(|_| text.to_owned())
}

/// A URL, a Git remote such as `git@github.com:owner/repository`, or an address.
/// The first two come first, so that the `@` in them isn't read as an address.
static BARE: LazyLock<Regex> = LazyLock::new(|| {
    let local = r"[A-Za-z0-9_][A-Za-z0-9_%+'-]*(?:\.[A-Za-z0-9_%+'-]+)*";
    let domain = r"(?:[A-Za-z0-9](?:[A-Za-z0-9-]*[A-Za-z0-9])?\.)+[A-Za-z][A-Za-z0-9-]*[A-Za-z0-9]";
    Regex::new(&format!(
        r#"[A-Za-z][A-Za-z0-9+.-]*://(?:\([^\s<>"()]*\)|[^\s<>"()\]\x{{3000}}-\x{{303F}}\x{{FF00}}-\x{{FFEF}}])+|{local}@{domain}:[^\s:]*/\S*|(?<address>{local}@{domain})"#
    ))
    .unwrap_or_else(|error| panic!("invalid built-in address pattern: {error}"))
});

/// An `@` written as a character reference.
static ENCODED_AT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)&(?:#0*64|#x0*40|commat);")
        .unwrap_or_else(|error| panic!("invalid built-in reference pattern: {error}"))
});

/// Whether JSX in this JavaScript spells an address so that only running it shows
/// the address: an encoded `@`, or a `mailto:` URL whose recipients aren't all
/// written out.
pub(in crate::artifacts) fn hides_address(script: &str) -> bool {
    ENCODED_AT.is_match(script)
        || script
            .to_ascii_lowercase()
            .match_indices("mailto:")
            .any(|(at, scheme)| {
                let after = &script[at + scheme.len()..];
                let end = after.find(['"', '\'', '`']).unwrap_or(after.len());
                let (url, rest) = after.split_at(end);
                let joined = rest
                    .get(1..)
                    .is_some_and(|rest| rest.trim_start().starts_with('+'));
                url.is_empty()
                    || joined
                    || url.contains("${")
                    || recipients(&format!("{scheme}{url}"))
                        .iter()
                        .any(|address| !url.contains(address.as_str()))
            })
}

/// Whether JSX in this JavaScript spells an address in any way.
pub(in crate::artifacts) fn holds_address(script: &str) -> bool {
    hides_address(script) || bare(script).next().is_some()
}

/// Bare addresses in decoded text.
fn bare(text: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    // Part of a longer name, such as `@user@example.social` or `josé@example.com`,
    // isn't an address. Scripts without letter case don't separate words with
    // spaces, so their letters can touch a whole address.
    let word = |ch: char| {
        ch.is_ascii_alphanumeric() || ch.is_lowercase() || ch.is_uppercase() || "@_".contains(ch)
    };
    BARE.captures_iter(text)
        .filter_map(|captures| captures.name("address"))
        .filter(move |found| {
            let before = text[..found.start()].trim_end_matches(['.', '&', '%', '+', '-']);
            !before.ends_with(word) && !text[found.end()..].starts_with(word)
        })
        // Only an encoded top-level domain has digits or hyphens.
        .filter(|found| {
            let (_, last) = found.as_str().rsplit_once('.').unwrap_or_default();
            last.bytes().all(|byte| byte.is_ascii_alphabetic())
                || last
                    .get(..4)
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case("xn--"))
        })
        .map(|found| found.range())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test fixtures")]
mod tests {
    use super::*;

    fn found(text: &str) -> Vec<&str> {
        bare(text).map(|range| &text[range]).collect()
    }

    #[test]
    fn bare_text_gives_whole_addresses() {
        for (text, expected) in [
            ("Write to a@example.com.", vec!["a@example.com"]),
            (
                "(first.last+tag@mail.example.co.uk), o'neil@example.com;",
                vec!["first.last+tag@mail.example.co.uk", "o'neil@example.com"],
            ),
            (
                "'a@example.com' mailto:b@example.com",
                vec!["a@example.com", "b@example.com"],
            ),
            ("a@xn--bcher-kva.xn--p1ai", vec!["a@xn--bcher-kva.xn--p1ai"]),
            ("请联系a@example.com谢谢", vec!["a@example.com"]),
            (
                "见https://example.com。联系a@example.com (https://example.com)b@example.com",
                vec!["a@example.com", "b@example.com"],
            ),
            (
                "- -a@example.com Ask:b@example.com x=c@example.com",
                vec!["a@example.com", "b@example.com", "c@example.com"],
            ),
        ] {
            assert_eq!(found(text), expected, "{text}");
        }
    }

    #[test]
    fn other_uses_of_an_at_sign_are_not_addresses() {
        for text in [
            "@user @user@example.social",
            "package@1.2.3 package@1.0.0-beta @scope/package@2.0.0-rc.1",
            "https://user:secret@example.com/path https://example.com/?to=a@example.com",
            "git clone git@github.com:owner/repository.git",
            "josé@example.com a@exämple.com a@localhost a@example.c",
            "name [at] example.com",
            "josé.garcia@example.com é-b@example.com foo&bar@example.com a..b@example.com",
            "https://example.com/,a@example.com https://example.com/b_(c)/a@example.com",
        ] {
            assert_eq!(found(text), Vec::<&str>::new(), "{text}");
        }
    }

    #[test]
    fn mailto_gives_each_recipient_decoded() {
        for (url, expected) in [
            (
                "MAILTO:a@example.com?subject=b@example.com",
                vec!["a@example.com"],
            ),
            (
                "mailto:a@example.com,b%2Bc@example.com?cc=d@example.com&BCC=e@example.com&to=f@example.com",
                vec![
                    "a@example.com",
                    "b+c@example.com",
                    "d@example.com",
                    "e@example.com",
                    "f@example.com",
                ],
            ),
            (
                "mailto:a@example.com%2C%20b@example.com",
                vec!["a@example.com", "b@example.com"],
            ),
            ("mailto:%22x,y%22@example.com", vec!["\"x,y\"@example.com"]),
            ("mailto:?subject=Hello", vec![]),
            ("mailto:support@", vec!["support@"]),
            ("mailto:a%ZZ@example.com", vec!["a%ZZ@example.com"]),
            ("https://example.com/a@example.com", vec![]),
            ("a@example.md", vec![]),
        ] {
            assert_eq!(recipients(url), expected, "{url}");
        }
        assert!(valid("\"x,y\"@example.com"));
        assert!(!valid("support@"));
    }
}
