//! Scalar selection and lossless, explicit conversion without changing adapter values.
use super::{Record, RecordLocation, StructuredData, selection::pointers};
use crate::artifacts::text::TextSource;
use serde_json::Value;
use serde_json_path::JsonPath;
use std::{cmp::Ordering, fmt, ops::Range, str::FromStr};

/// Selection or conversion failure; it does not establish a policy violation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScalarError(String);
impl fmt::Display for ScalarError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for ScalarError {}

/// A compiled selector for one scalar within a record.
#[derive(Clone, Debug)]
pub struct FieldSelector(JsonPath);
impl FieldSelector {
    /// Compile once and reuse across records.
    ///
    /// # Errors
    /// Rejects invalid `JSONPath` syntax.
    pub fn new(expression: &str) -> Result<Self, ScalarError> {
        JsonPath::parse(expression)
            .map(Self)
            .map_err(|e| ScalarError(e.to_string()))
    }

    /// Select a scalar, preserving null separately from a missing match.
    ///
    /// # Errors
    /// Rejects multiple distinct matches and collection values.
    pub fn select<'a>(&self, record: &'a Record<'_>) -> Result<Option<Cell<'a>>, ScalarError> {
        let paths = pointers(&self.0, record.value());
        let pointer = match paths.as_slice() {
            [] => return Ok(None),
            [pointer] => pointer,
            _ => return Err(ScalarError(format!("{} matched multiple values", self.0))),
        };
        let value = record
            .value()
            .pointer(pointer)
            .ok_or_else(|| ScalarError("selected value disappeared".into()))?;
        if value.is_array() || value.is_object() {
            return Err(ScalarError(format!("{} selected a collection", self.0)));
        }
        let span = record.location(pointer);
        let source = record
            .source()
            .get(span.clone())
            .ok_or_else(|| ScalarError("invalid scalar source span".into()))?;
        let coarse = record.scalar_is_coarse(source, value);
        Ok(Some(Cell {
            value,
            source,
            span,
            address: record.address(pointer.clone(), coarse),
        }))
    }
}

/// A selected scalar with its own source envelope and field address.
#[derive(Clone, Debug)]
pub struct Cell<'a> {
    value: &'a Value,
    source: &'a str,
    span: Range<usize>,
    address: RecordLocation,
}
impl Cell<'_> {
    /// The unchanged adapter value, including null and CSV strings.
    #[must_use]
    pub fn value(&self) -> &Value {
        self.value
    }
    /// Original-file byte envelope, potentially coarse.
    #[must_use]
    pub fn span(&self) -> Range<usize> {
        self.span.clone()
    }
    /// Logical identity independent of the envelope's precision.
    #[must_use]
    pub fn address(&self) -> &RecordLocation {
        &self.address
    }

    /// Convert a number, or explicitly opt into numeric strings (including CSV).
    /// Uses original numeric spelling, never a rounded floating-point value.
    ///
    /// # Errors
    /// Rejects other types, invalid decimals, limits, and unavailable numeric spelling.
    pub fn decimal(&self, allow_strings: bool) -> Result<Decimal, ScalarError> {
        match self.value {
            Value::String(text) if allow_strings => text.parse(),
            Value::Number(_) => self.source.parse().map_err(|e| {
                ScalarError(format!(
                    "exact numeric source unavailable or unsupported: {e}"
                ))
            }),
            _ => Err(ScalarError(
                "expected a number (numeric strings require explicit conversion)".into(),
            )),
        }
    }

    /// Convert a string in strict `YYYY-MM-DD` format.
    ///
    /// # Errors
    /// Rejects non-strings, invalid calendar dates, and all other formats.
    pub fn date(&self) -> Result<Date, ScalarError> {
        self.value
            .as_str()
            .ok_or_else(|| ScalarError("expected a date string".into()))?
            .parse()
    }
}

