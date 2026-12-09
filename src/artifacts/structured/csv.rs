//! CSV rows represented as string-valued objects without type inference.
use super::{Document, Input, Locations, input::Part};
use crate::artifacts::text::{SourceIndex, TextSource};
use std::collections::BTreeSet;

impl<'a> Input<'a> {
    /// Parse comma-separated UTF-8 data with a required, unique, nonblank header.
    ///
    /// Uses the `csv` crate's default quoting, BOM, and blank-line behavior.
    /// Unequal-width rows become run errors; later valid rows remain available.
    /// Cells remain strings, including empty cells. Evidence covers the original
    /// record and is marked coarse; it must not be used for automatic edits.
    #[must_use]
    pub fn parse_csv(source: &'a str) -> Self {
        let mut input = Self {
            source,
            parts: Vec::new(),
            errors: Vec::new(),
            lines: SourceIndex::default(),
        };
        let mut reader = ::csv::ReaderBuilder::new().from_reader(source.as_bytes());
        let headers = match reader.headers() {
            Ok(headers) => headers.clone(),
            Err(error) => {
                input.errors.push(format!("CSV header: {error}"));
                return input;
            }
        };
        let mut names = BTreeSet::new();
        if headers.is_empty() {
            input.errors.push("CSV requires a header row".into());
        }
        for (index, name) in headers.iter().enumerate() {
            if name.trim().is_empty() {
                input
                    .errors
                    .push(format!("CSV header column {} is blank", index + 1));
            } else if !names.insert(name) {
                input.errors.push(format!("CSV duplicate header {name:?}"));
            }
        }
        if !input.errors.is_empty() {
            return input;
        }
        let mut row = ::csv::StringRecord::new();
        loop {
            match reader.read_record(&mut row) {
                Ok(false) => break,
                Err(error) => {
                    input.errors.push(format!("CSV: {error}"));
                    continue;
                }
                Ok(true) => {}
            }
            // Positions originate from this in-memory slice, so they fit usize.
            let start = row
                .position()
                .and_then(|p| usize::try_from(p.byte()).ok())
                .unwrap_or(0);
            let end = usize::try_from(reader.position().byte()).unwrap_or(source.len());
            // The crate's record position can precede skipped empty lines or the
            // LF in CRLF. Exclude those bytes from the row's evidence and line.
            let start = start
                + source[start..end]
                    .bytes()
                    .take_while(|b| matches!(b, b'\r' | b'\n'))
                    .count();
            // Keep all consumed bytes: with permissive quoting, a trailing newline
            // may be cell data rather than a record terminator.
            let line = input.position(start).map(|position| position.line);
            let value = headers
                .iter()
                .zip(&row)
                .map(|(name, value)| (name.to_owned(), serde_json::Value::String(value.to_owned())))
                .collect();
            input.parts.push(Part {
                document: Document {
                    source,
                    value: serde_json::Value::Object(value),
                    locations: Locations::Csv {
                        span: start..end,
                        columns: headers
                            .iter()
                            .map(|name| format!("/{}", name.replace('~', "~0").replace('/', "~1")))
                            .collect(),
                    },
                    lines: SourceIndex::default(),
                },
                offset: 0,
                line,
            });
        }
        input
    }
}
