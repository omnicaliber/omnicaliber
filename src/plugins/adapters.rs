//! Worker-specific adaptation; pure mappings remain in `artifacts::prose`.
use super::{Cancellation, Host, Worker, local_name, protocol, requests};
use crate::artifacts::{
    evidence::Snapshot,
    markdown::{FrontMatterNode, FrontMatterValue, front_matter as yaml},
    prose::{ProseBuilder, ProseView},
    structured::{LocationBudget, parse_json_parts, yaml_to_json},
    text::ProseArtifact,
};
use crate::config::plugins::Selection;
use crate::formats::Format;
// Wire types are generated from the versioned schema; see ADR 0009.
use super::protocol::{Adapted, Checked, Finding};
use serde_json::{Value, json};
use std::path::Path;

pub(crate) struct WorkerResult<T> {
    pub findings: Vec<Result<T, String>>,
    pub dependencies: Option<protocol::DependencyDeclaration>,
    pub targets_examined: Option<u32>,
}

// Validate separately so a bad count can't discard valid findings.
pub(super) fn take_count(result: &mut Value, errors: &mut Vec<String>) -> Option<u32> {
    let value = result.as_object_mut()?.remove("targets_examined")?;
    if let Ok(count) = serde_json::from_value(value) {
        Some(count)
    } else {
        errors.push("targets_examined must be an integer from 0 to 4294967295".into());
        None
    }
}

#[test]
fn only_unsigned_integer_counts_are_evidence() {
    for invalid in [
        json!(null),
        json!(true),
        json!("2"),
        json!(1.5),
        json!(-1),
        json!(4_294_967_296_u64),
    ] {
        let mut errors = Vec::new();
        assert_eq!(
            take_count(&mut json!({"targets_examined": invalid}), &mut errors),
            None
        );
        assert_eq!(errors.len(), 1);
    }
    let mut errors = Vec::new();
    assert_eq!(take_count(&mut json!({}), &mut errors), None);
    assert_eq!(
        take_count(&mut json!({"targets_examined": u32::MAX}), &mut errors),
        Some(u32::MAX)
    );
    assert_eq!(errors, Vec::<String>::new());
}

impl Host {
    pub(super) fn data_format(&self, path: &Path) -> Option<Format> {
        Format::from_extension(&self.extension(path))
            .filter(|format| matches!(format, Format::Yaml | Format::Json))
    }

    pub(crate) fn data(&self, path: &Path, source: &str) -> Result<protocol::ParsedData, String> {
        let mut locations = Vec::new();
        let value = match self.data_format(path) {
            Some(Format::Json) => {
                let (value, entries) = parse_json_parts(source)?;
                let mut ordered: Vec<_> = entries.into_iter().collect();
                ordered.sort_unstable_by_key(|(_, at)| at.value.start);
                for (pointer, at) in ordered {
                    let token = &source[at.value.clone()];
                    if is_integer(token)
                        && token.parse::<i64>().is_err()
                        && token.parse::<u64>().is_err()
                    {
                        return Err(format!(
                            "data field {pointer}: the integer doesn't fit in 64 bits"
                        ));
                    }
                    let scalar = !matches!(source.as_bytes()[at.value.start], b'[' | b'{');
                    locations.push(protocol::DataLocation {
                        pointer,
                        key: at.key.map(span),
                        value: scalar.then(|| span(at.value)),
                    });
                }
                value
            }
            Some(Format::Yaml) => {
                let mut root = yaml::load_file(source)
                    .map_err(|error| error.in_file(source))?
                    .unwrap_or(FrontMatterNode {
                        span: 0..0,
                        value: FrontMatterValue::Null,
                    });
                yaml::trim(&mut root, source);
                locations.push(protocol::DataLocation {
                    pointer: String::new(),
                    key: None,
                    value: node_span(&root),
                });
                decode(
                    source,
                    &root,
                    "",
                    &mut locations,
                    "data",
                    &mut LocationBudget::default(),
                )?
            }
            _ => return Err("needs a YAML or JSON file".into()),
        };
        Ok(protocol::ParsedData { locations, value })
    }

