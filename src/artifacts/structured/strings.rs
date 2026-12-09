//! Decode JSON escapes into individual source fragments; retain YAML and CSV envelopes.
use crate::artifacts::prose::{ProseBuilder, ProseView};
use std::ops::Range;

pub(super) fn prose(
    source: &str,
    text: &str,
    span: Range<usize>,
    json: bool,
    coarse: bool,
) -> Result<(ProseView, bool), String> {
    let mut builder = ProseBuilder::new(source);
    if text.is_empty() {
        return Ok((builder.finish(), false));
    }
    let raw = source
        .get(span.clone())
        .ok_or("invalid string source envelope")?;
    let mut push = |text: &str, span| {
        if coarse {
            builder.push_coarse(text, span)
        } else {
            builder.push(text, span)
        }
        .map_err(|e| e.to_string())
    };
    if !json {
        // YAML transformations and CSV row envelopes may not preserve positions.
        // Only a byte-identical scalar can safely use an exact mapping.
        push(text, span)?;
        return Ok((builder.finish(), raw != text));
    }
    let mut cursor = span.start + 1;
    let end = span.end - 1;
    while cursor < end {
        let start = cursor;
        if source.as_bytes()[cursor] == b'\\' {
            cursor += if source.as_bytes()[cursor + 1] == b'u' {
                6
            } else {
                2
            };
            if source.as_bytes()[start + 1] == b'u' {
                let code = u16::from_str_radix(&source[start + 2..cursor], 16)
                    .map_err(|e| e.to_string())?;
                if (0xd800..=0xdbff).contains(&code) {
                    cursor += 6;
                }
            }
            let escaped = format!("\"{}\"", &source[start..cursor]);
            let decoded: String = serde_json::from_str(&escaped).map_err(|e| e.to_string())?;
            push(&decoded, start..cursor)?;
        } else {
            while cursor < end && source.as_bytes()[cursor] != b'\\' {
                cursor += 1;
            }
            push(&source[start..cursor], start..cursor)?;
        }
    }
    let prose = builder.finish();
    if prose.text() != text {
        return Err("decoded string does not match source mapping".into());
    }
    Ok((prose, false))
}
