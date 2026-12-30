//! Email addresses in Markdown and MDX.
use std::{collections::HashSet, ops::Range, sync::LazyLock};

use omnicaliber_syntax::{Embedded, holds_jsx};
use regex::Regex;

use super::{Document, Href, Jsx, LinkKind, Node, NodeKind, prose};
use crate::artifacts::{
    email_addresses::{
        Collector, Context, EmailAddressArtifact, EmailAddressFacts, Link, Target, hides_address,
        holds_address,
    },
    html::{
        code_tag,
        fragment::{self, Select},
    },
    prose::{ProseBuilder, UnreadRegion},
};

impl EmailAddressArtifact for Document<'_> {
    fn email_addresses(&self) -> EmailAddressFacts {
        let mut addresses = Collector::new(self.source());
        let mut links = Vec::new();
        let mut html_links = Vec::new();
        let mut code = ProseBuilder::new(self.source());
        // The context that each node gives its children, or `None` when hidden.
        let mut contexts: Vec<Option<Context>> = Vec::with_capacity(self.nodes().len());
        for (id, node) in self.nodes().iter().enumerate() {
            let outside = node
                .parent()
                .map_or(Some(Context::Prose), |parent| contexts[parent]);
            let context = outside.and_then(|outside| inside(node.kind(), outside));
            contexts.push(context);
            let Some(context) = context else {
                continue;
            };
            match node.kind() {
                NodeKind::Link(link) => links.push(Link {
                    target: if link.kind == LinkKind::Email {
                        Target::Address(link.destination.to_string())
                    } else {
                        Target::Url(link.destination.to_string())
                    },
                    context,
                    span: node.span(),
                    envelope: node.span(),
                }),
                NodeKind::JsxBlock(element) | NodeKind::InlineJsx(element) => {
                    jsx(node, element, context, &mut links, &mut addresses);
                }
                NodeKind::HtmlBlock => {
                    code.insert_block_break();
                    let mut hrefs = Vec::new();
                    if let Err(error) = prose::html(self, id, Select::Code(&mut hrefs), &mut code) {
                        code.unread(node.span(), error.to_string());
                    }
                    code.insert_block_break();
                    html_links.extend(hrefs);
                }
                NodeKind::InlineHtml(tag) => {
                    let mut hrefs = Vec::new();
                    // One tag holds no text, so only its `href` matters.
                    let mut text = ProseBuilder::new(self.source());
                    let start = node.span().start;
                    let exact = self.source_text(node.span()) == Some(tag.as_ref());
                    // A tag that continues on a quoted line is spelled differently.
                    let locate = |range: Range<usize>| {
                        if exact {
                            start + range.start..start + range.end
                        } else {
                            node.span()
                        }
                    };
                    if let Err(error) =
                        fragment::extract(tag, locate, Select::Code(&mut hrefs), &mut text)
                    {
                        code.unread(node.span(), error.to_string());
                    }
                    html_links.extend(hrefs);
                }
                NodeKind::Code(text)
                | NodeKind::Esm(text)
                | NodeKind::ExpressionBlock(text)
                | NodeKind::InlineExpression(text) => {
                    let embedded = match node.kind() {
                        NodeKind::Esm(_) => Some(Embedded::Module),
                        NodeKind::Code(_) => None,
                        _ => Some(Embedded::Expression),
                    };
                    if embedded.is_some_and(|kind| hides_address(text) && holds_jsx(text, kind)) {
                        addresses.gap(UnreadRegion {
                            span: node.span(),
                            reason: "this JavaScript holds an address that only running it shows"
                                .into(),
                        });
                    }
                    code.insert_block_break();
                    self.push_code(node, text, &mut code);
                    code.insert_block_break();
                }
                NodeKind::Text(text) if context == Context::Code => {
                    self.push_code(node, text, &mut code);
                }
                NodeKind::Text(_)
                | NodeKind::Html(_)
                | NodeKind::Emphasis
                | NodeKind::Strong
                | NodeKind::FootnoteReference(_) => {}
                _ => code.insert_block_break(),
            }
        }
        links.extend(self.html_links(html_links));
        addresses.links(links);
        let prose = self.prose();
        let maybe_prose = self.outside_props(prose.unread());
        addresses.finish(&prose, &code.finish(), &maybe_prose)
    }
}

/// The context of a node and its children, or `None` when a reader can't see it.
fn inside(kind: &NodeKind<'_>, outside: Context) -> Option<Context> {
    match kind {
        NodeKind::CodeBlock(_) => Some(Context::Code),
        NodeKind::JsxBlock(element) | NodeKind::InlineJsx(element) => {
            if element.hidden && element.name.starts_with(|ch: char| ch.is_ascii_lowercase()) {
                None
            } else if code_tag(&element.name) {
                Some(Context::Code)
            } else {
                (!kind.excludes_text()).then_some(outside)
            }
        }
        _ => Some(outside),
    }
}

