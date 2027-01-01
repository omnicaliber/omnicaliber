//! Built-in source identities shared by hosts and input adapters.
use crate::rules::catalog::Analysis;
use omnicaliber_syntax::Language;
use std::path::Path;

/// Input accepted by a library runner, independent of file extensions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputKind {
    /// CommonMark or MDX, with optional front matter.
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
                Analysis::EmailAddresses,
            ],
            Self::Prose => &[Analysis::Prose],
            Self::Structured => &[Analysis::Prose, Analysis::Structured],
            Self::Html => &[
                Analysis::Prose,
                Analysis::Html,
                Analysis::Headings,
                Analysis::EmailAddresses,
            ],
            Self::Email => &[Analysis::Prose, Analysis::Email],
            Self::Pdf => &[Analysis::Pdf],
            Self::Svg => &[Analysis::Prose, Analysis::Svg, Analysis::SvgPixels],
            Self::Image => &[Analysis::Prose, Analysis::ImagePixels],
            Self::Website => &[Analysis::ImageAlt],
        }
    }
}

/// An analysis of an artifact in its own terms (ADR 0055). A file's native
/// views read its bytes; a derived artifact's native views read the output of
/// the [`Derivation`] that produced it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    /// The parsed document of a text format.
    Document,
    /// PDF objects, tags, metadata, and page observations.
    PdfStructure,
    /// Prose mapped to the original artifact, such as PDF words or OCR boxes.
    MappedProse,
    /// Raster image pixels.
    Pixels,
    /// A captured website's image occurrences and page context.
    WebsiteCapture,
    /// Comment bodies of a source-code file, each read as Markdown.
    Comments,
    /// The text of a file as written. Only a file has it: text derived from
    /// another format has lines that the file doesn't.
    SourceText,
}

impl View {
    /// Stable name used in failure messages.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Document => "document",
            Self::PdfStructure => "pdf-structure",
            Self::MappedProse => "mapped-prose",
            Self::Pixels => "pixels",
            Self::WebsiteCapture => "website-capture",
            Self::Comments => "code-comments",
            Self::SourceText => "source-text",
        }
    }

    /// Analyses this view provides to rules over an artifact of `format`.
    #[must_use]
    pub fn analyses(self, format: Format) -> &'static [Analysis] {
        match self {
            Self::Document => format.definition().kind.analyses(),
            Self::PdfStructure => &[Analysis::Pdf],
            Self::MappedProse => &[Analysis::Prose],
            Self::Pixels => &[Analysis::ImagePixels],
            Self::WebsiteCapture => &[Analysis::ImageAlt],
            Self::Comments => InputKind::Markdown.analyses(),
            Self::SourceText => &[Analysis::SourceText],
        }
    }
}

/// A host-supplied service that a derivation needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    /// Native PDF text extraction, such as Poppler `pdftotext`.
    PdfText,
    /// Extraction of images stored in a container, such as `pdfimages`.
    EmbeddedImages,
    /// Rasterization of whole PDF pages, such as `pdftoppm`.
    PageRendering,
    /// Optical character recognition.
    Ocr,
    /// Mapped text of a word-processing document, such as Xberg for DOCX.
    DocumentText,
    /// Speech transcription with timed cues.
    Transcription,
}

impl Service {
    /// Human-readable name used in unavailable-view failures.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::PdfText => "PDF text extraction",
            Self::EmbeddedImages => "embedded image extraction",
            Self::PageRendering => "page rendering",
            Self::Ocr => "OCR",
            Self::DocumentText => "document text extraction",
            Self::Transcription => "audio transcription",
        }
    }
}

/// An extractor edge from one media type to another. The derived artifact is
/// evaluated by its own format's native views, and its evidence keeps the
/// location in the original file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Derivation {
    /// Stable name, used by extractor configuration, rule route restrictions,
    /// and the derivations a finding records.
    pub name: &'static str,
    /// Source format.
    pub from: Format,
    /// Derived format.
    pub to: Format,
    /// Host service that performs the extraction.
    pub service: Service,
    /// Applicability category for rules over the derived artifact; `None`
    /// when each derived artifact is classified during evaluation instead.
    /// OCR prose keeps the image category so image-only restrictions apply.
    pub kind: Option<InputKind>,
}

