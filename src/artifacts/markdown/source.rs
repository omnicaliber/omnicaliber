use crate::artifacts::markdown::Document;

pub use crate::artifacts::text::Position;

impl Document<'_> {
    /// Recover original spelling and starting-line context for a valid UTF-8 span.
    #[must_use]
    pub fn location(
        &self,
        span: std::ops::Range<usize>,
    ) -> Option<crate::artifacts::text::SourceLocation<'_>> {
        self.line_index.location(self.source, span)
    }

    /// Locate a UTF-8 boundary, including EOF. Invalid offsets return `None`.
    /// LF, CRLF, and lone CR each end a line. The line index is built on demand.
    #[must_use]
    pub fn position(&self, offset: usize) -> Option<Position> {
        self.line_index.position(self.source, offset)
    }
}
