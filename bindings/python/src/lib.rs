//! Owned Python projections of the borrowed Rust document tree.
use omnicaliber_core::artifacts::markdown::{
    Document, FrequencyPolicy, NodeKind, ProseView, TextIndex,
};
use omnicaliber_core::artifacts::text::SourceSnapshot;
use pyo3::prelude::*;

#[derive(Clone)]
#[pyclass(frozen, get_all, module = "omnicaliber._native")]
struct Node {
    kind: &'static str,
    start: usize,
    end: usize,
    parent: Option<usize>,
    text: Option<String>,
}

#[pyfunction]
fn parse(source: &str) -> Vec<Node> {
    nodes(&Document::parse(source))
}

fn nodes(document: &Document<'_>) -> Vec<Node> {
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
            Node {
                kind,
                start: node.span().start,
                end: node.span().end,
                parent: node.parent(),
                text,
            }
        })
        .collect()
}

#[pymodule]
#[pyo3(name = "_native")]
fn native(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_function(wrap_pyfunction!(rule_catalog, module)?)?;
    module.add_function(wrap_pyfunction!(search_corpus, module)?)?;
    module.add_function(wrap_pyfunction!(select_corpus, module)?)?;
    module.add_function(wrap_pyfunction!(evaluate_ordering, module)?)?;
    module.add_function(wrap_pyfunction!(compare_decimal, module)?)?;
    module.add_function(wrap_pyfunction!(compare_dates, module)?)?;
    module.add_function(wrap_pyfunction!(finish_run, module)?)?;
    module.add_function(wrap_pyfunction!(check_file, module)?)?;
    module.add_class::<Node>()?;
    module.add_class::<Snapshot>()?;
    module.add_class::<Evaluation>()?;
    module.add_function(wrap_pyfunction!(validate_frequency, module)?)?;
    module.add_function(wrap_pyfunction!(parse, module)?)
}

#[pyclass(frozen, module = "omnicaliber._native")]
struct Snapshot {
    nodes: Vec<Node>,
    prose: ProseView,
    source: SourceSnapshot,
}

fn value_error(error: impl std::fmt::Display) -> PyErr {
    pyo3::exceptions::PyValueError::new_err(error.to_string())
}

#[pyclass(frozen, get_all, module = "omnicaliber._native")]
struct Evaluation {
    words: usize,
    rate: f64,
    exceeded: bool,
    ranges: Vec<(usize, usize)>,
}

#[pymethods]
impl Snapshot {
    #[new]
    fn new(source: &str) -> Self {
        let document = Document::parse(source);
        Self {
            nodes: nodes(&document),
            prose: document.prose(),
            source: SourceSnapshot::new(source.to_owned()),
        }
    }
    fn source_text(&self, start: &Bound<'_, PyAny>, end: &Bound<'_, PyAny>) -> PyResult<String> {
        let span = start.extract::<usize>().map_err(value_error)?
            ..end.extract::<usize>().map_err(value_error)?;
        self.source
            .source_text(span)
            .map(str::to_owned)
            .ok_or_else(|| value_error("invalid original-source span or UTF-8 boundary"))
    }
    fn location(
        &self,
        start: &Bound<'_, PyAny>,
        end: &Bound<'_, PyAny>,
    ) -> PyResult<(usize, usize, String, String, String)> {
        let span = start.extract::<usize>().map_err(value_error)?
            ..end.extract::<usize>().map_err(value_error)?;
        let location = self
            .source
            .location(span)
            .ok_or_else(|| value_error("invalid original-source span or UTF-8 boundary"))?;
        Ok((
            location.position.line,
            location.position.column,
            location.context.to_owned(),
            location.prefix.to_owned(),
            location.source_text.to_owned(),
        ))
    }
    #[getter]
    fn nodes(&self) -> Vec<Node> {
        self.nodes.clone()
    }
    #[getter]
    fn text(&self) -> &str {
        self.prose.text()
    }
    #[getter]
    fn words(&self) -> usize {
        self.prose.words()
    }
    fn find(&self, pattern: &str) -> PyResult<Vec<(usize, usize)>> {
        Ok(self
            .prose
            .find(pattern)
            .map_err(value_error)?
            .into_iter()
            .map(|m| (m.text.start, m.text.end))
            .collect())
    }
    fn text_range(&self, start: usize, end: usize) -> PyResult<(usize, usize)> {
        let range = self
            .prose
            .text_range(start..end, TextIndex::Scalar)
            .map_err(value_error)?;
        Ok((range.start, range.end))
    }
    fn spans(&self, start: usize, end: usize) -> PyResult<Vec<(usize, usize)>> {
        Ok(self
            .prose
            .occurrence(start..end)
            .map_err(value_error)?
            .spans
            .into_iter()
            .map(|span| (span.start, span.end))
            .collect())
    }
    fn evaluate(
        &self,
        ranges: Vec<(usize, usize)>,
        per: f64,
        maximum: f64,
    ) -> PyResult<Evaluation> {
        let policy = FrequencyPolicy::new(per, maximum).map_err(value_error)?;
        let result = self
            .prose
            .frequency(ranges.into_iter().map(|(s, e)| s..e), policy)
            .map_err(value_error)?;
        Ok(Evaluation {
            words: result.words,
            rate: result.rate,
            exceeded: result.exceeded,
            ranges: result
                .occurrences
                .into_iter()
                .map(|m| (m.text.start, m.text.end))
                .collect(),
        })
    }
}