/// Record an MDX element's link, and the attributes that hide an address.
fn jsx(
    node: &Node<'_>,
    element: &Jsx<'_>,
    context: Context,
    links: &mut Vec<Link>,
    addresses: &mut Collector<'_>,
) {
    let url = match &element.href {
        Some(Href::Text(url)) => Some(url.as_ref()),
        Some(Href::Expression(script)) => {
            let url = literal(script);
            if url.is_none() && mentions_mailto(script) {
                addresses.gap(UnreadRegion {
                    span: node.span(),
                    reason: format!(
                        "the `href` of `<{}>` makes a `mailto:` link in JavaScript, but only \
                         running it shows the address",
                        element.name
                    ),
                });
            }
            url
        }
        None => None,
    };
    links.extend(url.map(|url| Link {
        target: Target::Url(url.to_owned()),
        context,
        span: node.span(),
        envelope: node.span(),
    }));
    if element.scripts.iter().any(|script| holds_address(script)) {
        addresses.gap(UnreadRegion {
            span: node.span(),
            reason: format!(
                "a prop of `<{}>` holds an address inside JSX, but only running its \
                 JavaScript shows what a reader sees",
                element.name
            ),
        });
    }
}

/// The text of an expression that is only a string, such as `{"mailto:a@example.com"}`.
/// Escapes and template placeholders need JavaScript.
fn literal(script: &str) -> Option<&str> {
    let script = script.trim();
    let quote = script.chars().next().filter(|ch| "\"'`".contains(*ch))?;
    script
        .strip_prefix(quote)?
        .strip_suffix(quote)
        .filter(|text| !text.contains([quote, '\\']) && !text.contains("${"))
}

fn mentions_mailto(script: &str) -> bool {
    script.to_ascii_lowercase().contains("mailto:")
}

/// The end of an HTML link.
static LINK_END: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)</a[\s>]")
        .unwrap_or_else(|error| panic!("invalid built-in tag pattern: {error}"))
});

impl Document<'_> {
    /// The regions that the code view read. Props aren't in it, so [`jsx`] decides
    /// about them.
    fn outside_props(&self, regions: &[UnreadRegion]) -> Vec<UnreadRegion> {
        let elements: HashSet<_> = self
            .nodes()
            .iter()
            .filter(|node| matches!(node.kind(), NodeKind::JsxBlock(_) | NodeKind::InlineJsx(_)))
            .map(|node| (node.span().start, node.span().end))
            .collect();
        regions
            .iter()
            .filter(|region| !elements.contains(&(region.span.start, region.span.end)))
            .cloned()
            .collect()
    }

    /// Append code with the exact place of each word. Containers, such as a list,
    /// can change the whitespace between words, and an address has none.
    fn push_code(&self, node: &Node<'_>, text: &str, code: &mut ProseBuilder<'_>) {
        let span = node.span();
        let raw = &self.source()[span.clone()];
        let push = |code: &mut ProseBuilder<'_>, text: &str, span: Range<usize>| {
            if let Err(error) = code.push(text, span) {
                code.unread(node.span(), error.to_string());
            }
        };
        if raw == text && !raw.is_empty() {
            return push(code, text, span);
        }
        // MDX gives a fenced block's text the span of the whole block. Skip the
        // opening fence, whose language can repeat a word of the code.
        let fenced = matches!(node.kind(), NodeKind::Text(_))
            && (raw.starts_with("```") || raw.starts_with("~~~"));
        let mut next = if fenced {
            raw.find('\n').map_or(raw.len(), |end| end + 1)
        } else {
            0
        };
        for piece in text.split_inclusive(char::is_whitespace) {
            let word = piece.trim_end();
            if !word.is_empty() {
                let place = raw[next..]
                    .find(word)
                    .map(|at| next + at..next + at + word.len());
                next = place.as_ref().map_or(next, |place| place.end);
                push(
                    code,
                    word,
                    place.map_or(span.clone(), |place| {
                        span.start + place.start..span.start + place.end
                    }),
                );
            }
            if word.len() < piece.len() {
                code.insert_separator();
            }
        }
    }

    /// Raw HTML has no tree here, so a link ends at the next closing tag.
    fn html_links(&self, hrefs: Vec<fragment::Href>) -> Vec<Link> {
        if hrefs.is_empty() {
            return Vec::new();
        }
        let ends: Vec<_> = LINK_END
            .find_iter(self.source())
            .map(|end| end.start())
            .collect();
        hrefs
            .into_iter()
            .map(|href| {
                let end = ends.partition_point(|end| *end < href.span.end);
                let end = ends.get(end).filter(|_| href.label).copied();
                Link {
                    target: Target::Url(href.value),
                    context: if href.code {
                        Context::Code
                    } else {
                        Context::Prose
                    },
                    envelope: href.span.start..end.unwrap_or(href.span.end),
                    span: href.span,
                }
            })
            .collect()
    }
}
