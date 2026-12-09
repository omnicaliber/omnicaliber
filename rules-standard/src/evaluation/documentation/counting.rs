use super::DocumentationPolicy;
use regex::Regex;
use std::{ops::Range, sync::LazyLock};

static NUMBER_UNIT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\p{N}+(?:[.,]\p{N}+)*(?:\s+(?:degrees Celsius|degrees Fahrenheit|kilograms|kilometers|millimeters|seconds|minutes|hours|ohms|kg|km|mm|cm|mA|kB|MB|GB|ms|s|m|°C|°F|a\.m\.|p\.m\.))").unwrap_or_else(|e| panic!("{e}"))
});
static IDENTIFIER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^No\.\s+\p{N}+(?:[\p{L}\p{N}-]*)").unwrap_or_else(|e| panic!("{e}"))
});
static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:\p{N}+(?:[.,]\p{N}+)+|(?:\p{L}\.){2,}|[\p{L}\p{N}◊][\p{L}\p{N}\p{M}_]*(?:['’/\-][\p{L}\p{N}\p{M}_]+)*)").unwrap_or_else(|e| panic!("{e}"))
});

pub(super) struct Sentence {
    pub range: Range<usize>,
    pub words: usize,
}

// Parentheses contribute one word to their parent and a separately checked sentence.
pub(super) fn sentences(text: &str, policy: &DocumentationPolicy) -> Vec<Sentence> {
    let mut result = Vec::new();
    scan(text, 0, policy, &mut result);
    result
}
fn scan(text: &str, base: usize, policy: &DocumentationPolicy, result: &mut Vec<Sentence>) {
    let mut start = 0;
    let mut offset = 0;
    let mut words = 0;
    while offset < text.len() {
        let rest = &text[offset..];
        let c = rest.chars().next().unwrap_or(' ');
        if let Some(length) = atom(rest, policy) {
            words += 1;
            offset += length;
            continue;
        }
        if let Some((_, length)) = quoted(rest) {
            words += 1;
            offset += length;
            continue;
        }
        if c == '('
            && let Some(end) = matching_parenthesis(rest)
        {
            let inside = rest[1..end].trim();
            if !parenthetical_identifier(inside, policy) {
                scan(&rest[1..end], base + offset + 1, policy, result);
            }
            words += 1;
            offset += end + 1;
            continue;
        }
        if let Some(token) = NUMBER_UNIT
            .find(rest)
            .filter(|m| {
                rest[m.end()..]
                    .chars()
                    .next()
                    .is_none_or(|c| !c.is_alphanumeric())
            })
            .or_else(|| IDENTIFIER.find(rest))
            .or_else(|| TOKEN.find(rest))
        {
            words += 1;
            offset += token.end();
            continue;
        }
        offset += c.len_utf8();
        if (matches!(c, '.' | '!' | '?') || (c == ':' && text[offset..].trim().is_empty()))
            && words > 0
        {
            result.push(Sentence {
                range: base + start..base + offset,
                words,
            });
            start = offset;
            words = 0;
        }
    }
    if words > 0 {
        result.push(Sentence {
            range: base + start..base + offset,
            words,
        });
    }
}
fn matching_parenthesis(text: &str) -> Option<usize> {
    let mut depth = 0;
    for (i, c) in text.char_indices() {
        if c == '(' {
            depth += 1;
        }
        if c == ')' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}
pub(super) fn quoted(text: &str) -> Option<(&str, usize)> {
    let first = text.chars().next()?;
    let closing = match first {
        '"' => '"',
        '“' => '”',
        _ => return None,
    };
    let start = first.len_utf8();
    let end = text[start..].find(closing)? + start;
    Some((&text[start..end], end + closing.len_utf8()))
}
fn atom(text: &str, policy: &DocumentationPolicy) -> Option<usize> {
    policy
        .atoms
        .keys()
        .filter(|atom| {
            text.starts_with(atom.as_str())
                && text[atom.len()..]
                    .chars()
                    .next()
                    .is_none_or(|c| !c.is_alphanumeric())
        })
        .map(String::len)
        .max()
}
pub(super) fn words(text: &str) -> impl Iterator<Item = (Range<usize>, &str)> {
    static WORD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"[\p{L}\p{N}][\p{L}\p{N}\p{M}]*(?:['’\-][\p{L}\p{N}\p{M}]+)*")
            .unwrap_or_else(|e| panic!("{e}"))
    });
    WORD.find_iter(text).map(|m| (m.range(), m.as_str()))
}

fn parenthetical_identifier(text: &str, policy: &DocumentationPolicy) -> bool {
    if text.is_empty() {
        return true;
    }
    let token = TOKEN.find(text).is_some_and(|m| m.end() == text.len());
    (token
        && (text.chars().any(char::is_numeric)
            || text.chars().count() == 1
            || text
                .chars()
                .filter(|c| c.is_alphabetic())
                .all(char::is_uppercase)
            || text.ends_with('.')))
        || IDENTIFIER.find(text).is_some_and(|m| m.end() == text.len())
        || NUMBER_UNIT
            .find(text)
            .is_some_and(|m| m.end() == text.len())
        || atom(text, policy) == Some(text.len())
}