/// Every built-in derivation. Several edges may join the same pair of types,
/// such as embedded figures and rendered pages of a PDF.
pub const DERIVATIONS: &[Derivation] = &[
    Derivation {
        name: "pdf-text",
        from: Format::Pdf,
        to: Format::Text,
        service: Service::PdfText,
        kind: Some(InputKind::Prose),
    },
    Derivation {
        name: "pdf-embedded-images",
        from: Format::Pdf,
        to: Format::Image,
        service: Service::EmbeddedImages,
        kind: None,
    },
    Derivation {
        name: "pdf-rendered-pages",
        from: Format::Pdf,
        to: Format::Image,
        service: Service::PageRendering,
        kind: None,
    },
    Derivation {
        name: "docx-embedded-images",
        from: Format::Docx,
        to: Format::Image,
        service: Service::EmbeddedImages,
        kind: None,
    },
    Derivation {
        name: "docx-text",
        from: Format::Docx,
        to: Format::Text,
        service: Service::DocumentText,
        kind: Some(InputKind::Prose),
    },
    Derivation {
        name: "image-ocr",
        from: Format::Image,
        to: Format::Text,
        service: Service::Ocr,
        kind: Some(InputKind::Image),
    },
    Derivation {
        name: "audio-transcript",
        from: Format::Audio,
        to: Format::Text,
        service: Service::Transcription,
        kind: Some(InputKind::Prose),
    },
];

/// The built-in derivation with this name.
#[must_use]
pub fn derivation(name: &str) -> Option<&'static Derivation> {
    DERIVATIONS
        .iter()
        .find(|derivation| derivation.name == name)
}

/// How a rule's analysis is reached from a file: zero or more derivations,
/// then a native view of the last artifact.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    /// Derivations applied in order, starting from the file.
    pub derivations: Vec<Derivation>,
    /// Native view of the final artifact.
    pub view: View,
}

impl Route {
    /// The artifact format the view reads.
    #[must_use]
    pub fn artifact(&self, file: Format) -> Format {
        self.derivations
            .last()
            .map_or(file, |derivation| derivation.to)
    }

    /// Applicability category for rules on this route, if checked up front.
    #[must_use]
    pub fn input_kind(&self, file: Format) -> Option<InputKind> {
        match self.derivations.last() {
            Some(derivation) => derivation.kind,
            None => match self.view {
                View::Document => Some(file.definition().kind),
                View::PdfStructure => Some(InputKind::Pdf),
                View::MappedProse => Some(InputKind::Prose),
                View::Pixels => Some(InputKind::Image),
                View::WebsiteCapture => Some(InputKind::Website),
                View::Comments => Some(InputKind::Markdown),
                // The same rules read it in every format.
                View::SourceText => None,
            },
        }
    }

    /// Readable chain for messages, such as `pdf -[pdf-text]-> text: mapped-prose`.
    #[must_use]
    pub fn describe(&self, file: Format) -> String {
        let mut text = file.name().to_owned();
        for derivation in &self.derivations {
            text = format!("{text} -[{}]-> {}", derivation.name, derivation.to.name());
        }
        format!("{text}: {}", self.view.name())
    }
}

/// Longest derivation chain the router searches.
const MAX_DERIVATIONS: usize = 2;

/// A recognized source format; recognition does not imply runner support.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// Markdown input.
    Markdown,
    /// MDX input.
    Mdx,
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
    /// TOML input, which only linked-source rules read.
    Toml,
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
    /// Source code read through a bundled comment grammar.
    Code(Language),
    /// A format that a configuration's `formats` entry maps to an adapter.
    Configured(FormatId),
}

/// One `formats` entry of the configuration that produced it. Another
/// configuration can give the same value a different meaning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FormatId {
    /// Position among the entries, which are ordered by extension.
    pub(crate) index: usize,
    /// Whether the adapter supplies code comments rather than one prose view.
    pub(crate) comments: bool,
}

struct Definition {
    name: &'static str,
    extensions: &'static [&'static str],
    kind: InputKind,
    capabilities: &'static [&'static str],
    media_types: &'static [&'static str],
    views: &'static [View],
    worker: bool,
    cli: bool,
}

