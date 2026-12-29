//! Node-API projection of the borrowed Rust document tree.
use napi_derive::napi;
use omnicaliber_core::artifacts::markdown::{
    Document, FrequencyPolicy, NodeKind, ProseView, TextIndex,
};
use omnicaliber_core::artifacts::text::SourceSnapshot;

#[derive(Clone)]
#[napi(object)]
pub struct Node {
    pub kind: String,
    pub start: u32,
    pub end: u32,
    pub parent: Option<u32>,
    pub text: Option<String>,
}

/// Parse CommonMark into source-backed node records.
///
/// # Errors
/// Returns an error if the source length, span, or node ID exceeds u32.
#[napi]
#[allow(clippy::needless_pass_by_value)] // Node-API converts JS input to an owned UTF-8 string.
pub fn parse(source: String) -> napi::Result<Vec<Node>> {
    // Node-API numeric spans are u32. Reject oversized input instead of truncating.
    u32::try_from(source.len()).map_err(|_| napi::Error::from_reason("source exceeds 4 GiB"))?;
    nodes(&Document::parse(&source))
}

fn nodes(document: &Document<'_>) -> napi::Result<Vec<Node>> {
    document
        .nodes()
        .iter()
        .map(|node| {
            let (kind, text) = match node.kind() {
                NodeKind::Document => ("document", None),
                NodeKind::Paragraph => ("paragraph", None),
                NodeKind::Heading(_) => ("heading", None),
                NodeKind::BlockQuote => ("block_quote", None),
                NodeKind::List(_) => ("list", None),
                NodeKind::Item => ("item", None),
                NodeKind::CodeBlock(_) => ("code_block", None),
                NodeKind::Table => ("table", None),
                NodeKind::TableHead => ("table_head", None),
                NodeKind::TableRow => ("table_row", None),
                NodeKind::TableCell => ("table_cell", None),
                NodeKind::HtmlBlock => ("html_block", None),
                NodeKind::FootnoteDefinition(_) => ("footnote_definition", None),
                NodeKind::FootnoteReference(_) => ("footnote_reference", None),
                NodeKind::Emphasis => ("emphasis", None),
                NodeKind::Strong => ("strong", None),
                NodeKind::Link(_) => ("link", None),
                NodeKind::Image(_) => ("image", None),
                NodeKind::Text(value) => ("text", Some(value.to_string())),
                NodeKind::Code(value) => ("code", Some(value.to_string())),
                NodeKind::Html(value) => ("html", Some(value.to_string())),
                NodeKind::InlineHtml(value) => ("inline_html", Some(value.to_string())),
                NodeKind::SoftBreak => ("soft_break", None),
                NodeKind::HardBreak => ("hard_break", None),
                NodeKind::ThematicBreak => ("thematic_break", None),
                NodeKind::JsxBlock(_) => ("jsx_block", None),
                NodeKind::InlineJsx(_) => ("inline_jsx", None),
                NodeKind::ExpressionBlock(value) => ("expression_block", Some(value.to_string())),
                NodeKind::InlineExpression(value) => ("inline_expression", Some(value.to_string())),
                NodeKind::Esm(value) => ("esm", Some(value.to_string())),
            };
            Ok(Node {
                kind: kind.to_owned(),
                start: u32::try_from(node.span().start)
                    .map_err(|_| napi::Error::from_reason("span exceeds u32"))?,
                end: u32::try_from(node.span().end)
                    .map_err(|_| napi::Error::from_reason("span exceeds u32"))?,
                parent: node
                    .parent()
                    .map(u32::try_from)
                    .transpose()
                    .map_err(|_| napi::Error::from_reason("node ID exceeds u32"))?,
                text,
            })
        })
        .collect()
}

#[napi]
pub struct Snapshot {
    nodes: Vec<Node>,
    prose: ProseView,
    source: SourceSnapshot,
}

fn error(error: impl std::fmt::Display) -> napi::Error {
    napi::Error::from_reason(error.to_string())
}