#[pyfunction]
fn validate_frequency(per: f64, maximum: f64) -> PyResult<()> {
    FrequencyPolicy::new(per, maximum)
        .map(|_| ())
        .map_err(value_error)
}

#[pyfunction]
#[pyo3(signature = (request, baseline=None, generate=false))]
fn finish_run(request: &str, baseline: Option<&str>, generate: bool) -> PyResult<String> {
    omnicaliber_core::execution::sdk::finish_json_with_registry(
        &rule_registry().map_err(value_error)?,
        request,
        baseline,
        generate,
    )
    .map_err(value_error)
}

#[pyfunction]
#[pyo3(signature = (data, config, config_dir, path, format=None, baseline=None, generate=false, allow_config_commands=false))]
#[allow(
    clippy::too_many_arguments,
    clippy::needless_pass_by_value,
    reason = "mirrors the Python keyword arguments; PyO3 converts the path to an owned value"
)]
fn check_file(
    py: Python<'_>,
    data: &[u8],
    config: &str,
    config_dir: std::path::PathBuf,
    path: &str,
    format: Option<&str>,
    baseline: Option<&str>,
    generate: bool,
    allow_config_commands: bool,
) -> PyResult<String> {
    use omnicaliber_core::extractors::ConfiguredPrograms;
    let registry = rule_registry().map_err(value_error)?;
    let programs = if allow_config_commands {
        ConfiguredPrograms::Allowed
    } else {
        ConfiguredPrograms::Blocked {
            hint: "pass allow_config_commands=True if you trust the configuration",
        }
    };
    // Extractor subprocesses can run for seconds; let other threads proceed.
    py.detach(|| {
        omnicaliber_core::execution::sdk::check_file_json(
            &registry,
            &omnicaliber_core::execution::sdk::FileCheck {
                data,
                format,
                config,
                config_dir: &config_dir,
                path,
                programs,
            },
            baseline,
            generate,
        )
    })
    .map_err(value_error)
}

#[pyfunction]
fn compare_decimal(left: &str, right: &str) -> PyResult<i32> {
    omnicaliber_core::artifacts::structured::compare_decimal(left, right)
        .map(|ordering| ordering as i32)
        .map_err(value_error)
}

#[pyfunction]
fn compare_dates(left: &str, right: &str) -> PyResult<i32> {
    omnicaliber_core::artifacts::structured::compare_dates(left, right)
        .map(|ordering| ordering as i32)
        .map_err(value_error)
}

#[pyfunction]
fn search_corpus(sources_json: &str, query: &str, limit: usize) -> PyResult<String> {
    omnicaliber_core::retrieval::search_json(sources_json, query, limit).map_err(value_error)
}

#[pyfunction]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Python conversion owns the ID list"
)]
fn select_corpus(sources_json: &str, passages: Vec<usize>) -> PyResult<String> {
    omnicaliber_core::retrieval::select_json(sources_json, &passages).map_err(value_error)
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

#[pyfunction]
fn rule_catalog() -> PyResult<String> {
    Ok(rule_registry().map_err(value_error)?.catalog().to_string())
}

#[pyfunction]
fn evaluate_ordering(input: &str) -> PyResult<String> {
    omnicaliber_core::ordering::evaluate_ordering(input).map_err(value_error)
}
