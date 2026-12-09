//! Owned Python projections of the borrowed Rust document tree.
use omnicaliber_core::artifacts::text::{ProseArtifact, SourceComment, SourceSnapshot, TextSource};
use omnicaliber_core::{Document, FrequencyPolicy, NodeKind, ProseView, TextIndex};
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
                NodeKind::HtmlBlock => ("html_block", None),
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
    module.add_function(wrap_pyfunction!(compare_decimal, module)?)?;
    module.add_function(wrap_pyfunction!(compare_dates, module)?)?;
    module.add_function(wrap_pyfunction!(finish_run, module)?)?;
    module.add_class::<Node>()?;
    module.add_class::<Snapshot>()?;
    module.add_class::<Evaluation>()?;
    module.add_class::<RuleFinding>()?;
    module.add_class::<RuleFrequency>()?;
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
    #[pyo3(signature = (maximum=None))]
    fn em_dash_findings(&self, maximum: Option<f64>) -> PyResult<Vec<RuleFinding>> {
        let registry = rule_registry().map_err(value_error)?;
        let (id, options) = maximum.map_or_else(
            || ("omnicaliber/no-em-dash", serde_json::json!({})),
            |maximum| {
                (
                    "omnicaliber/em-dash-frequency",
                    serde_json::json!({"max_per_1000_words": maximum}),
                )
            },
        );
        let rule = registry.configure(id, options).map_err(value_error)?;
        let findings = omnicaliber_core::rules::lint_prose(self, &[rule]).map_err(value_error)?;
        Ok(findings
            .into_iter()
            .map(|finding| RuleFinding {
                rule_id: finding.rule_id.to_string(),
                message: finding.message,
                start: finding.span.start,
                end: finding.span.end,
                frequency: finding.frequency.map(|frequency| RuleFrequency {
                    words: frequency.words,
                    rate: frequency.rate,
                    maximum: frequency.policy.maximum(),
                    spans: frequency
                        .occurrences
                        .into_iter()
                        .map(|occurrence| (occurrence.spans[0].start, occurrence.spans[0].end))
                        .collect(),
                }),
            })
            .collect())
    }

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

impl TextSource for Snapshot {
    fn source(&self) -> &str {
        self.source.source()
    }
}

impl ProseArtifact for Snapshot {
    fn prose(&self) -> ProseView {
        self.prose.clone()
    }

    // Native SDK callbacks do not interpret inline suppression directives.
    fn comments(&self) -> Vec<SourceComment> {
        Vec::new()
    }
}

#[pyclass(frozen, get_all, module = "omnicaliber._native")]
struct RuleFinding {
    rule_id: String,
    message: String,
    start: usize,
    end: usize,
    frequency: Option<RuleFrequency>,
}

#[derive(Clone)]
#[pyclass(frozen, get_all, module = "omnicaliber._native")]
struct RuleFrequency {
    words: usize,
    rate: f64,
    maximum: f64,
    spans: Vec<(usize, usize)>,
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
