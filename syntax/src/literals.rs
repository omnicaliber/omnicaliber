//! Typed literal values, decoded with each language's own literal rules.
//!
//! Values compare by meaning rather than spelling: `10_000_000` equals
//! `10000000`, `'a'` equals `"a"`, and `1000` differs from `"1000"`.

/// A declared value, or the reason it cannot be evaluated without running code.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Value {
    /// Decoded string contents.
    String(String),
    /// An exact decimal in canonical form: an optional `-`, no leading zeros,
    /// no exponent, and no trailing fractional zeros, such as `10000000`,
    /// `0.5`, or `-3`. Integer and floating-point spellings of one number are
    /// equal.
    Number(String),
    /// A boolean.
    Boolean(bool),
    /// An explicit null, such as JSON `null` or Python `None`.
    Null,
    /// Not a literal this extractor evaluates, such as an expression, a
    /// reference to another name, or a collection.
    NotEvaluable(String),
}

impl Value {
    pub(crate) fn not_evaluable(reason: impl Into<String>) -> Self {
        Self::NotEvaluable(reason.into())
    }

    fn number(canonical: Option<String>) -> Self {
        canonical.map_or_else(
            || Self::not_evaluable("number outside the supported range"),
            Self::Number,
        )
    }

    /// Negate a number; other values become not evaluable.
    pub(crate) fn negate(self) -> Self {
        match self {
            Self::Number(value) if value == "0" => Self::Number(value),
            Self::Number(value) => Self::Number(match value.strip_prefix('-') {
                Some(positive) => positive.to_owned(),
                None => format!("-{value}"),
            }),
            Self::NotEvaluable(reason) => Self::NotEvaluable(reason),
            _ => Self::not_evaluable("expression"),
        }
    }
}

/// Decimal exponents beyond this magnitude are not expanded.
const MAX_SCALE: i64 = 1024;