fn pair(range: std::ops::Range<usize>) -> napi::Result<Vec<u32>> {
    Ok(vec![
        u32::try_from(range.start).map_err(error)?,
        u32::try_from(range.end).map_err(error)?,
    ])
}

#[napi(object)]
pub struct SourceLocation {
    pub line: u32,
    pub column: u32,
    pub context: String,
    pub prefix: String,
    pub source_text: String,
}

fn source_offset(value: f64) -> napi::Result<usize> {
    if !value.is_finite() || value.fract() != 0.0 || value < 0.0 || value > f64::from(u32::MAX) {
        return Err(error("source offset must be an integer within u32"));
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Ok(value as usize)
}

#[napi(object)]
pub struct Evaluation {
    pub words: u32,
    pub rate: f64,
    pub exceeded: bool,
    pub ranges: Vec<Vec<u32>>,
}

#[napi]
impl Snapshot {
    #[napi(constructor)]
    /// Parse once and retain prose measurements.
    ///
    /// # Errors
    /// Rejects sources or node indexes exceeding u32.
    #[allow(clippy::needless_pass_by_value)] // Node-API owns converted strings.
    pub fn new(source: String) -> napi::Result<Self> {
        u32::try_from(source.len()).map_err(|_| error("source exceeds 4 GiB"))?;
        let document = Document::parse(&source);
        Ok(Self {
            nodes: nodes(&document)?,
            prose: document.prose(),
            source: SourceSnapshot::new(source),
        })
    }
    #[napi]
    /// Recover exact original spelling.
    ///
    /// # Errors
    /// Rejects invalid integers, ranges, and UTF-8 boundaries.
    pub fn source_text(&self, start: f64, end: f64) -> napi::Result<String> {
        self.source
            .source_text(source_offset(start)?..source_offset(end)?)
            .map(str::to_owned)
            .ok_or_else(|| error("invalid original-source span or UTF-8 boundary"))
    }

    #[napi]
    /// Locate a span in the retained original source.
    ///
    /// # Errors
    /// Rejects invalid spans and coordinates exceeding u32.
    pub fn location(&self, start: f64, end: f64) -> napi::Result<SourceLocation> {
        let location = self
            .source
            .location(source_offset(start)?..source_offset(end)?)
            .ok_or_else(|| error("invalid original-source span or UTF-8 boundary"))?;
        Ok(SourceLocation {
            line: u32::try_from(location.position.line).map_err(error)?,
            column: u32::try_from(location.position.column).map_err(error)?,
            context: location.context.to_owned(),
            prefix: location.prefix.to_owned(),
            source_text: location.source_text.to_owned(),
        })
    }

    #[napi(getter)]
    #[must_use]
    pub fn nodes(&self) -> Vec<Node> {
        self.nodes.clone()
    }
    #[napi(getter)]
    #[must_use]
    pub fn text(&self) -> String {
        self.prose.text().to_owned()
    }
    #[napi(getter)]
    /// Return the cached word count.
    ///
    /// # Errors
    /// Rejects counts exceeding u32.
    pub fn words(&self) -> napi::Result<u32> {
        u32::try_from(self.prose.words()).map_err(error)
    }
    #[napi]
    /// Search decoded literal text.
    ///
    /// # Errors
    /// Rejects empty patterns and offsets exceeding u32.
    #[allow(clippy::needless_pass_by_value)] // Node-API owns converted strings.
    pub fn find_literal(&self, pattern: String) -> napi::Result<Vec<Vec<u32>>> {
        self.prose
            .find(&pattern)
            .map_err(error)?
            .into_iter()
            .map(|m| pair(m.text))
            .collect()
    }
    #[napi]
    /// Convert UTF-16 indexes to prose byte offsets.
    ///
    /// # Errors
    /// Rejects invalid indexes or offsets exceeding u32.
    pub fn text_range(&self, start: u32, end: u32) -> napi::Result<Vec<u32>> {
        pair(
            self.prose
                .text_range(start as usize..end as usize, TextIndex::Utf16)
                .map_err(error)?,
        )
    }
    #[napi]
    /// Map prose bytes to original source fragments.
    ///
    /// # Errors
    /// Rejects invalid ranges and offsets exceeding u32.
    pub fn spans(&self, start: u32, end: u32) -> napi::Result<Vec<Vec<u32>>> {
        self.prose
            .occurrence(start as usize..end as usize)
            .map_err(error)?
            .spans
            .into_iter()
            .map(pair)
            .collect()
    }
    #[napi]
    /// Evaluate custom matches with shared frequency semantics.
    ///
    /// # Errors
    /// Rejects invalid ranges, policy values, and offsets exceeding u32.
    pub fn evaluate(
        &self,
        ranges: Vec<Vec<u32>>,
        per: f64,
        maximum: f64,
    ) -> napi::Result<Evaluation> {
        let policy = FrequencyPolicy::new(per, maximum).map_err(error)?;
        let ranges = ranges
            .into_iter()
            .map(|range| match range.as_slice() {
                [start, end] => Ok(*start as usize..*end as usize),
                _ => Err(error("range must contain two offsets")),
            })
            .collect::<napi::Result<Vec<_>>>()?;
        let result = self.prose.frequency(ranges, policy).map_err(error)?;
        Ok(Evaluation {
            words: u32::try_from(result.words).map_err(error)?,
            rate: result.rate,
            exceeded: result.exceeded,
            ranges: result
                .occurrences
                .into_iter()
                .map(|m| pair(m.text))
                .collect::<napi::Result<_>>()?,
        })
    }
}

/// Validate a frequency policy.
///
/// # Errors
/// Rejects invalid scales and maxima.
#[napi]
pub fn validate_frequency(per: f64, maximum: f64) -> napi::Result<()> {
    FrequencyPolicy::new(per, maximum)
        .map(|_| ())
        .map_err(error)
}

/// Apply shared Rust baseline and completion policy to captured SDK callbacks.
///
/// # Errors
/// Rejects malformed callback results and invalid baseline input.
#[napi]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Node-API owns converted strings"
)]
pub fn finish_run(
    request: String,
    baseline: Option<String>,
    generate: bool,
) -> napi::Result<String> {
    omnicaliber_core::execution::sdk::finish_json_with_registry(
        &rule_registry().map_err(napi::Error::from_reason)?,
        &request,
        baseline.as_deref(),
        generate,
    )
    .map_err(napi::Error::from_reason)
}

