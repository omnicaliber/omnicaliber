//! Built-in source identities shared by hosts and input adapters.
use crate::rules::catalog::Analysis;
use std::path::Path;

/// Input accepted by a library runner, independent of file extensions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputKind {
    /// CommonMark with optional front matter.
    Markdown,
    /// A custom adapter exposing mapped prose.
    Prose,
    /// JSON, JSONL, YAML, or CSV records.
    Structured,
    /// Static HTML.
    Html,
    /// Rendered email.
    Email,
    /// PDF observations.
    Pdf,
    /// Standalone SVG.
    Svg,
    /// Raster image with optional OCR.
    Image,
    /// Captured website image occurrences with local context.
    Website,
}

impl InputKind {
    /// Every input kind. Lets the agreement tests cross-check the applicability
    /// matrix against every built-in rule.
    pub const ALL: [Self; 9] = [
        Self::Markdown,
        Self::Prose,
        Self::Structured,
        Self::Html,
        Self::Email,
        Self::Pdf,
        Self::Svg,
        Self::Image,
        Self::Website,
    ];

    /// Analyses available to a runner over this input category.
    #[must_use]
    pub const fn analyses(self) -> &'static [Analysis] {
        match self {
            Self::Markdown => &[
                Analysis::Prose,
                Analysis::MarkdownMetadata,
                Analysis::MarkdownStructure,
                Analysis::Headings,
            ],
            Self::Prose => &[Analysis::Prose],
            Self::Structured => &[Analysis::Prose, Analysis::Structured],
            Self::Html => &[Analysis::Prose, Analysis::Html, Analysis::Headings],
            Self::Email => &[Analysis::Prose, Analysis::Email],
            Self::Pdf => &[Analysis::Pdf],
            Self::Svg => &[Analysis::Prose, Analysis::Svg, Analysis::SvgPixels],
            Self::Image => &[Analysis::Prose, Analysis::ImagePixels],
            Self::Website => &[Analysis::ImageAlt],
        }
    }
}

/// A recognized source format; recognition does not imply runner support.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// Markdown input.
    Markdown,
    /// HTML input.
    Html,
    /// JSON input.
    Json,
    /// YAML input.
    Yaml,
    /// JSON Lines input.
    Jsonl,
    /// CSV input.
    Csv,
    /// PDF input.
    Pdf,
    /// DOCX input.
    Docx,
    /// Email input.
    Email,
    /// SVG input.
    Svg,
    /// Image input.
    Image,
    /// Website input.
    Website,
    /// Text input.
    Text,
    /// Audio input.
    Audio,
}

struct Definition {
    format: Format,
    name: &'static str,
    extensions: &'static [&'static str],
    kind: InputKind,
    capabilities: &'static [&'static str],
    worker: bool,
    cli: bool,
    extractor: bool,
}