/// Canonicalize a decimal spelling: `[+-]? digits? (. digits?)? ([eE] [+-]? digits)?`,
/// with separators already removed.
///
/// Returns `None` for malformed spellings and for exponents too large to expand.
#[must_use]
pub fn canonical_decimal(spelling: &str) -> Option<String> {
    let (negative, rest) = match spelling.as_bytes().first() {
        Some(b'-') => (true, &spelling[1..]),
        Some(b'+') => (false, &spelling[1..]),
        _ => (false, spelling),
    };
    let (mantissa, exponent) = match rest.find(['e', 'E']) {
        Some(index) => (&rest[..index], Some(&rest[index + 1..])),
        None => (rest, None),
    };
    let exponent = match exponent {
        Some(exponent) => {
            let digits = exponent.trim_start_matches(['+', '-']);
            if digits.is_empty()
                || exponent.len() - digits.len() > 1
                || !digits.bytes().all(|byte| byte.is_ascii_digit())
            {
                return None;
            }
            let magnitude: i64 = digits.trim_start_matches('0').parse().unwrap_or(0);
            if digits.trim_start_matches('0').len() > 6 {
                return None;
            }
            if exponent.starts_with('-') {
                -magnitude
            } else {
                magnitude
            }
        }
        None => 0,
    };
    let (integer, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    if (integer.is_empty() && fraction.is_empty())
        || !integer
            .bytes()
            .chain(fraction.bytes())
            .all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let digits = format!("{integer}{fraction}");
    let leading = digits.bytes().take_while(|byte| *byte == b'0').count();
    let digits = digits[leading..].trim_end_matches('0');
    if digits.is_empty() {
        return Some("0".into());
    }
    let point = i64::try_from(integer.len()).ok()? + exponent - i64::try_from(leading).ok()?;
    if !(-MAX_SCALE..=MAX_SCALE).contains(&point) {
        return None;
    }
    let length = i64::try_from(digits.len()).ok()?;
    let magnitude = if point <= 0 {
        format!("0.{}{digits}", "0".repeat(usize::try_from(-point).ok()?))
    } else if point >= length {
        format!(
            "{digits}{}",
            "0".repeat(usize::try_from(point - length).ok()?)
        )
    } else {
        let split = usize::try_from(point).ok()?;
        format!("{}.{}", &digits[..split], &digits[split..])
    };
    Some(if negative {
        format!("-{magnitude}")
    } else {
        magnitude
    })
}

fn radix_integer(digits: &str, radix: u32) -> Option<String> {
    if digits.is_empty() {
        return None;
    }
    u128::from_str_radix(digits, radix)
        .ok()
        .map(|value| value.to_string())
}

/// A `0x`, `0o`, or `0b` integer, or `None` when `lower` has no radix prefix.
fn prefixed_integer(lower: &str) -> Option<Value> {
    [("0x", 16), ("0o", 8), ("0b", 2)]
        .into_iter()
        .find_map(|(prefix, radix)| {
            lower
                .strip_prefix(prefix)
                .map(|digits| Value::number(radix_integer(digits, radix)))
        })
}

/// A Rust integer or float literal, with separators and type suffixes.
pub(crate) fn rust_number(text: &str) -> Value {
    const INTEGER_SUFFIXES: [&str; 12] = [
        "u128", "i128", "usize", "isize", "u16", "u32", "u64", "i16", "i32", "i64", "u8", "i8",
    ];
    let lower = text.replace('_', "").to_ascii_lowercase();
    let strip = |text: &str| -> String {
        INTEGER_SUFFIXES
            .iter()
            .find_map(|suffix| text.strip_suffix(suffix))
            .unwrap_or(text)
            .to_owned()
    };
    if let Some(integer) = prefixed_integer(&strip(&lower)) {
        return integer;
    }
    let decimal = ["f32", "f64"]
        .iter()
        .find_map(|suffix| lower.strip_suffix(suffix))
        .map_or_else(|| strip(&lower), str::to_owned);
    Value::number(canonical_decimal(&decimal))
}

/// A JavaScript or TypeScript numeric literal, including `BigInt`.
pub(crate) fn javascript_number(text: &str) -> Value {
    let lower = text.replace('_', "").to_ascii_lowercase();
    let lower = lower.strip_suffix('n').unwrap_or(&lower);
    if let Some(integer) = prefixed_integer(lower) {
        return integer;
    }
    if lower.len() > 1 && lower.starts_with('0') && lower.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Value::not_evaluable("legacy octal literal");
    }
    Value::number(canonical_decimal(lower))
}

/// A Python integer or float literal.
pub(crate) fn python_number(text: &str) -> Value {
    let lower = text.replace('_', "").to_ascii_lowercase();
    if lower.ends_with('j') {
        return Value::not_evaluable("complex number");
    }
    if let Some(integer) = prefixed_integer(&lower) {
        return integer;
    }
    Value::number(canonical_decimal(&lower))
}

/// Source files normalize line endings before literals are read.
fn normalize_newlines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

fn hex(digits: &str) -> Option<u32> {
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(digits, 16).ok()
}

fn take<'a>(rest: &mut &'a str, count: usize) -> Option<&'a str> {
    let taken = rest.get(..count)?;
    *rest = &rest[count..];
    Some(taken)
}

fn braced<'a>(rest: &mut &'a str) -> Option<&'a str> {
    let inner = rest.strip_prefix('{')?;
    let end = inner.find('}')?;
    *rest = &inner[end + 1..];
    Some(&inner[..end])
}

const INVALID_ESCAPE: &str = "invalid escape sequence";