/// An exact decimal with at most 4096 input bytes and an exponent in ±10000.
/// Comparison neither rounds nor expands exponent-sized strings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decimal {
    negative: bool,
    digits: Vec<u8>,
    exponent: i32,
}
impl FromStr for Decimal {
    type Err = ScalarError;
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let invalid = || {
            ScalarError(
                "expected a JSON decimal, at most 4096 bytes, exponent within ±10000".into(),
            )
        };
        if text.is_empty() || text.len() > 4096 {
            return Err(invalid());
        }
        let negative = text.starts_with('-');
        let unsigned = text.strip_prefix('-').unwrap_or(text);
        let (mantissa, exponent) =
            unsigned
                .split_once(['e', 'E'])
                .map_or(Ok((unsigned, 0)), |(m, e)| {
                    let digits = e.strip_prefix(['+', '-']).unwrap_or(e);
                    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                        return Err(invalid());
                    }
                    let exponent = e.parse::<i32>().map_err(|_| invalid())?;
                    if !(-10000..=10000).contains(&exponent) {
                        return Err(invalid());
                    }
                    Ok((m, exponent))
                })?;
        let (integer, fraction) = mantissa
            .split_once('.')
            .map_or((mantissa, None), |(a, b)| (a, Some(b)));
        if integer.is_empty()
            || !integer.bytes().all(|b| b.is_ascii_digit())
            || (integer.len() > 1 && integer.starts_with('0'))
            || fraction.is_some_and(|s| s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()))
        {
            return Err(invalid());
        }
        let fraction = fraction.unwrap_or("");
        let mut exponent = exponent - i32::try_from(fraction.len()).map_err(|_| invalid())?;
        let mut digits: Vec<_> = integer
            .bytes()
            .chain(fraction.bytes())
            .skip_while(|b| *b == b'0')
            .collect();
        while digits.last() == Some(&b'0') {
            digits.pop();
            exponent += 1;
        }
        if digits.is_empty() {
            return Ok(Self {
                negative: false,
                digits,
                exponent: 0,
            });
        }
        Ok(Self {
            negative,
            digits,
            exponent,
        })
    }
}
impl Ord for Decimal {
    fn cmp(&self, other: &Self) -> Ordering {
        if self.negative != other.negative {
            return other.negative.cmp(&self.negative);
        }
        let magnitude = if self.digits.is_empty() || other.digits.is_empty() {
            self.digits.len().cmp(&other.digits.len())
        } else {
            let order = |value: &Self| {
                i64::try_from(value.digits.len()).unwrap_or(i64::MAX) + i64::from(value.exponent)
            };
            order(self).cmp(&order(other)).then_with(|| {
                let width = self.digits.len().max(other.digits.len());
                self.digits
                    .iter()
                    .copied()
                    .chain(std::iter::repeat(b'0'))
                    .take(width)
                    .cmp(
                        other
                            .digits
                            .iter()
                            .copied()
                            .chain(std::iter::repeat(b'0'))
                            .take(width),
                    )
            })
        };
        if self.negative {
            magnitude.reverse()
        } else {
            magnitude
        }
    }
}
impl PartialOrd for Decimal {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Gregorian date in years 0001 through 9999, without a time or time zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Date {
    year: u16,
    month: u8,
    day: u8,
}
impl FromStr for Date {
    type Err = ScalarError;
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let invalid = || ScalarError("expected a valid YYYY-MM-DD date in years 0001..9999".into());
        let bytes = text.as_bytes();
        if bytes.len() != 10
            || bytes[4] != b'-'
            || bytes[7] != b'-'
            || !bytes
                .iter()
                .enumerate()
                .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit())
        {
            return Err(invalid());
        }
        let year = text[..4].parse::<u16>().map_err(|_| invalid())?;
        let month = text[5..7].parse::<u8>().map_err(|_| invalid())?;
        let day = text[8..].parse::<u8>().map_err(|_| invalid())?;
        let leap =
            year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
        let days = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if leap => 29,
            2 => 28,
            _ => 0,
        };
        if year == 0 || day == 0 || day > days {
            return Err(invalid());
        }
        Ok(Self { year, month, day })
    }
}

/// Compare exact decimal spellings without floating-point conversion.
///
/// # Errors
/// Rejects non-JSON numbers, inputs over 4096 bytes, and exponents outside ±10000.
pub fn compare_decimal(left: &str, right: &str) -> Result<Ordering, ScalarError> {
    Ok(left.parse::<Decimal>()?.cmp(&right.parse::<Decimal>()?))
}

/// Compare strict Gregorian YYYY-MM-DD dates without time zones.
///
/// # Errors
/// Rejects invalid calendar dates and years outside 0001 through 9999.
pub fn compare_dates(left: &str, right: &str) -> Result<Ordering, ScalarError> {
    Ok(left.parse::<Date>()?.cmp(&right.parse::<Date>()?))
}

/// A scalar retains its type and exact numeric source spelling.
#[derive(Clone, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "lowercase")]
pub enum ScalarValue {
    /// No selected cell. Consult record errors before concluding absence.
    Missing,
    /// An explicit null cell with original evidence.
    Null,
    /// A boolean cell.
    Boolean(bool),
    /// A decoded string cell.
    String(String),
    /// An exact numeric source spelling.
    Decimal(String),
}
impl ScalarValue {
    /// Convert using the shared exact decimal grammar.
    /// # Errors
    /// Rejects missing, null, other types, or invalid decimal syntax.
    pub fn decimal(&self, allow_strings: bool) -> Result<Decimal, String> {
        match self {
            Self::Decimal(text) => text
                .parse()
                .map_err(|e: crate::artifacts::structured::ScalarError| e.to_string()),
            Self::String(text) if allow_strings => text
                .parse()
                .map_err(|e: crate::artifacts::structured::ScalarError| e.to_string()),
            _ => Err("expected a number (numeric strings require explicit conversion)".into()),
        }
    }
    /// Convert a string using the shared Gregorian date grammar.
    /// # Errors
    /// Rejects non-strings and invalid dates.
    pub fn date(&self) -> Result<Date, String> {
        match self {
            Self::String(text) => text
                .parse()
                .map_err(|e: crate::artifacts::structured::ScalarError| e.to_string()),
            _ => Err("expected a date string".into()),
        }
    }
}
