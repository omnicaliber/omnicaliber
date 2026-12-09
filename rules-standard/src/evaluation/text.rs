//! Format-independent policies over decoded text fields.

/// Whitespace processing applied before counting Unicode scalar values.
#[derive(Clone, Copy, Debug)]
pub enum Whitespace {
    /// Count the decoded value exactly as supplied.
    Preserve,
    /// Trim and collapse HTML ASCII whitespace, preserving other characters.
    CollapseHtml,
}

/// An inclusive character limit, independent of field extraction and reporting.
#[derive(Clone, Copy, Debug)]
pub struct CharacterLimit {
    maximum: usize,
    whitespace: Whitespace,
}

impl CharacterLimit {
    /// Set the inclusive maximum and normalization policy. Zero is allowed.
    #[must_use]
    pub const fn new(maximum: usize, whitespace: Whitespace) -> Self {
        Self {
            maximum,
            whitespace,
        }
    }

    /// Configured inclusive maximum.
    #[must_use]
    pub const fn maximum(self) -> usize {
        self.maximum
    }

    /// Count Unicode scalar values after the configured normalization.
    #[must_use]
    pub fn measure(self, text: &str) -> usize {
        match self.whitespace {
            Whitespace::Preserve => text.chars().count(),
            Whitespace::CollapseHtml => {
                let mut words = text
                    .split([' ', '\t', '\n', '\r', '\u{000c}'])
                    .filter(|part| !part.is_empty());
                words.next().map_or(0, |first| {
                    first.chars().count()
                        + words.map(|word| 1 + word.chars().count()).sum::<usize>()
                })
            }
        }
    }
}