/// A Rust string literal, raw or escaped. Byte and C strings are not strings.
pub(crate) fn rust_string(text: &str) -> Value {
    if text.starts_with('b') {
        return Value::not_evaluable("byte string");
    }
    if text.starts_with('c') {
        return Value::not_evaluable("C string");
    }
    if let Some(raw) = text.strip_prefix('r') {
        let hashes = raw.len() - raw.trim_start_matches('#').len();
        let Some(body) = raw
            .get(hashes + 1..raw.len().saturating_sub(hashes + 1))
            .filter(|_| raw.len() >= 2 * hashes + 2)
        else {
            return Value::not_evaluable(INVALID_ESCAPE);
        };
        return Value::String(normalize_newlines(body));
    }
    let Some(body) = text
        .strip_prefix('"')
        .and_then(|text| text.strip_suffix('"'))
    else {
        return Value::not_evaluable(INVALID_ESCAPE);
    };
    let body = normalize_newlines(body);
    let mut rest = body.as_str();
    let mut decoded = String::new();
    while let Some(index) = rest.find('\\') {
        decoded.push_str(&rest[..index]);
        rest = &rest[index + 1..];
        let Some(escape) = rest.chars().next() else {
            return Value::not_evaluable(INVALID_ESCAPE);
        };
        rest = &rest[escape.len_utf8()..];
        let character = match escape {
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            '\\' => '\\',
            '0' => '\0',
            '\'' => '\'',
            '"' => '"',
            'x' => match take(&mut rest, 2).and_then(hex) {
                Some(code) if code <= 0x7F => char::from_u32(code).unwrap_or('\0'),
                _ => return Value::not_evaluable(INVALID_ESCAPE),
            },
            'u' => match braced(&mut rest)
                .map(|digits| digits.replace('_', ""))
                .and_then(|digits| hex(&digits))
                .and_then(char::from_u32)
            {
                Some(character) => character,
                None => return Value::not_evaluable(INVALID_ESCAPE),
            },
            '\n' => {
                rest = rest.trim_start_matches([' ', '\t', '\n', '\r']);
                continue;
            }
            _ => return Value::not_evaluable(INVALID_ESCAPE),
        };
        decoded.push(character);
    }
    decoded.push_str(rest);
    Value::String(decoded)
}

/// A JavaScript string or substitution-free template literal body.
fn javascript_escapes(body: &str, template: bool) -> Value {
    let body = if template {
        normalize_newlines(body)
    } else {
        body.to_owned()
    };
    let mut units: Vec<u16> = Vec::new();
    let push = |character: char, units: &mut Vec<u16>| {
        let mut buffer = [0; 2];
        units.extend_from_slice(character.encode_utf16(&mut buffer));
    };
    let mut rest = body.as_str();
    while let Some(index) = rest.find('\\') {
        rest[..index]
            .chars()
            .for_each(|character| push(character, &mut units));
        rest = &rest[index + 1..];
        let Some(escape) = rest.chars().next() else {
            return Value::not_evaluable(INVALID_ESCAPE);
        };
        rest = &rest[escape.len_utf8()..];
        let unit: u32 = match escape {
            'b' => 0x08,
            'f' => 0x0C,
            'n' => 0x0A,
            'r' => 0x0D,
            't' => 0x09,
            'v' => 0x0B,
            '0' if !rest.starts_with(|next: char| next.is_ascii_digit()) => 0,
            '1'..='9' | '0' => return Value::not_evaluable("legacy octal escape"),
            'x' => match take(&mut rest, 2).and_then(hex) {
                Some(code) => code,
                None => return Value::not_evaluable(INVALID_ESCAPE),
            },
            'u' => {
                let code = if rest.starts_with('{') {
                    braced(&mut rest).and_then(hex)
                } else {
                    take(&mut rest, 4).and_then(hex)
                };
                match code {
                    Some(code) if code <= 0xFFFF => code,
                    Some(code) => match char::from_u32(code) {
                        Some(character) => {
                            push(character, &mut units);
                            continue;
                        }
                        None => return Value::not_evaluable(INVALID_ESCAPE),
                    },
                    None => return Value::not_evaluable(INVALID_ESCAPE),
                }
            }
            '\r' => {
                rest = rest.strip_prefix('\n').unwrap_or(rest);
                continue;
            }
            '\n' | '\u{2028}' | '\u{2029}' => continue,
            other => {
                push(other, &mut units);
                continue;
            }
        };
        units.push(u16::try_from(unit).unwrap_or(0));
    }
    rest.chars()
        .for_each(|character| push(character, &mut units));
    String::from_utf16(&units).map_or_else(
        |_| Value::not_evaluable("unpaired surrogate escape"),
        Value::String,
    )
}