/// Check one file's bytes with a configuration through core's view entry
/// point and finalize the run. `format` is inferred from `path` when absent.
///
/// # Errors
/// Returns an error for an unknown format, invalid configuration, a relative
/// configuration directory, or a rule the format can't reach.
#[napi]
#[allow(
    clippy::needless_pass_by_value,
    clippy::too_many_arguments,
    reason = "Node-API owns converted values; mirrors the wrapper's options"
)]
pub fn check_file(
    data: napi::bindgen_prelude::Buffer,
    config: String,
    config_dir: String,
    path: String,
    format: Option<String>,
    baseline: Option<String>,
    generate: bool,
    allow_config_commands: bool,
) -> napi::Result<String> {
    use omnicaliber_core::extractors::ConfiguredPrograms;
    let programs = if allow_config_commands {
        ConfiguredPrograms::Allowed
    } else {
        ConfiguredPrograms::Blocked {
            hint: "pass allowConfigCommands: true if you trust the configuration",
        }
    };
    omnicaliber_core::execution::sdk::check_file_json(
        &rule_registry().map_err(napi::Error::from_reason)?,
        &omnicaliber_core::execution::sdk::FileCheck {
            data: &data,
            format: format.as_deref(),
            config: &config,
            config_dir: std::path::Path::new(&config_dir),
            path: &path,
            programs,
        },
        baseline.as_deref(),
        generate,
    )
    .map_err(napi::Error::from_reason)
}

