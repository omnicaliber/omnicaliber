//! Read-only HTML structure with decoded values and original source envelopes.
use std::ops::Range;

use swc_html_ast::{Child, Namespace};

use crate::artifacts::text::{SourceComment, TextField};

/// Read-only access to a recovered HTML tree. Template contents are excluded.
#[derive(Clone, Copy)]
pub struct Structure<'a> {
    pub(super) children: &'a [Child],
    pub(super) source: &'a str,
}

/// An element in a recovered tree, tied to its immutable source snapshot.
#[derive(Clone, Copy)]
pub struct Element<'a> {
    node: &'a swc_html_ast::Element,
    parent: Option<&'a swc_html_ast::Element>,
    hidden: bool,
    code: bool,
    source: &'a str,
}

fn span(source: &str, value: swc_common::Span) -> Option<Range<usize>> {
    let range = value.lo.0 as usize..value.hi.0 as usize;
    (!range.is_empty() && source.get(range.clone()).is_some()).then_some(range)
}

impl<'a> Structure<'a> {
    /// Elements in recovered tree order, excluding template contents.
    /// Source order may differ after parser recovery.
    pub fn elements(self) -> impl Iterator<Item = Element<'a>> {
        let mut elements = Vec::new();
        collect(
            self.children,
            None,
            (false, false),
            self.source,
            &mut elements,
        );
        elements.into_iter()
    }

    /// Parsed structural suppression comments, including head comments.
    /// Excludes the same code/hidden subtrees as prose, except for `head`.
    #[must_use]
    pub fn comments(self) -> Vec<SourceComment> {
        let mut comments = Vec::new();
        collect_comments(self.children, &mut comments);
        comments.sort_by_key(|comment| comment.start);
        comments
    }
}

fn collect<'a>(
    children: &'a [Child],
    parent: Option<&'a swc_html_ast::Element>,
    (hidden, code): (bool, bool),
    source: &'a str,
    output: &mut Vec<Element<'a>>,
) {
    for child in children {
        if let Child::Element(node) = child {
            let hidden = hidden || node.attributes.iter().any(|attr| attr.name == "hidden");
            let code = code || super::code_tag(&node.tag_name);
            output.push(Element {
                node,
                parent,
                hidden,
                code,
                source,
            });
            if node.tag_name != "template" {
                collect(&node.children, Some(node), (hidden, code), source, output);
            }
        }
    }
}

fn collect_comments(children: &[Child], output: &mut Vec<SourceComment>) {
    for child in children {
        match child {
            Child::Comment(comment) => output.push(SourceComment {
                start: comment.span.lo.0 as usize,
                text: comment.data.to_string(),
            }),
            Child::Element(node)
                if (node.tag_name == "head"
                    && !node
                        .attributes
                        .iter()
                        .any(|attribute| attribute.name == "hidden"))
                    || !super::excluded(node) =>
            {
                collect_comments(&node.children, output);
            }
            _ => {}
        }
    }
}

impl Element<'_> {
    /// Whether this is the named HTML element, excluding SVG and `MathML` namesakes.
    #[must_use]
    pub fn is_html(self, name: &str) -> bool {
        self.node.namespace == Namespace::HTML && self.node.tag_name.eq_ignore_ascii_case(name)
    }

    /// Whether the immediate parent is the named HTML element.
    #[must_use]
    pub fn parent_is_html(self, name: &str) -> bool {
        self.parent.is_some_and(|parent| {
            parent.namespace == Namespace::HTML && parent.tag_name.eq_ignore_ascii_case(name)
        })
    }

    /// Whether this element or an ancestor has the HTML `hidden` attribute.
    #[must_use]
    pub fn hidden(self) -> bool {
        self.hidden
    }

    /// Whether this element or an ancestor shows code, such as `pre`.
    #[must_use]
    pub fn in_code(self) -> bool {
        self.code
    }

    /// Original element envelope; inferred elements have no source span.
    #[must_use]
    pub fn span(self) -> Option<Range<usize>> {
        span(self.source, self.node.span)
    }

    /// A decoded, unnamespaced attribute with its complete attribute envelope.
    /// Missing attributes return `None`; valueless attributes have empty text.
    #[must_use]
    pub fn attribute(self, name: &str) -> Option<TextField> {
        self.node
            .attributes
            .iter()
            .find(|attribute| {
                attribute.namespace.is_none() && attribute.name.eq_ignore_ascii_case(name)
            })
            .map(|attribute| TextField {
                text: attribute
                    .value
                    .as_ref()
                    .map_or_else(String::new, ToString::to_string),
                span: span(self.source, attribute.span),
            })
    }

    /// Decoded descendant text, excluding template contents, with its source envelope.
    /// No whitespace normalization, visibility filtering, or accessible-name inference.
    #[must_use]
    pub fn text(self) -> TextField {
        let mut result = TextField {
            text: String::new(),
            span: None,
        };
        collect_text(&self.node.children, self.source, &mut result);
        result
    }
}

fn collect_text(children: &[Child], source: &str, result: &mut TextField) {
    for child in children {
        match child {
            Child::Text(text) => {
                result.text.push_str(&text.data);
                if let Some(span) = span(source, text.span) {
                    result.span = Some(result.span.as_ref().map_or(span.clone(), |previous| {
                        previous.start.min(span.start)..previous.end.max(span.end)
                    }));
                }
            }
            Child::Element(node) if node.tag_name != "template" => {
                collect_text(&node.children, source, result);
            }
            _ => {}
        }
    }
}