const DEFINITIONS: &[(Format, Definition)] = &[
    (
        Format::Markdown,
        Definition {
            name: "markdown",
            extensions: &["md", "markdown"],
            kind: InputKind::Markdown,
            capabilities: &[
                "omnicaliber/source-text@1",
                "prose",
                "omnicaliber/headings@1",
                "omnicaliber/email-addresses@1",
            ],
            media_types: &["text/markdown"],
            views: &[View::Document, View::SourceText],
            worker: true,
            cli: true,
        },
    ),
    (
        // Rules see the same document tree as for Markdown, so it shares the
        // input category.
        Format::Mdx,
        Definition {
            name: "mdx",
            extensions: &["mdx"],
            kind: InputKind::Markdown,
            capabilities: &[
                "omnicaliber/source-text@1",
                "prose",
                "omnicaliber/headings@1",
                "omnicaliber/email-addresses@1",
            ],
            media_types: &["text/mdx"],
            views: &[View::Document, View::SourceText],
            worker: true,
            cli: true,
        },
    ),
    (
        Format::Html,
        Definition {
            name: "html",
            extensions: &["html", "htm"],
            kind: InputKind::Html,
            capabilities: &[
                "omnicaliber/source-text@1",
                "prose",
                "omnicaliber/headings@1",
                "omnicaliber/email-addresses@1",
            ],
            media_types: &["text/html"],
            views: &[View::Document, View::SourceText],
            worker: true,
            cli: true,
        },
    ),
    (
        Format::Json,
        Definition {
            name: "json",
            extensions: &["json", "jsonld"],
            kind: InputKind::Structured,
            capabilities: &[
                "omnicaliber/source-text@1",
                "omnicaliber/structured-fields@1",
                "omnicaliber/structured-records@1",
            ],
            media_types: &["application/json"],
            views: &[View::Document, View::SourceText],
            worker: true,
            cli: true,
        },
    ),
    (
        Format::Yaml,
        Definition {
            name: "yaml",
            extensions: &["yaml", "yml"],
            kind: InputKind::Structured,
            capabilities: &[
                "omnicaliber/source-text@1",
                "omnicaliber/structured-fields@1",
                "omnicaliber/structured-records@1",
            ],
            media_types: &["application/yaml"],
            views: &[View::Document, View::SourceText],
            worker: true,
            cli: true,
        },
    ),
    (
        Format::Jsonl,
        Definition {
            name: "jsonl",
            extensions: &["jsonl", "ndjson"],
            kind: InputKind::Structured,
            capabilities: &["omnicaliber/source-text@1"],
            media_types: &["application/x-ndjson", "application/jsonl"],
            views: &[View::Document, View::SourceText],
            worker: true,
            cli: true,
        },
    ),
    (
        Format::Csv,
        Definition {
            name: "csv",
            extensions: &["csv"],
            kind: InputKind::Structured,
            capabilities: &["omnicaliber/source-text@1"],
            media_types: &["text/csv"],
            views: &[View::Document, View::SourceText],
            worker: true,
            cli: true,
        },
    ),
    (
        Format::Toml,
        Definition {
            name: "toml",
            extensions: &["toml"],
            kind: InputKind::Structured,
            capabilities: &["omnicaliber/source-text@1"],
            media_types: &["application/toml"],
            views: &[View::SourceText],
            worker: true,
            cli: true,
        },
    ),
    (
        Format::Pdf,
        Definition {
            name: "pdf",
            extensions: &["pdf"],
            kind: InputKind::Pdf,
            capabilities: &["omnicaliber/mapped-prose@1"],
            media_types: &["application/pdf"],
            views: &[View::PdfStructure],
            worker: true,
            cli: true,
        },
    ),
    (
        Format::Docx,
        Definition {
            name: "docx",
            extensions: &["docx"],
            kind: InputKind::Pdf,
            capabilities: &["omnicaliber/mapped-prose@1"],
            media_types: &[
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            ],
            views: &[],
            worker: true,
            cli: true,
        },
    ),
    (
        Format::Email,
        Definition {
            name: "email",
            extensions: &["eml"],
            kind: InputKind::Email,
            capabilities: &["omnicaliber/source-text@1"],
            media_types: &["message/rfc822"],
            views: &[View::Document, View::SourceText],
            worker: true,
            cli: true,
        },
    ),
    (
        Format::Svg,
        Definition {
            name: "svg",
            extensions: &["svg"],
            kind: InputKind::Svg,
            capabilities: &["omnicaliber/source-text@1"],
            media_types: &["image/svg+xml"],
            views: &[View::Document, View::SourceText],
            worker: true,
            cli: true,
        },
    ),
    (
        Format::Image,
        Definition {
            name: "image",
            extensions: &["png", "jpg", "jpeg"],
            kind: InputKind::Image,
            capabilities: &[],
            media_types: &["image/png", "image/jpeg"],
            views: &[View::Pixels],
            worker: false,
            cli: true,
        },
    ),
    (
        Format::Website,
        Definition {
            name: "website",
            extensions: &[],
            kind: InputKind::Website,
            capabilities: &[],
            media_types: &["application/vnd.omnicaliber.website-capture"],
            views: &[View::WebsiteCapture],
            worker: false,
            cli: true,
        },
    ),
    (
        Format::Text,
        Definition {
            name: "text",
            extensions: &["txt"],
            kind: InputKind::Prose,
            capabilities: &["omnicaliber/source-text@1", "omnicaliber/mapped-prose@1"],
            media_types: &["text/plain"],
            views: &[View::MappedProse, View::SourceText],
            worker: true,
            cli: true,
        },
    ),
    (
        Format::Audio,
        Definition {
            name: "audio",
            extensions: &["wav", "mp3", "m4a", "flac", "ogg"],
            kind: InputKind::Prose,
            capabilities: &["omnicaliber/mapped-prose@1"],
            media_types: &[
                "audio/wav",
                "audio/mpeg",
                "audio/mp4",
                "audio/flac",
                "audio/ogg",
            ],
            views: &[],
            worker: true,
            cli: true,
        },
    ),
];

