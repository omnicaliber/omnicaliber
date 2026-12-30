//! First-party source-code extraction shared by the CLI and the browser engine.
//!
//! Oxc and Tree-sitter grammars link into this crate, so every host that embeds the
//! engine parses the same languages the same way (ADR 0051). Other languages
//! reach the engine through worker adapters that provide the same capabilities.
mod comments;
mod declarations;
mod embedded;
mod literals;
mod members;
mod rustdoc;
mod typescript;

pub use comments::{
    Comment, DEFAULT_CONTEXT_BYTES, Extraction, ExtractionError, Fragment, error_messages,
    extract_comments,
};
pub use declarations::{
    Declaration, Declarations, Kind, LiteralKind, LiteralPart, extract_declarations,
};
pub use embedded::{
    BracketCounter, Brackets, Embedded, has_separate_statements, holds_jsx, holds_text,
    is_complete_javascript, javascript_trivia_only,
};
pub use literals::{Value, canonical_decimal};
pub use members::{Member, rust_members};
pub use rustdoc::{Documentation, Owner, rust_documentation};

use std::path::Path;

/// A source language with a linked first-party grammar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Language {
    /// Rust.
    Rust,
    /// JavaScript, including JSX.
    JavaScript,
    /// TypeScript without JSX.
    TypeScript,
    /// Ambient declarations in TypeScript definition files.
    TypeScriptDefinition,
    /// TypeScript with JSX.
    Tsx,
    /// Python.
    Python,
}

impl Language {
    /// Every first-party language.
    pub const ALL: [Self; 6] = [
        Self::Rust,
        Self::JavaScript,
        Self::TypeScript,
        Self::TypeScriptDefinition,
        Self::Tsx,
        Self::Python,
    ];

    /// Canonical name used in configuration and reports.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::JavaScript => "javascript",
            Self::TypeScript => "typescript",
            Self::TypeScriptDefinition => "typescript-definition",
            Self::Tsx => "tsx",
            Self::Python => "python",
        }
    }

    /// Filename extensions, without the leading dot, that select this grammar.
    #[must_use]
    pub const fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Rust => &["rs"],
            Self::JavaScript => &["js", "jsx", "mjs", "cjs"],
            Self::TypeScript => &["ts", "mts", "cts"],
            Self::TypeScriptDefinition => &["d.ts", "d.mts", "d.cts"],
            Self::Tsx => &["tsx"],
            Self::Python => &["py", "pyi"],
        }
    }

    /// Resolve a canonical name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|language| language.name() == name)
    }

    /// Recognize an ASCII-case-insensitive extension without its leading dot.
    #[must_use]
    pub fn from_extension(extension: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|language| {
            language
                .extensions()
                .iter()
                .any(|known| known.eq_ignore_ascii_case(extension))
        })
    }

    /// Recognize the language of a path, including compound declaration suffixes.
    #[must_use]
    pub fn from_path(path: impl AsRef<Path>) -> Option<Self> {
        let path = path.as_ref();
        let language = Self::from_extension(path.extension()?.to_str()?)?;
        if language == Self::TypeScript
            && path
                .file_stem()
                .and_then(|stem| Path::new(stem).extension())
                .is_some_and(|part| part.eq_ignore_ascii_case("d"))
        {
            return Some(Self::TypeScriptDefinition);
        }
        Some(language)
    }

    fn grammar(self) -> Result<tree_sitter::Language, String> {
        Ok(match self {
            Self::Rust => tree_sitter_rust::LANGUAGE.into(),
            Self::JavaScript => tree_sitter_javascript::LANGUAGE.into(),
            Self::TypeScript | Self::TypeScriptDefinition | Self::Tsx => {
                return Err("TypeScript requires Oxc".into());
            }
            Self::Python => tree_sitter_python::LANGUAGE.into(),
        })
    }

    fn parse(self, source: &[u8]) -> Result<tree_sitter::Tree, String> {
        let mut parser = tree_sitter::Parser::new();
        parser
            .set_language(&self.grammar()?)
            .map_err(|error| format!("{} grammar is unusable: {error}", self.name()))?;
        parser
            .parse(source, None::<&tree_sitter::Tree>)
            .ok_or_else(|| format!("{} parser returned no syntax tree", self.name()))
    }
}

/// Extract comments and declarations from one parse of a snapshot.
#[must_use]
pub fn extract_comments_and_declarations(
    source: &str,
    language: Language,
    context_bytes: usize,
) -> (Extraction, Declarations) {
    if matches!(
        language,
        Language::TypeScript | Language::TypeScriptDefinition | Language::Tsx
    ) {
        return typescript::both(source, language, context_bytes);
    }
    let tree = language.parse(source.as_bytes());
    (
        comments::from_tree(source, tree.as_ref(), context_bytes),
        declarations::from_tree(source, language, tree.as_ref()),
    )
}

#[cfg(test)]
mod tests {
    use super::Language;

    #[test]
    fn combined_extraction_preserves_comments_declarations_and_errors() {
        for language in Language::ALL {
            for source in [
                "// note\nconst X: i32 = 42;",
                "# note\nx = 3",
                "/* note */ const x = 1;",
                "declare namespace X { declare const y: number; }",
                "// recovered\nconst broken = (",
            ] {
                let (comments, declarations) =
                    super::extract_comments_and_declarations(source, language, 100);
                assert_eq!(comments, super::extract_comments(source, language, 100));
                assert_eq!(declarations, super::extract_declarations(source, language));
            }
        }
    }

    #[test]
    fn names_and_extensions_round_trip_case_insensitively() {
        let mut seen = std::collections::HashSet::new();
        for language in Language::ALL {
            assert_eq!(Language::from_name(language.name()), Some(language));
            for extension in language.extensions() {
                assert!(seen.insert(*extension), "duplicate {extension}");
                assert_eq!(Language::from_extension(extension), Some(language));
                assert_eq!(
                    Language::from_path(format!("dir/file.{}", extension.to_uppercase())),
                    Some(language)
                );
            }
        }
        assert_eq!(Language::from_path("file.go"), None);
        assert_eq!(Language::from_path("file"), None);
    }

    #[test]
    fn every_grammar_loads() {
        for language in Language::ALL {
            let result = super::extract_comments("", language, 0);
            assert!(
                result.errors.is_empty(),
                "{language:?}: {:?}",
                result.errors
            );
        }
    }
}