/// Compare exact decimal spellings using the shared scalar contract.
///
/// # Errors
/// Rejects invalid or oversized decimal inputs.
#[napi]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Node-API owns converted strings"
)]
pub fn compare_decimal(left: String, right: String) -> napi::Result<i32> {
    omnicaliber_core::artifacts::structured::compare_decimal(&left, &right)
        .map(|ordering| ordering as i32)
        .map_err(error)
}

/// Compare strict Gregorian dates using the shared scalar contract.
///
/// # Errors
/// Rejects invalid dates and years outside 0001 through 9999.
#[napi]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Node-API owns converted strings"
)]
pub fn compare_dates(left: String, right: String) -> napi::Result<i32> {
    omnicaliber_core::artifacts::structured::compare_dates(&left, &right)
        .map(|ordering| ordering as i32)
        .map_err(error)
}

/// Search an explicit approved corpus and return its source-bound JSON evidence.
/// # Errors
/// Rejects invalid sources, authority, queries, or result limits.
#[napi]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Node-API owns converted strings"
)]
pub fn search_corpus(sources_json: String, query: String, limit: u32) -> napi::Result<String> {
    omnicaliber_core::retrieval::search_json(&sources_json, &query, limit as usize).map_err(error)
}

/// Select complete sections and parent qualifications using shared Rust expansion.
/// # Errors
/// Rejects invalid corpora and unknown or duplicate section IDs.
#[napi]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Node-API owns converted strings"
)]
pub fn select_corpus(sources_json: String, passages: Vec<u32>) -> napi::Result<String> {
    let ids: Vec<_> = passages.into_iter().map(|id| id as usize).collect();
    omnicaliber_core::retrieval::select_json(&sources_json, &ids).map_err(error)
}

fn rule_registry() -> Result<omnicaliber_core::rule_definition::Registry, String> {
    static REGISTRY: std::sync::OnceLock<
        Result<omnicaliber_core::rule_definition::Registry, String>,
    > = std::sync::OnceLock::new();
    REGISTRY
        .get_or_init(|| {
            omnicaliber_core::rule_definition::Registry::new(
                omnicaliber_core::rules::suite()
                    .into_iter()
                    .chain(rules_standard::suite())
                    .chain(rules_engineering::suite())
                    .chain(rules_contrib::suite())
                    .chain(rules_unslop::suite()),
            )
        })
        .clone()
}

#[cfg(test)]
mod composition_tests {
    #[test]
    fn host_exposes_its_complete_declared_catalog() -> Result<(), String> {
        let registry = super::rule_registry()?;
        let expected: serde_json::Value =
            serde_json::from_str(include_str!("../../../schemas/rules-native.json"))
                .map_err(|error| error.to_string())?;
        let expected: std::collections::BTreeSet<_> = expected
            .as_array()
            .ok_or("catalog must be an array")?
            .iter()
            .map(|entry| entry["id"].as_str().ok_or("catalog identity missing"))
            .collect::<Result<_, _>>()?;
        let actual: std::collections::BTreeSet<_> = registry
            .definitions()
            .map(|descriptor| descriptor.metadata().id())
            .collect();
        assert_eq!(actual, expected);
        Ok(())
    }
}

/// List composed metadata and schemas without constructing evaluators.
///
/// # Errors
/// Reports an invalid host composition.
#[napi]
pub fn rule_catalog() -> napi::Result<String> {
    Ok(rule_registry().map_err(error)?.catalog().to_string())
}

/// Evaluate a batch of ordering checks on one trace.
///
/// # Errors
/// Returns an error for an invalid batch.
#[napi]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Node-API supplies an owned string"
)]
pub fn evaluate_ordering(input: String) -> napi::Result<String> {
    omnicaliber_core::ordering::evaluate_ordering(&input).map_err(error)
}