    pub(super) fn front_matter_fields(
        &self,
        path: &Path,
    ) -> Result<std::collections::BTreeSet<String>, String> {
        let absolute = (path != super::no_path())
            .then(|| std::path::absolute(path))
            .transpose()
            .map_err(|e| e.to_string())?;
        Ok(self
            .config
            .effective(absolute.as_deref())?
            .structured
            .front_matter_fields)
    }

    pub(crate) async fn prose(
        &self,
        path: &Path,
        source: &str,
        cache: &mut super::FactCache,
        cancellation: &Cancellation,
    ) -> Result<ProseView, String> {
        if cancellation.cancelled() {
            return Err("cancelled".into());
        }
        let format = self.format(path)?;
        match Format::from_extension(&format) {
            Some(format @ (Format::Markdown | Format::Mdx)) => {
                let fields = self.front_matter_fields(path)?;
                let document = if format == Format::Markdown {
                    crate::artifacts::markdown::Document::parse_with_front_matter(source)
                        .map_err(|error| error.to_string())?
                } else {
                    crate::artifacts::markdown::Document::parse_mdx(source)
                        .map_err(|error| error.to_string())?
                };
                Ok(document.with_front_matter_fields(&fields).prose())
            }
            Some(Format::Html) => Ok(crate::artifacts::html::Document::parse(source)
                .map_err(|e| e.to_string())?
                .prose()),
            _ => {
                let (view, dependencies) = self
                    .adapt(&self.settings().formats[&format], source, cancellation)
                    .await?;
                cache.adapter_dependencies = dependencies;
                Ok(view)
            }
        }
    }

    /// Run a prose adapter and validate its mappings.
    pub(super) async fn adapt(
        &self,
        selection: &Selection,
        source: &str,
        cancellation: &Cancellation,
    ) -> Result<(ProseView, Option<protocol::DependencyDeclaration>), String> {
        let worker = self.plugins.adapter_worker(&selection.id)?;
        let snapshot = json!(Snapshot::new(source.as_bytes()));
        let value = self
            .call(
                worker,
                protocol::AdaptRequest {
                    operation: protocol::AdaptRequestOperation::Adapt,
                    protocol: worker.manifest.protocol.into(),
                    request: requests::UNNUMBERED,
                    export: local_name(&selection.id)?.into(),
                    options: requests::object(&selection.options)?,
                    source: source.into(),
                    snapshot: (&Snapshot::new(source.as_bytes())).into(),
                },
                cancellation,
                None,
            )
            .await?;
        let adapted: Adapted = serde_json::from_value(value)
            .map_err(|e| format!("{}: invalid adapter result: {e}", selection.id))?;
        if adapted.snapshot != snapshot {
            return Err(format!("{}: adapter snapshot mismatch", selection.id));
        }
        let mut builder = ProseBuilder::new(source);
        for fragment in adapted.fragments {
            match fragment {
                Some(fragment) => {
                    let start = usize::try_from(fragment.span.start)
                        .map_err(|_| format!("{}: span offset overflow", selection.id))?;
                    let end = usize::try_from(fragment.span.end)
                        .map_err(|_| format!("{}: span offset overflow", selection.id))?;
                    builder
                        .push(&fragment.text, start..end)
                        .map_err(|e| format!("{}: invalid source mapping: {e}", selection.id))?;
                }
                None => builder.insert_separator(),
            }
        }
        Ok((builder.finish(), adapted.dependencies))
    }

    /// The configuration's directory as requests name it.
    pub(super) fn wire_root(&self) -> Result<String, String> {
        Ok(self
            .root
            .to_str()
            .ok_or("workers need a UTF-8 configuration directory")?
            .into())
    }

    /// The checked file's path as requests name it, or nothing for standard input.
    pub(super) fn wire_path(&self, path: &Path) -> Result<Option<String>, String> {
        if path == super::no_path() {
            return Ok(None);
        }
        let absolute = std::path::absolute(path).map_err(|error| error.to_string())?;
        self.config.wire_path(&absolute).map(Some)
    }

