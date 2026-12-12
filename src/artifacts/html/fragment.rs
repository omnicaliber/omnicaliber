//! Prose from HTML that another format embeds, such as a Markdown HTML block.
//!
//! An embedded block is often only part of an element, so this reads tokens
//! instead of building a tree. That also keeps it linear, with no recursion on
//! nested tags. Eligible text follows the same element lists as HTML files.
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use swc_common::{BytePos, input::StringInput};
use swc_html_ast::{Token, TokenAndSpan};
use swc_html_parser::{
    lexer::{Lexer, State},
    parser::input::ParserInput,
};

use super::{Capture, block, excluded_tag, inline};
use crate::artifacts::prose::{ProseBuilder, ProseError};

/// Append the eligible text of `html` to `prose`. `locate` maps a range of
/// `html` to the range of the original source that spells it.
///
/// # Errors
/// Rejects input too large for the tokenizer and invalid source ranges.
pub(in crate::artifacts) fn extract(
    html: &str,
    locate: impl Fn(Range<usize>) -> Range<usize>,
    prose: &mut ProseBuilder<'_>,
) -> Result<(), ProseError> {
    let end = u32::try_from(html.len()).map_err(|_| ProseError("HTML is too large".into()))?;
    let mut characters = Vec::new();
    let mut tokens = Capture {
        source: html,
        lexer: Lexer::new(StringInput::new(html, BytePos(0), BytePos(end))),
        characters: &mut characters,
    };
    let mut run = Run::default();
    let mut open = Open::default();
    // The depth of the open element whose text is excluded.
    let mut skipped: Option<usize> = None;
    while let Some(TokenAndSpan { token, .. }) = tokens.next() {
        match token {
            Token::Character { .. } => {
                let Some(character) = tokens.characters.pop() else {
                    continue;
                };
                if skipped.is_none() {
                    let literal = html.get(character.span.clone())
                        == Some(character.value.encode_utf8(&mut [0; 4]));
                    run.push(
                        character.value,
                        locate(character.span.clone()),
                        literal,
                        prose,
                    )?;
                }
                // `Capture` reads the previous span for two-character entities.
                tokens.characters.clear();
                tokens.characters.push(character);
            }
            Token::StartTag {
                tag_name,
                attributes,
                is_self_closing,
                ..
            } => {
                if let Some(state) = raw_text(&tag_name) {
                    tokens.set_last_start_tag_name(&tag_name);
                    tokens.set_input_state(state);
                }
                open.close_implied(&tag_name);
                if skipped.is_some_and(|depth| open.depth() <= depth) {
                    skipped = None;
                }
                let depth = open.depth();
                let empty = void(&tag_name) || (is_self_closing && open.foreign(&tag_name));
                if !empty {
                    open.push(&tag_name);
                }
                if skipped.is_some() {
                    continue;
                }
                run.flush(prose)?;
                boundary(&tag_name, prose);
                let hidden = attributes
                    .iter()
                    .any(|attribute| attribute.name == "hidden");
                if !empty && (hidden || excluded_tag(&tag_name)) {
                    prose.separator();
                    skipped = Some(depth);
                }
            }
            Token::EndTag { tag_name, .. } => {
                open.close(&tag_name);
                if skipped.is_some_and(|depth| open.depth() > depth) {
                    continue;
                }
                skipped = None;
                run.flush(prose)?;
                boundary(&tag_name, prose);
            }
            Token::Comment { .. } | Token::Doctype { .. } | Token::Eof => {}
        }
    }
    run.flush(prose)
}

/// The open elements, with the positions of each name for constant-time lookup.
#[derive(Default)]
struct Open {
    names: Vec<Rc<str>>,
    positions: HashMap<Rc<str>, Vec<usize>>,
}

impl Open {
    fn depth(&self) -> usize {
        self.names.len()
    }

    fn push(&mut self, name: &str) {
        let name: Rc<str> = name.into();
        self.positions
            .entry(name.clone())
            .or_default()
            .push(self.names.len());
        self.names.push(name);
    }

    fn last(&self, name: &str) -> Option<usize> {
        self.positions.get(name)?.last().copied()
    }

    /// Whether a start tag here belongs to an `<svg>` or `<math>`, where `/>` closes it.
    fn foreign(&self, name: &str) -> bool {
        ["svg", "math"]
            .iter()
            .any(|root| *root == name || self.last(root).is_some())
    }