const DEFINITIONS: &[Definition] = &[
    Definition {
        format: Format::Markdown,
        name: "markdown",
        extensions: &["md", "markdown"],
        kind: InputKind::Markdown,
        capabilities: &["prose", "omnicaliber/headings@1"],
        worker: true,
        cli: true,
        extractor: false,
    },
    Definition {
        format: Format::Html,
        name: "html",
        extensions: &["html", "htm"],
        kind: InputKind::Html,
        capabilities: &["prose", "omnicaliber/headings@1"],
        worker: true,
        cli: true,
        extractor: false,
    },
    Definition {
        format: Format::Json,
        name: "json",
        extensions: &["json", "jsonld"],
        kind: InputKind::Structured,
        capabilities: &[
            "omnicaliber/structured-fields@1",
            "omnicaliber/structured-records@1",
        ],
        worker: true,
        cli: true,
        extractor: false,
    },
    Definition {
        format: Format::Yaml,
        name: "yaml",
        extensions: &["yaml", "yml"],
        kind: InputKind::Structured,
        capabilities: &[
            "omnicaliber/structured-fields@1",
            "omnicaliber/structured-records@1",
        ],
        worker: true,
        cli: true,
        extractor: false,
    },
    Definition {
        format: Format::Jsonl,
        name: "jsonl",
        extensions: &["jsonl", "ndjson"],
        kind: InputKind::Structured,
        capabilities: &[],
        worker: false,
        cli: true,
        extractor: false,
    },
    Definition {
        format: Format::Csv,
        name: "csv",
        extensions: &["csv"],
        kind: InputKind::Structured,
        capabilities: &[],
        worker: false,
        cli: true,
        extractor: false,
    },
    Definition {
        format: Format::Pdf,
        name: "pdf",
        extensions: &["pdf"],
        kind: InputKind::Pdf,
        capabilities: &["omnicaliber/mapped-prose@1"],
        worker: true,
        cli: true,
        extractor: true,
    },
    Definition {
        format: Format::Docx,
        name: "docx",
        extensions: &["docx"],
        kind: InputKind::Pdf,
        capabilities: &["omnicaliber/mapped-prose@1"],
        worker: true,
        cli: true,
        extractor: true,
    },
    Definition {
        format: Format::Email,
        name: "email",
        extensions: &["eml"],
        kind: InputKind::Email,
        capabilities: &[],
        worker: false,
        cli: true,
        extractor: false,
    },
    Definition {
        format: Format::Svg,
        name: "svg",
        extensions: &["svg"],
        kind: InputKind::Svg,
        capabilities: &[],
        worker: false,
        cli: true,
        extractor: false,
    },
    Definition {
        format: Format::Image,
        name: "image",
        extensions: &["png", "jpg", "jpeg"],
        kind: InputKind::Image,
        capabilities: &[],
        worker: false,
        cli: true,
        extractor: false,
    },
    Definition {
        format: Format::Website,
        name: "website",
        extensions: &[],
        kind: InputKind::Website,
        capabilities: &[],
        worker: false,
        cli: true,
        extractor: false,
    },
    Definition {
        format: Format::Text,
        name: "text",
        extensions: &["txt"],
        kind: InputKind::Prose,
        capabilities: &["omnicaliber/mapped-prose@1"],
        worker: true,
        cli: false,
        extractor: false,
    },
    Definition {
        format: Format::Audio,
        name: "audio",
        extensions: &["wav", "mp3", "m4a", "flac", "ogg"],
        kind: InputKind::Prose,
        capabilities: &["omnicaliber/mapped-prose@1"],
        worker: true,
        cli: false,
        extractor: true,
    },
];

impl Format {
    /// All built-in formats, including formats without a file extension.
    pub fn all() -> impl Iterator<Item = Self> {
        DEFINITIONS.iter().map(|definition| definition.format)
    }

    fn definition(self) -> &'static Definition {
        &DEFINITIONS[self as usize]
    }

    /// Recognize an ASCII-case-insensitive extension without its leading dot.
    #[must_use]
    pub fn from_extension(extension: &str) -> Option<Self> {
        DEFINITIONS
            .iter()
            .find(|definition| {
                definition
                    .extensions
                    .iter()
                    .any(|known| known.eq_ignore_ascii_case(extension))
            })
            .map(|definition| definition.format)
    }

    /// Recognize the final extension of a path, without reading the file.
    #[must_use]
    pub fn from_path(path: impl AsRef<Path>) -> Option<Self> {
        Self::from_extension(path.as_ref().extension()?.to_str()?)
    }

    /// Resolve a canonical format name or extension alias.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        DEFINITIONS
            .iter()
            .find(|definition| definition.name.eq_ignore_ascii_case(name))
            .map(|definition| definition.format)
            .or_else(|| Self::from_extension(name))
    }

    /// Canonical format name, independent of filename aliases.
    #[must_use]
    pub fn name(self) -> &'static str {
        self.definition().name
    }

    /// Every filename extension recognized for this format.
    #[must_use]
    pub fn extensions(self) -> &'static [&'static str] {
        self.definition().extensions
    }

    /// Input category used by built-in rule applicability checks.
    #[must_use]
    pub fn input_kind(self) -> InputKind {
        self.definition().kind
    }

    /// Potential built-in analyses, before runner and extraction restrictions.
    #[must_use]
    pub fn analyses(self) -> &'static [Analysis] {
        self.input_kind().analyses()
    }

    /// Potential worker facts; extractor configuration can further restrict them.
    #[must_use]
    pub fn capabilities(self) -> &'static [&'static str] {
        self.definition().capabilities
    }

    /// Whether the worker host recognizes this format without a custom adapter.
    #[must_use]
    pub fn worker_supported(self) -> bool {
        self.definition().worker
    }

    /// Configuration key for an external prose extractor, when required.
    #[must_use]
    pub fn extractor_key(self) -> Option<&'static str> {
        self.definition().extractor.then(|| self.name())
    }

    /// Whether the CLI can load this format directly.
    #[must_use]
    pub fn cli_supported(self) -> bool {
        self.definition().cli
    }
}