    /// Run one plugin's rules that require the same inputs on a document, and
    /// `ground` each returned finding. Results are in the order of `rules`. An
    /// outer error covers a rule's whole result; an inner one covers only its own
    /// finding.
    pub(crate) async fn check_document<T>(
        &self,
        rules: &[(&str, &Value)],
        (path, source): (&Path, &str),
        (prose, front_matter, data, comments): (
            Option<&ProseView>,
            Option<&protocol::FrontMatter>,
            Option<&protocol::ParsedData>,
            Option<&protocol::DocumentComments>,
        ),
        cancellation: &Cancellation,
        ground: impl Fn(&str, Finding) -> Result<T, String>,
    ) -> Vec<Result<WorkerResult<T>, String>> {
        let results =
            match self.document_request(rules, (path, source), prose, front_matter, data, comments)
            {
                Ok((worker, request)) => self.call_checks(worker, request, cancellation).await,
                Err(error) => vec![Err(error); rules.len()],
            };
        rules
            .iter()
            .zip(results)
            .map(|((id, _), result)| {
                let mut result = result?;
                let findings = result
                    .get_mut("findings")
                    .and_then(Value::as_array_mut)
                    .map(std::mem::take)
                    .ok_or("invalid rule result: a findings array is required")?;
                // The rest of the result must still match the schema.
                let mut errors = Vec::new();
                let targets_examined = take_count(&mut result, &mut errors);
                let dependencies = result
                    .as_object_mut()
                    .and_then(|object| object.remove("dependencies"))
                    .and_then(|value| {
                        match serde_json::from_value::<protocol::DependencyDeclaration>(value) {
                            Ok(declaration) => Some(declaration),
                            Err(error) => {
                                errors.push(format!("invalid dependency declaration: {error}"));
                                None
                            }
                        }
                    });
                let checked: Checked = serde_json::from_value(result)
                    .map_err(|e| format!("invalid rule result: {e}"))?;
                let mut findings = check_each(findings, |value| {
                    ground(
                        id,
                        serde_json::from_value(value).map_err(|e| e.to_string())?,
                    )
                });
                findings.extend(errors.into_iter().chain(checked.errors).map(Err));
                Ok(WorkerResult {
                    findings,
                    dependencies,
                    targets_examined,
                })
            })
            .collect()
    }

    fn document_request(
        &self,
        rules: &[(&str, &Value)],
        (path, source): (&Path, &str),
        prose: Option<&ProseView>,
        front_matter: Option<&protocol::FrontMatter>,
        data: Option<&protocol::ParsedData>,
        comments: Option<&protocol::DocumentComments>,
    ) -> Result<(&Worker, protocol::CheckRequest), String> {
        let (first, _) = rules.first().ok_or("no rules to check")?;
        let worker = self.plugins.rule_worker(first)?;
        let reads_source = self
            .rule_definition(first)?
            .document()
            .is_some_and(|inputs| inputs.source);
        Ok((
            worker,
            protocol::CheckRequest {
                comment_spans: comments.cloned(),
                cache_enabled: None,
                cache_reply: None,
                operation: protocol::CheckRequestOperation::Check,
                protocol: worker.manifest.protocol.into(),
                request: requests::UNNUMBERED,
                root: self.wire_root()?,
                path: self.wire_path(path)?,
                snapshot: (&Snapshot::new(source.as_bytes())).into(),
                prose: prose.map(|prose| protocol::Prose {
                    text: prose.text().into(),
                    words: prose.words() as u64,
                }),
                source: reads_source.then(|| source.into()),
                front_matter: front_matter.cloned(),
                data: data.cloned(),
                checks: rules
                    .iter()
                    .map(|(id, options)| {
                        Ok(protocol::RuleCheck {
                            export: local_name(id)?.into(),
                            options: requests::object(options)?,
                        })
                    })
                    .collect::<Result<_, String>>()?,
            },
        ))
    }
}