/// A JavaScript `'…'` or `"…"` string literal.
pub(crate) fn javascript_string(text: &str) -> Value {
    match text.get(1..text.len().saturating_sub(1)) {
        Some(body) if text.len() >= 2 => javascript_escapes(body, false),
        _ => Value::not_evaluable(INVALID_ESCAPE),
    }
}

/// A JavaScript template literal without substitutions.
pub(crate) fn javascript_template(text: &str) -> Value {
    match text.get(1..text.len().saturating_sub(1)) {
        Some(body) if text.len() >= 2 => javascript_escapes(body, true),
        _ => Value::not_evaluable(INVALID_ESCAPE),
    }
}

/// A Python string from its prefix and the text between its quotes.
pub(crate) fn python_string(prefix: &str, body: &str) -> Value {
    let prefix = prefix.to_ascii_lowercase();
    if prefix.contains('b') {
        return Value::not_evaluable("byte string");
    }
    if prefix.contains('f') || prefix.contains('t') {
        return Value::not_evaluable("formatted string");
    }
    let body = normalize_newlines(body);
    if prefix.contains('r') {
        return Value::String(body);
    }
    let mut rest = body.as_str();
    let mut decoded = String::new();
    while let Some(index) = rest.find('\\') {
        decoded.push_str(&rest[..index]);
        rest = &rest[index + 1..];
        let Some(escape) = rest.chars().next() else {
            return Value::not_evaluable(INVALID_ESCAPE);
        };
        rest = &rest[escape.len_utf8()..];
        let code = match escape {
            '\n' => continue,
            '\\' | '\'' | '"' => u32::from(escape),
            'a' => 0x07,
            'b' => 0x08,
            'f' => 0x0C,
            'n' => 0x0A,
            'r' => 0x0D,
            't' => 0x09,
            'v' => 0x0B,
            '0'..='7' => {
                let extra = rest
                    .bytes()
                    .take(2)
                    .take_while(|byte| (b'0'..=b'7').contains(byte))
                    .count();
                let digits = format!("{escape}{}", &rest[..extra]);
                rest = &rest[extra..];
                u32::from_str_radix(&digits, 8).unwrap_or(0)
            }
            'x' | 'u' | 'U' => {
                let width = match escape {
                    'x' => 2,
                    'u' => 4,
                    _ => 8,
                };
                match take(&mut rest, width).and_then(hex) {
                    Some(code) => code,
                    None => return Value::not_evaluable(INVALID_ESCAPE),
                }
            }
            'N' => return Value::not_evaluable("named Unicode escape"),
            other => {
                decoded.push('\\');
                decoded.push(other);
                continue;
            }
        };
        match char::from_u32(code) {
            Some(character) => decoded.push(character),
            None => return Value::not_evaluable("unpaired surrogate escape"),
        }
    }
    decoded.push_str(rest);
    Value::String(decoded)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(value: &str) -> Value {
        Value::Number(value.into())
    }

    #[test]
    fn decimals_canonicalize_by_value() {
        for (spelling, expected) in [
            ("10000000", "10000000"),
            ("1e7", "10000000"),
            ("1.0", "1"),
            ("0.50", "0.5"),
            (".5", "0.5"),
            ("5.", "5"),
            ("-0.0", "0"),
            ("+3", "3"),
            ("1.5E-3", "0.0015"),
            ("000120", "120"),
            ("12.34e1", "123.4"),
        ] {
            assert_eq!(
                canonical_decimal(spelling).as_deref(),
                Some(expected),
                "{spelling}"
            );
        }
        for malformed in ["", ".", "1e", "1e+-2", "1.2.3", "0x10", "1e9999999"] {
            assert_eq!(canonical_decimal(malformed), None, "{malformed}");
        }
    }

    #[test]
    fn rust_numbers_drop_separators_and_suffixes() {
        assert_eq!(rust_number("10_000_000"), number("10000000"));
        assert_eq!(rust_number("10_000_000u64"), number("10000000"));
        assert_eq!(rust_number("0x1f32"), number("7986"));
        assert_eq!(rust_number("0xFFu8"), number("255"));
        assert_eq!(rust_number("0b1010"), number("10"));
        assert_eq!(rust_number("1.5f32"), number("1.5"));
        assert_eq!(rust_number("2.5e3_f64"), number("2500"));
        assert_eq!(rust_number("1e3"), number("1000"));
    }

    #[test]
    fn javascript_and_python_numbers() {
        assert_eq!(javascript_number("1_000"), number("1000"));
        assert_eq!(javascript_number("0X1F"), number("31"));
        assert_eq!(javascript_number("10n"), number("10"));
        assert_eq!(javascript_number(".25"), number("0.25"));
        assert!(matches!(javascript_number("010"), Value::NotEvaluable(_)));
        assert_eq!(python_number("1_000.000_1"), number("1000.0001"));
        assert_eq!(python_number("0o17"), number("15"));
        assert!(matches!(python_number("2j"), Value::NotEvaluable(_)));
        assert_eq!(Value::Number("3".into()).negate(), number("-3"));
        assert_eq!(Value::Number("0".into()).negate(), number("0"));
    }

    #[test]
    fn rust_strings_decode_escapes() {
        let text = |value: &str| Value::String(value.into());
        assert_eq!(rust_string(r#""a\n\"b\x41\u{e9}""#), text("a\n\"bAé"));
        assert_eq!(rust_string("\"one \\\n    two\""), text("one two"));
        assert_eq!(
            rust_string("r#\"raw \\n \"quote\"\"#"),
            text("raw \\n \"quote\"")
        );
        assert_eq!(rust_string("\"crlf\r\nline\""), text("crlf\nline"));
        assert!(matches!(rust_string("b\"bytes\""), Value::NotEvaluable(_)));
        assert!(matches!(rust_string(r#""\x80""#), Value::NotEvaluable(_)));
    }

    #[test]
    fn javascript_strings_decode_escapes() {
        let text = |value: &str| Value::String(value.into());
        assert_eq!(javascript_string("'a'"), text("a"));
        assert_eq!(javascript_string(r#""a""#), text("a"));
        assert_eq!(javascript_string(r"'\x41B\u{1F600}\q'"), text("AB😀q"));
        assert_eq!(javascript_string(r"'😀'"), text("😀"));
        assert_eq!(javascript_string("'one \\\ntwo'"), text("one two"));
        assert_eq!(javascript_string(r"'\0'"), text("\0"));
        assert!(matches!(
            javascript_string(r"'\uD83D'"),
            Value::NotEvaluable(_)
        ));
        assert!(matches!(
            javascript_string(r"'\01'"),
            Value::NotEvaluable(_)
        ));
        assert_eq!(javascript_template("`a\r\nb`"), text("a\nb"));
    }

    #[test]
    fn python_strings_decode_escapes() {
        let text = |value: &str| Value::String(value.into());
        assert_eq!(python_string("", r"a\tb\101\x41é"), text("a\tbAAé"));
        assert_eq!(python_string("", r"keep \d"), text(r"keep \d"));
        assert_eq!(python_string("r", r"raw \n"), text(r"raw \n"));
        assert_eq!(python_string("u", "line\\\nnext"), text("linenext"));
        assert!(matches!(python_string("b", "x"), Value::NotEvaluable(_)));
        assert!(matches!(python_string("f", "x"), Value::NotEvaluable(_)));
        assert!(matches!(
            python_string("", r"\N{DASH}"),
            Value::NotEvaluable(_)
        ));
    }
}