/// Shared by every bundled language, which supplies its own name and extensions.
const CODE: Definition = Definition {
    name: "code",
    extensions: &[],
    kind: InputKind::Markdown,
    capabilities: &[
        "omnicaliber/source-text@1",
        "prose",
        "omnicaliber/code-comments@1",
    ],
    media_types: &[],
    views: &[View::Comments, View::SourceText],
    worker: true,
    cli: true,
};

const ADAPTED_PROSE: Definition = Definition {
    name: "custom",
    extensions: &[],
    kind: InputKind::Prose,
    capabilities: &["omnicaliber/source-text@1", "prose"],
    media_types: &[],
    views: &[View::MappedProse, View::SourceText],
    worker: true,
    cli: true,
};

const ADAPTED_COMMENTS: Definition = Definition {
    name: "custom",
    ..CODE
};

impl Format {
    /// All built-in formats, including formats without a file extension.
    pub fn all() -> impl Iterator<Item = Self> {
        DEFINITIONS
            .iter()
            .map(|(format, _)| *format)
            .chain(Language::ALL.into_iter().map(Self::Code))
    }

    fn definition(self) -> &'static Definition {
        match self {
            Self::Code(_) => &CODE,
            Self::Configured(FormatId { comments: true, .. }) => &ADAPTED_COMMENTS,
            Self::Configured(_) => &ADAPTED_PROSE,
            registered => DEFINITIONS
                .iter()
                .find(|(format, _)| *format == registered)
                .map_or_else(
                    || unreachable!("every other format is registered"),
                    |(_, definition)| definition,
                ),
        }
    }

    /// The format `check` reads a file as when no `formats` entry applies: the
    /// named one, or the one its extension selects. Standard input has no `path`
    /// to go by, so it reads as Markdown.
    ///
    /// # Errors
    /// Reports a name that isn't a format the CLI can load, and a file whose
    /// extension is missing or unknown. Guessing a format could skip text that
    /// the guessed syntax excludes and still report a clean file.
    pub fn select(named: Option<&str>, path: Option<&Path>) -> Result<Self, String> {
        match (named, path) {
            (Some(name), _) => Self::from_name(name)
                .filter(|format| format.cli_supported())
                .ok_or_else(|| {
                    let known: Vec<_> = Self::all()
                        .filter(|format| format.cli_supported())
                        .map(Self::name)
                        .collect();
                    format!(
                        "unknown format {name:?}; use {}, or an extension from `formats`",
                        known.join(", ")
                    )
                }),
            (None, None) => Ok(Self::Markdown),
            (None, Some(path)) => Self::from_path(path)
                .filter(|format| format.cli_supported())
                .ok_or_else(|| {
                    let choose = "choose `--format markdown` or `--format text` on the command \
                                  line, or `format` in the SDK";
                    match path.extension() {
                        None => format!("no file extension to select a format; {choose}"),
                        Some(extension) => format!(
                            "unknown file extension `.{}`; {choose}, or map the extension with a \
                             `formats` entry",
                            extension.to_string_lossy()
                        ),
                    }
                }),
        }
    }

    /// Recognize an ASCII-case-insensitive extension without its leading dot.
    #[must_use]
    pub fn from_extension(extension: &str) -> Option<Self> {
        DEFINITIONS
            .iter()
            .find(|(_, definition)| {
                definition
                    .extensions
                    .iter()
                    .any(|known| known.eq_ignore_ascii_case(extension))
            })
            .map(|(format, _)| *format)
            .or_else(|| Language::from_extension(extension).map(Self::Code))
    }

    /// Recognize a path, including TypeScript declaration suffixes.
    #[must_use]
    pub fn from_path(path: impl AsRef<Path>) -> Option<Self> {
        if path
            .as_ref()
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .is_some_and(|name| name.ends_with(".py.lock"))
        {
            return Some(Self::Toml);
        }
        Language::from_path(&path)
            .map(Self::Code)
            .or_else(|| Self::from_extension(path.as_ref().extension()?.to_str()?))
    }

    /// Resolve a canonical format name or extension alias.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::all()
            .find(|format| format.name().eq_ignore_ascii_case(name))
            .or_else(|| Self::from_extension(name))
    }

    /// Canonical format name, independent of filename aliases.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Code(language) => language.name(),
            _ => self.definition().name,
        }
    }

    /// Every filename extension recognized for this format.
    #[must_use]
    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Code(language) => language.extensions(),
            _ => self.definition().extensions,
        }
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

    /// The derivation that extracts this format's text, such as `pdf-text`.
    #[must_use]
    pub fn text_derivation(self) -> Option<&'static Derivation> {
        self.derivations()
            .find(|derivation| derivation.to == Self::Text)
    }

    /// IANA media types, canonical first. Source code and configured formats
    /// have none.
    #[must_use]
    pub fn media_types(self) -> &'static [&'static str] {
        self.definition().media_types
    }

    /// Recognize a media type, ignoring ASCII case and parameters.
    #[must_use]
    pub fn from_media_type(media_type: &str) -> Option<Self> {
        let essence = media_type.split(';').next().unwrap_or_default().trim();
        DEFINITIONS
            .iter()
            .find(|(_, definition)| {
                definition
                    .media_types
                    .iter()
                    .any(|known| known.eq_ignore_ascii_case(essence))
            })
            .map(|(format, _)| *format)
    }

    /// Views of this format's own content, whether a file or derived.
    #[must_use]
    pub fn views(self) -> &'static [View] {
        self.definition().views
    }

    /// Derivations that start from this format, in preference order.
    pub fn derivations(self) -> impl Iterator<Item = &'static Derivation> {
        DERIVATIONS
            .iter()
            .filter(move |derivation| derivation.from == self)
    }

    /// The default route from a file of this format to `analysis`: the
    /// shortest, then the earliest in table order.
    #[must_use]
    pub fn route(self, analysis: Analysis) -> Option<Route> {
        self.all_routes(analysis).into_iter().next()
    }

    /// Every route to `analysis` that uses only the `accepted` derivations,
    /// shortest first. A native view needs no derivation, so it always counts.
    #[must_use]
    pub fn routes(self, analysis: Analysis, accepted: &[&str]) -> Vec<Route> {
        self.all_routes(analysis)
            .into_iter()
            .filter(|route| {
                route
                    .derivations
                    .iter()
                    .all(|derivation| accepted.contains(&derivation.name))
            })
            .collect()
    }

    /// Routes to `analysis` of at most [`MAX_DERIVATIONS`] steps, shortest
    /// first and in table order within a length.
    fn all_routes(self, analysis: Analysis) -> Vec<Route> {
        let mut routes = Vec::new();
        let mut chains: Vec<Vec<Derivation>> = vec![Vec::new()];
        for _ in 0..=MAX_DERIVATIONS {
            for chain in &chains {
                let artifact = chain.last().map_or(self, |derivation| derivation.to);
                for view in artifact.views() {
                    let derived = !chain.is_empty();
                    if derived && *view == View::SourceText {
                        continue;
                    }
                    if view.analyses(artifact).contains(&analysis) {
                        routes.push(Route {
                            derivations: chain.clone(),
                            view: *view,
                        });
                    }
                }
            }
            chains = chains
                .iter()
                .flat_map(|chain| {
                    let artifact = chain.last().map_or(self, |derivation| derivation.to);
                    artifact
                        .derivations()
                        // Never derive a type already on the chain.
                        .filter(|next| {
                            next.to != self && !chain.iter().any(|step| step.to == next.to)
                        })
                        .map(|next| [chain.as_slice(), &[*next]].concat())
                })
                .collect();
        }
        routes
    }

    /// Whether a host loads this input as a captured directory, not file bytes.
    #[must_use]
    pub fn is_capture(self) -> bool {
        self.views() == [View::WebsiteCapture]
    }

    /// Whether the file is UTF-8 text whose findings cite its own bytes. Only
    /// these inputs support baselines, editor buffers, and the linked-source
    /// stage. Built-in rules offer no fixes on comments or on adapter output, so
    /// only worker rules can fix those files.
    #[must_use]
    pub fn is_text(self) -> bool {
        self.views().contains(&View::SourceText)
    }

    /// Whether directory and glob arguments pick up this format's files.
    /// `.txt` files must be named, because many hold data, such as
    /// `requirements.txt`.
    #[must_use]
    pub fn discovered(self) -> bool {
        self.cli_supported() && self != Self::Text
    }

    /// Whether the CLI can load this format directly.
    #[must_use]
    pub fn cli_supported(self) -> bool {
        self.definition().cli
    }
}