/// Decode a document's front matter for a request.
///
/// # Errors
/// Rejects malformed YAML, and numbers that a message can't hold: infinity, NaN, and
/// integers over 64 bits, which the parser would round.
pub(crate) fn front_matter(source: &str) -> Result<protocol::FrontMatter, String> {
    let parsed = yaml::parse(source).map_err(|error| error.to_string())?;
    let mut locations = Vec::new();
    let fields = parsed
        .map(|parsed| match &parsed.root.value {
            // An empty block, or one that has only comments.
            FrontMatterValue::Null => Ok(Value::Object(serde_json::Map::new())),
            _ => decode(
                source,
                &parsed.root,
                "",
                &mut locations,
                "front matter",
                &mut LocationBudget::default(),
            ),
        })
        .transpose()?
        .map(|fields| requests::object(&fields))
        .transpose()?;
    Ok(protocol::FrontMatter { fields, locations })
}

fn span(range: std::ops::Range<usize>) -> protocol::Span {
    protocol::Span {
        start: range.start as u64,
        end: range.end as u64,
    }
}

fn node_span(node: &FrontMatterNode) -> Option<protocol::Span> {
    (!node.span.is_empty()).then(|| span(node.span.clone()))
}

/// Convert one value to JSON, and list the locations of everything inside it.
fn decode(
    source: &str,
    node: &FrontMatterNode,
    pointer: &str,
    locations: &mut Vec<protocol::DataLocation>,
    input: &str,
    budget: &mut LocationBudget,
) -> Result<Value, String> {
    budget.charge(pointer)?;
    let mut locate = |pointer: &str, key: Option<&FrontMatterNode>, value: &FrontMatterNode| {
        locations.push(protocol::DataLocation {
            pointer: pointer.into(),
            key: key.and_then(node_span),
            value: node_span(value),
        });
        decode(source, value, pointer, locations, input, budget)
    };
    Ok(match &node.value {
        FrontMatterValue::Sequence(items) => items
            .iter()
            .enumerate()
            .map(|(index, item)| locate(&format!("{pointer}/{index}"), None, item))
            .collect::<Result<_, _>>()?,
        FrontMatterValue::Mapping(entries) => entries
            .iter()
            .map(|(key, value)| {
                let name = key
                    .as_str()
                    .ok_or_else(|| format!("{input} keys must be strings"))?;
                let token = name.replace('~', "~0").replace('/', "~1");
                let value = locate(&format!("{pointer}/{token}"), Some(key), value)?;
                Ok::<_, String>((name.to_owned(), value))
            })
            .collect::<Result<_, _>>()?,
        FrontMatterValue::Float(_) if is_integer(&source[node.span.clone()]) => {
            return Err(format!(
                "{input} field {pointer}: the integer doesn't fit in 64 bits"
            ));
        }
        _ => yaml_to_json(node).map_err(|error| format!("{input} field {pointer}: {error}"))?,
    })
}

fn is_integer(text: &str) -> bool {
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
}

/// How much of an invalid finding's message its failure repeats.
const MAX_QUOTED_CHARS: usize = 100;

/// Check each returned finding separately, so that an invalid one leaves its
/// siblings reportable. An error names its finding by position and message.
pub(super) fn check_each<T>(
    findings: Vec<Value>,
    mut check: impl FnMut(Value) -> Result<T, String>,
) -> Vec<Result<T, String>> {
    findings
        .into_iter()
        .enumerate()
        .map(|(index, value)| {
            let message = value
                .get("message")
                .and_then(Value::as_str)
                .map(
                    |message| match message.char_indices().nth(MAX_QUOTED_CHARS) {
                        Some((end, _)) => format!(" ({:?}...)", &message[..end]),
                        None => format!(" ({message:?})"),
                    },
                )
                .unwrap_or_default();
            let valid = match value.get("code") {
                None => Ok(()),
                Some(Value::String(code)) => super::validate_finding_code(code),
                Some(_) => Err("finding code must be a string".into()),
            };
            valid
                .and_then(|()| check(value))
                .map_err(|error| format!("findings[{index}]{message}: {error}"))
        })
        .collect()
}
