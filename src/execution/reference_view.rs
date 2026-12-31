//! Bind a project reference to a native evaluator for one run.
use super::rule_executor::Executor;
use std::sync::Arc;

/// How the project supplies complete reference text.
#[derive(
    Clone,
    Debug,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    serde::Deserialize,
    serde::Serialize,
    schemars::JsonSchema,
)]
#[serde(untagged, deny_unknown_fields)]
pub enum Reference {
    /// A named source, optionally restricted to a Markdown section.
    Source {
        /// Name in the configuration's sources map.
        source: String,
        /// Exact decoded heading outside containers.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        section: Option<String>,
    },
    /// An explicitly bound semantic provider.
    View {
        /// Name in the configuration's semantic views.
        view: String,
    },
}

/// A rule's contract and the evaluator it builds from a lookup result.
#[derive(Clone)]
#[cfg_attr(
    target_arch = "wasm32",
    allow(dead_code, reason = "only native runs resolve references")
)]
pub struct Binding {
    /// The effective source selection.
    pub reference: Reference,
    /// Versioned capability required from a worker.
    pub capability: &'static str,
    /// A failed lookup must produce a failed check.
    pub apply: Arc<dyn Fn(Result<Arc<str>, String>) -> Executor + Send + Sync>,
}

#[cfg(not(target_arch = "wasm32"))]
pub use native::Collection;

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use super::Reference;
    use crate::{
        artifacts::{
            headings::{HeadingArtifact, HeadingLocation},
            markdown::Document,
        },
        cancellation::Cancellation,
        config::plugins::DocumentInputs,
        execution::{identity::digest, plugins::source_span, run::read_log::ReadLog},
        extractors::ConfiguredPrograms,
        plugins::{
            CollectInput, Host, SourceCache, protocol::FactLocation, semantic_views::ResolvedView,
        },
        rule_id::RuleId,
        rules::Rule,
    };
    use serde_json::{Value, json};
    use std::{collections::BTreeMap, ops::Range, path::Path, sync::Arc};

    type Part = (Range<usize>, String);
    type Collected = Result<(Arc<str>, String), String>;

    /// Shared lookups for one run, including failures.
    #[derive(Default)]
    pub struct Collection {
        results: BTreeMap<(&'static str, Reference), Collected>,
        sources: Option<SourceCache>,
        pub(crate) evidence: Vec<Value>,
    }

    impl Collection {
        /// Bind before evaluating the selected rules. Each rule owns its failure path.
        pub async fn bind(
            &mut self,
            host: &Host,
            rules: &mut [Rule],
            reads: &ReadLog,
            cancel: &Cancellation,
        ) {
            for rule in rules {
                let Some(binding) = &rule.reference else {
                    continue;
                };
                let key = (binding.capability, binding.reference.clone());
                let result = if let Some(result) = self.results.get(&key) {
                    result.clone()
                } else {
                    let result = self.collect(host, &key, reads, cancel).await;
                    self.results.insert(key, result.clone());
                    result
                };
                rule.reference_identity = result.as_ref().ok().map(|(_, id)| id.clone());
                rule.executor = (binding.apply)(result.map(|(text, _)| text));
            }
        }

        async fn collect(
            &mut self,
            host: &Host,
            key: &(&str, Reference),
            reads: &ReadLog,
            cancel: &Cancellation,
        ) -> Collected {
            let root = host.configuration().root();
            let (file, view, section) = match &key.1 {
                Reference::Source { source, section } => {
                    let path = host
                        .settings()
                        .sources
                        .get(source)
                        .ok_or_else(|| format!("unknown reference source {source}"))?;
                    (
                        path.to_str().ok_or("reference path must be UTF-8")?,
                        None,
                        section.as_deref(),
                    )
                }
                Reference::View { view } => {
                    if let ConfiguredPrograms::Blocked { hint } = host.programs() {
                        return Err(format!("reference worker blocked: {hint}"));
                    }
                    let view = host.text_view(view, key.0)?;
                    let inventory = &view.binding.inventory;
                    let [file] = inventory.files.as_slice() else {
                        return Err("reference requires one file".into());
                    };
                    if !inventory.optional_files.is_empty()
                        || !inventory.exclude.is_empty()
                        || file.contains(['*', '?', '[', ']', '{', '}', '\\'])
                    {
                        return Err("reference requires one literal file without exclusions".into());
                    }
                    (file.as_str(), Some(view), None)
                }
            };
            let path = root.join(file);
            reads.note_below(root, file);
            reads.note(&path);
            let texts = host.texts();
            let cache = self.sources.get_or_insert_with(|| host.reference_sources());
            let captured = match texts.get(&path) {
                Some(bytes) => cache.remember(&path, bytes),
                None if texts.is_inline() => {
                    return Err(format!("{file}: missing inline reference"));
                }
                None => cache.capture(&path),
            }?;
            let source = captured.text()?;
            let (parts, dependencies) = if let Some(view) = view {
                worker(host, view, file, &captured, cancel).await?
            } else {
                let span = section
                    .map_or_else(|| Ok(0..source.len()), |title| section_span(source, title))?;
                (vec![(span.clone(), source[span].to_owned())], Value::Null)
            };
            if parts.is_empty() || parts.iter().any(|(_, text)| text.trim().is_empty()) {
                return Err(format!("{file}: empty reference"));
            }
            let text = parts
                .iter()
                .map(|(_, text)| text.as_str())
                .collect::<Vec<_>>()
                .join("\n\n");
            let provider = view
                .map(|v| host.provider_identity(v, cancel))
                .transpose()?;
            let mut evidence = json!({"capability":key.0,"reference":key.1,"file":file,"snapshot":captured.snapshot,
            "provider":view.and_then(|v|host.view_info(v)), "spans":parts.iter().map(|p|&p.0).collect::<Vec<_>>()});
            let id = digest(
                "native-reference-v1",
                &json!([evidence, text, provider, dependencies]),
            );
            evidence["identity"] = json!(id);
            self.evidence.push(evidence);
            Ok((text.into(), id))
        }
    }

    fn section_span(source: &str, title: &str) -> Result<Range<usize>, String> {
        let facts = Document::parse_with_front_matter(source)
            .map_err(|e| e.to_string())?
            .heading_facts()
            .map_err(|e| e.to_string())?;
        let mut headings = facts.headings().iter().filter(|h| h.top_level);
        let heading = headings
            .find(|h| h.text == title)
            .ok_or_else(|| format!("missing section {title:?}"))?;
        let HeadingLocation::Text(span) = &heading.location else {
            return Err("expected Markdown heading".into());
        };
        if headings.clone().any(|h| h.text == title) {
            return Err(format!("ambiguous section {title:?}"));
        }
        let end = match headings
            .find(|h| h.level <= heading.level)
            .map(|h| &h.location)
        {
            Some(HeadingLocation::Text(next)) => next.start,
            _ => source.len(),
        };
        Ok(span.end..end)
    }

    async fn worker(
        host: &Host,
        view: &ResolvedView,
        file: &str,
        captured: &crate::plugins::CapturedSource,
        cancel: &Cancellation,
    ) -> Result<(Vec<Part>, Value), String> {
        let id = RuleId::external(&view.binding.provider)?;
        let source = captured.text()?;
        let inputs = DocumentInputs {
            source: true,
            ..DocumentInputs::default()
        };
        if let Some(error) = host.lacks(Path::new(file), inputs) {
            return Err(error.into());
        }
        let input = CollectInput {
            markdown_tree: None,
            cache_source: None,
            native_reference: true,
            view: Some(view),
            set: "reference",
            path: file,
            snapshot: &captured.snapshot,
            source: Some(source),
            prose: None,
            declarations: None,
            references: None,
            data: None,
            front_matter: None,
        };
        let (facts, mut errors, dependencies) = host
            .collect(&id, input, cancel, |fact| {
                let Some(FactLocation::SourceLocation(location)) = fact.location else {
                    return Err("expected source evidence".into());
                };
                Ok((
                    source_span(&location, source, inputs)?,
                    fact.value
                        .as_str()
                        .ok_or("expected reference text")?
                        .to_owned(),
                ))
            })
            .await?;
        if dependencies
            .as_ref()
            .is_some_and(|d| d.values.values().any(Option::is_none))
        {
            errors.push("unknown reference dependency".into());
        }
        let mut parts = Vec::new();
        for fact in facts {
            match fact {
                Ok(part) => parts.push(part),
                Err(error) => errors.push(error),
            }
        }
        if !errors.is_empty() {
            return Err(format!("{id}: {}", errors.join("; ")));
        }
        parts.sort_by_key(|(span, _)| (span.start, span.end));
        Ok((parts, json!(dependencies)))
    }
}