    /// Close the nearest element with this name and everything inside it.
    fn close(&mut self, name: &str) {
        if let Some(position) = self.last(name) {
            self.truncate(position);
        }
    }

    /// Close the elements that HTML ends at this start tag, such as an `<li>` at
    /// the next one.
    fn close_implied(&mut self, name: &str) {
        if closes_paragraph(name) {
            self.close("p");
        }
        let (siblings, within): (&[&str], &[&str]) = match name {
            "li" => (&["li"], &["ul", "ol", "menu"]),
            "dt" | "dd" => (&["dt", "dd"], &["dl"]),
            "option" => (&["option"], &["select", "datalist", "optgroup"]),
            "optgroup" => (&["optgroup", "option"], &["select"]),
            "rt" | "rp" => (&["rt", "rp"], &["ruby"]),
            "a" => (&["a"], &["table"]),
            "button" => (&["button"], &["table"]),
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => (
                &["h1", "h2", "h3", "h4", "h5", "h6"],
                &["div", "section", "article", "details", "table", "ul", "ol"],
            ),
            "td" | "th" => (&["td", "th", "caption"], &["table"]),
            "tr" => (&["tr", "td", "th", "caption"], &["table"]),
            "tbody" | "thead" | "tfoot" | "col" | "colgroup" => (
                &["tbody", "thead", "tfoot", "tr", "td", "th", "caption"],
                &["table"],
            ),
            "body" => (&["head"], &[]),
            _ => return,
        };
        let container = within.iter().filter_map(|name| self.last(name)).max();
        let sibling = siblings
            .iter()
            .filter_map(|name| self.last(name))
            .filter(|position| Some(*position) > container)
            .min();
        if let Some(position) = sibling {
            self.truncate(position);
        }
    }

    fn truncate(&mut self, depth: usize) {
        for name in self.names.drain(depth..) {
            if let Some(positions) = self.positions.get_mut(&name) {
                positions.pop();
            }
        }
    }
}

/// Start tags that end an open `<p>`.
fn closes_paragraph(name: &str) -> bool {
    matches!(name, "center" | "dir" | "hgroup" | "menu" | "search")
        || (block(name) && !matches!(name, "body" | "caption" | "legend" | "td" | "th" | "tr"))
}

fn boundary(name: &str, prose: &mut ProseBuilder<'_>) {
    if block(name) {
        prose.block_break();
    } else if !inline(name) {
        prose.separator();
    }
}

/// Literal characters that are adjacent in the source, kept as one fragment.
#[derive(Default)]
struct Run {
    text: String,
    span: Range<usize>,
}

impl Run {
    fn push(
        &mut self,
        value: char,
        span: Range<usize>,
        literal: bool,
        prose: &mut ProseBuilder<'_>,
    ) -> Result<(), ProseError> {
        // Like a Markdown soft break, a line ending separates words and the
        // next line's indentation adds nothing.
        if matches!(value, '\n' | '\r') || span.is_empty() {
            self.flush(prose)?;
            prose.separator();
            return Ok(());
        }
        if literal && matches!(value, ' ' | '\t') && self.text.is_empty() && prose.at_separator() {
            return Ok(());
        }
        if !literal || self.text.is_empty() || self.span.end != span.start {
            self.flush(prose)?;
            self.span.start = span.start;
        }
        self.text.push(value);
        self.span.end = span.end;
        if literal { Ok(()) } else { self.flush(prose) }
    }

    fn flush(&mut self, prose: &mut ProseBuilder<'_>) -> Result<(), ProseError> {
        if self.text.is_empty() {
            return Ok(());
        }
        prose.push(&self.text, self.span.clone())?;
        self.text.clear();
        Ok(())
    }
}

/// The tokenizer state for an element whose content is not markup. The tree
/// builder sets this for HTML files.
fn raw_text(name: &str) -> Option<State> {
    match name {
        "title" | "textarea" => Some(State::Rcdata),
        "style" | "xmp" | "iframe" | "noembed" | "noframes" | "noscript" => Some(State::Rawtext),
        "script" => Some(State::ScriptData),
        "plaintext" => Some(State::PlainText),
        _ => None,
    }
}

fn void(name: &str) -> bool {
    matches!(
        name,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "source"
            | "track"
            | "wbr"
    )
}
