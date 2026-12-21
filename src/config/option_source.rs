//! Locate an option in the exact file that supplied it. Tokenize only on failure.
use std::path::PathBuf;

use json_five::tokenize::{TokType, tokenize_rt_str};
use serde_json::Value;
use unicode_width::UnicodeWidthStr;

use crate::{artifacts::text::SourceIndex, reporting::escape_line};

#[derive(Debug)]
pub(super) struct Source {
    pub(super) path: PathBuf,
    pub(super) text: String,
}

impl Source {
    pub(super) fn diagnostic(
        &self,
        index: Option<usize>,
        id: &str,
        options: &Value,
        pointer: &str,
        message: &str,
    ) -> Option<String> {
        let json5 = self.path.extension().is_some_and(|ext| ext == "json5");
        // Strict JSON allows literal line and paragraph separators inside strings.
        // Substitute an equal-width UTF-8 character only for token boundaries.
        let token_input;
        let separators = ['\u{2028}', '\u{2029}'];
        let input = if !json5 && self.text.contains(separators) {
            token_input = self.text.replace(separators, "\u{fffd}");
            &token_input
        } else {
            &self.text
        };
        // Filter here because the tokenizer skips consecutive comments recursively.
        let mut tokens = tokenize_rt_str(input).ok()?.tok_spans;
        tokens.retain(|(_, kind, _)| {
            !matches!(
                kind,
                TokType::Whitespace | TokType::LineComment | TokType::BlockComment
            )
        });
        let mut node = Node {
            text: &self.text,
            tokens: &tokens,
        };
        if let Some(index) = index {
            node = node.child("overrides")?.child(&index.to_string())?;
        }
        let rule = node.child("rules")?.child(id)?;
        // A caller can change settings between reading and compiling the file.
        let raw = self.text.get(rule.span()?)?;
        let entry: Value = if json5 {
            json5::from_str(raw).ok()?
        } else {
            serde_json::from_str(raw).ok()?
        };
        let supplied = entry
            .get("options")
            .filter(|value| index.is_none() || !value.is_null());
        node = match supplied {
            None if options == &super::empty_options() && pointer.is_empty() => rule,
            Some(value) if value == options => rule.child("options")?,
            _ => return None,
        };
        for token in pointer.split('/').skip(1) {
            node = node.child(&token.replace("~1", "/").replace("~0", "~"))?;
        }
        let location = SourceIndex::default().location(&self.text, node.span()?)?;
        let indent = " ".repeat(escape_line(location.prefix).width());
        let marked = location.source_text.split(['\r', '\n']).next()?;
        let underline = "^".repeat(escape_line(marked).width().max(1));
        Some(format!(
            "{}:{}:{}: {message}\n{}\n{indent}{underline}",
            self.path.display(),
            location.position.line,
            location.position.column,
            escape_line(location.context)
        ))
    }
}

type Token = (usize, TokType, usize);

struct Node<'a> {
    text: &'a str,
    tokens: &'a [Token],
}

impl Node<'_> {
    fn span(&self) -> Option<std::ops::Range<usize>> {
        Some(self.tokens.first()?.0..self.tokens.last()?.2)
    }

    // Skip balanced siblings without recursing into their contents. Check every
    // sibling key because two different spellings can decode to the same key.
    fn child(&self, name: &str) -> Option<Self> {
        use TokType::{Colon, Comma, LeftBrace, LeftBracket, RightBrace, RightBracket};
        let (first, mut rest) = self.tokens.split_first()?;
        let object = match first.1 {
            LeftBrace => true,
            LeftBracket => false,
            _ => return None,
        };
        let mut found = None;
        let mut index = 0;
        while !matches!(rest.first()?.1, RightBrace | RightBracket) {
            let matches = if object {
                let (key, tail) = rest.split_first()?;
                let raw = self.text.get(key.0..key.2)?;
                let (colon, tail) = tail.split_first()?;
                if colon.1 != Colon {
                    return None;
                }
                rest = tail;
                let decoded: String = if raw.starts_with(['"', '\'']) {
                    json5::from_str(raw)
                        .or_else(|_| serde_json::from_str(raw))
                        .ok()?
                } else {
                    json5::from_str(&format!("\"{raw}\"")).ok()?
                };
                decoded == name
            } else {
                name.parse::<usize>().ok()? == index
            };
            let (tokens, tail) = split_value(rest)?;
            if matches {
                if found.is_some() {
                    return None;
                }
                found = Some(Self {
                    text: self.text,
                    tokens,
                });
            }
            rest = match tail.first()?.1 {
                Comma => &tail[1..],
                RightBrace | RightBracket => tail,
                _ => return None,
            };
            index += 1;
        }
        found
    }
}

// The tokenizer separates a numeric sign from its magnitude.
fn split_value(tokens: &[Token]) -> Option<(&[Token], &[Token])> {
    use TokType::{LeftBrace, LeftBracket, Minus, Plus, RightBrace, RightBracket};
    let mut depth = 0_usize;
    for (index, (_, kind, _)) in tokens.iter().enumerate() {
        match kind {
            LeftBrace | LeftBracket => depth += 1,
            RightBrace | RightBracket => depth = depth.checked_sub(1)?,
            Minus | Plus => continue,
            _ => {}
        }
        if depth == 0 {
            return Some(tokens.split_at(index + 1));
        }
    }
    None
}
