//! Validated comment extraction shared by prose and semantic consumers.
use super::{Cancellation, Host, local_name, protocol};
use crate::artifacts::{evidence::Snapshot, prose::ProseBuilder};
use crate::config::plugins::Selection;
pub use omnicaliber_syntax::Language;
use serde_json::json;
use std::{ops::Range, path::Path};

pub(crate) fn span(source: &str, span: &protocol::Span) -> Result<Range<usize>, String> {
    let start = usize::try_from(span.start).map_err(|_| "comment offset overflow")?;
    let end = usize::try_from(span.end).map_err(|_| "comment offset overflow")?;
    if start >= end || source.get(start..end).is_none() {
        return Err("invalid comment source span".into());
    }
    Ok(start..end)
}

impl Host {
    /// Whether this extension is selected for a configured adapter or a
    /// first-party grammar, rather than a built-in document format.
    pub(crate) fn code_format(&self, format: &str) -> bool {
        self.settings().formats.contains_key(format) || self.native_language(format).is_some()
    }

    /// A first-party grammar applies unless the policy selects an adapter for
    /// the extension; explicit selection lets workers replace or add languages.
    fn native_language(&self, format: &str) -> Option<Language> {
        if self.settings().formats.contains_key(format) {
            return None;
        }
        Language::from_extension(format)
    }

    pub(crate) fn comment_adapter(&self, path: &Path) -> Result<bool, String> {
        let format = self.extension(path);
        let Some(selection) = self.settings().formats.get(&format) else {
            return Ok(self.native_language(&format).is_some());
        };
        let worker = self.plugins.adapter_worker(&selection.id)?;
        Ok(worker.manifest.adapters[local_name(&selection.id)?]
            .provides
            .iter()
            .any(|cap| cap == "omnicaliber/code-comments@1"))
    }

    pub(crate) async fn cached_comments(
        &self,
        path: &Path,
        source: &str,
        cache: &mut super::FactCache,
        cancellation: &Cancellation,
    ) -> Result<protocol::ExtractedComments, String> {
        let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let format = self.format(path)?;
        let selection = match self.native_language(&format) {
            Some(language) => json!({"builtin": language.name()}),
            None => json!(
                self.settings()
                    .formats
                    .get(&format)
                    .ok_or("missing comment adapter")?
            ),
        };
        let producer =
            self.input_implementation_revision(path, "omnicaliber/code-comments@1", cancellation)?;
        let key = super::planning::digest(&json!({
            "path": canonical, "snapshot": Snapshot::new(source.as_bytes()), "adapter": selection, "producer": producer,
        }))?;
        if !cache.comments.contains_key(&key) {
            let result = self
                .extract_comments(path, source, cancellation)
                .await
                .and_then(|extraction| {
                    if self.input_implementation_revision(
                        path,
                        "omnicaliber/code-comments@1",
                        cancellation,
                    )? != producer
                    {
                        return Err(
                            "comment extractor changed during extraction; refresh required".into(),
                        );
                    }
                    let bytes = serde_json::to_vec(&extraction)
                        .map_err(|error| error.to_string())?
                        .len();
                    if bytes > (16 * 1_048_576_usize).saturating_sub(cache.comment_bytes) {
                        return Err("comment extraction cache exceeds 16 MiB".into());
                    }
                    cache.comment_bytes += bytes;
                    Ok(extraction)
                });
            cache.comments.insert(key.clone(), result);
        }
        cache.comments[&key].clone()
    }

    pub(crate) async fn document_comments(
        &self,
        path: &Path,
        source: &str,
        cache: &mut super::FactCache,
        cancellation: &Cancellation,
    ) -> Result<protocol::DocumentComments, String> {
        if !self.comment_adapter(path)? {
            return Ok(protocol::DocumentComments {
                supported: false,
                spans: Vec::new(),
                errors: Vec::new(),
            });
        }
        let extraction = self
            .cached_comments(path, source, cache, cancellation)
            .await?;
        cache.adapter_dependencies = extraction.dependencies;
        Ok(protocol::DocumentComments {
            supported: true,
            errors: extraction.errors,
            spans: extraction
                .comments
                .into_iter()
                .map(|comment| protocol::CommentSpan {
                    span: comment.span,
                    context: comment.context,
                    context_complete: comment.context_complete,
                    documentation: comment.documentation,
                })
                .collect(),
        })
    }

    pub(crate) async fn worker_prose(
        &self,
        path: &Path,
        source: &str,
        cache: &mut super::FactCache,
        cancellation: &Cancellation,
    ) -> Result<(crate::artifacts::prose::ProseView, Vec<String>), String> {
        if self.comment_adapter(path)? {
            let extraction = self
                .cached_comments(path, source, cache, cancellation)
                .await?;
            let view = prose(source, &extraction)?;
            cache.adapter_dependencies = extraction.dependencies;
            Ok((view, extraction.errors))
        } else {
            Ok((
                self.prose(path, source, cache, cancellation).await?,
                Vec::new(),
            ))
        }
    }

    /// Extract comments with the selected adapter, or the first-party grammar for
    /// the extension, and validate original-byte evidence.
    /// Parsing errors remain in the result alongside usable comments.
    ///
    /// # Errors
    /// Rejects unsupported adapters, failed workers, mismatched snapshots, overlapping
    /// comments, transformed text, and invalid source or context ranges.
    pub async fn extract_comments(
        &self,
        path: &Path,
        source: &str,
        cancellation: &Cancellation,
    ) -> Result<protocol::ExtractedComments, String> {
        if !self.comment_adapter(path)? {
            return Err("adapter lacks code-comments@1".into());
        }
        let format = self.format(path)?;
        if let Some(language) = self.native_language(&format) {
            // In-process parsing is bounded by the source size. The policy's
            // worker timeout and memory limits apply only to adapter processes.
            if cancellation.cancelled() {
                return Err("cancelled".into());
            }
            let result = extract(source, language);
            validate(source, &result)?;
            return Ok(result);
        }
        self.adapt_comments(&self.settings().formats[&format], source, cancellation)
            .await
    }

    /// Run a comment adapter and validate its original-byte evidence.
    pub(super) async fn adapt_comments(
        &self,
        selection: &Selection,
        source: &str,
        cancellation: &Cancellation,
    ) -> Result<protocol::ExtractedComments, String> {
        let worker = self.plugins.adapter_worker(&selection.id)?;
        let snapshot = Snapshot::new(source.as_bytes());
        let value = self
            .call(
                worker,
                protocol::ExtractCommentsRequest {
                    operation: protocol::ExtractCommentsRequestOperation::ExtractComments1,
                    protocol: worker.manifest.protocol.into(),
                    request: super::requests::UNNUMBERED,
                    export: local_name(&selection.id)?.into(),
                    options: super::requests::object(&selection.options)?,
                    source: source.into(),
                    snapshot: (&snapshot).into(),
                },
                cancellation,
                None,
            )
            .await?;
        let result: protocol::ExtractedComments =
            serde_json::from_value(value).map_err(|e| e.to_string())?;
        validate(source, &result)?;
        Ok(result)
    }
}

/// Extract comments with a first-party grammar, as the `omnicaliber/code-comments@1` fact.
#[must_use]
pub fn extract(source: &str, language: Language) -> protocol::ExtractedComments {
    let extraction = omnicaliber_syntax::extract_comments(
        source,
        language,
        omnicaliber_syntax::DEFAULT_CONTEXT_BYTES,
    );
    wire(source, extraction)
}

pub(crate) fn wire(
    source: &str,
    extraction: omnicaliber_syntax::Extraction,
) -> protocol::ExtractedComments {
    let span = |range: &Range<usize>| protocol::Span {
        start: range.start as u64,
        end: range.end as u64,
    };
    protocol::ExtractedComments {
        dependencies: None,
        comments: extraction
            .comments
            .iter()
            .map(|comment| protocol::CodeComment {
                context: comment.context.as_ref().map(span),
                context_complete: comment.context_complete,
                documentation: comment.documentation,
                fragments: comment
                    .fragments
                    .iter()
                    .map(|fragment| protocol::MappedText {
                        text: fragment.text.clone(),
                        span: span(&fragment.span),
                    })
                    .collect(),
                span: span(&comment.span),
            })
            .collect(),
        errors: omnicaliber_syntax::error_messages(source, extraction.errors),
        snapshot: (&Snapshot::new(source.as_bytes())).into(),
    }
}

pub(crate) fn prose(
    source: &str,
    result: &protocol::ExtractedComments,
) -> Result<crate::artifacts::prose::ProseView, String> {
    let mut builder = ProseBuilder::new(source);
    for comment in &result.comments {
        builder.insert_block_break();
        for fragment in &comment.fragments {
            builder
                .push(&fragment.text, span(source, &fragment.span)?)
                .map_err(|e| e.to_string())?;
            builder.insert_separator();
        }
    }
    Ok(builder.finish())
}

pub(crate) fn validate(source: &str, result: &protocol::ExtractedComments) -> Result<(), String> {
    let snapshot = Snapshot::new(source.as_bytes());
    if json!(result.snapshot) != json!(snapshot) {
        return Err("comment snapshot mismatch".into());
    }
    let mut end = 0;
    for comment in &result.comments {
        let envelope = span(source, &comment.span)?;
        if envelope.start < end {
            return Err("overlapping or unordered comments".into());
        }
        end = envelope.end;
        let mut previous = envelope.start;
        for fragment in &comment.fragments {
            let range = span(source, &fragment.span)?;
            if range.start < previous
                || range.end > envelope.end
                || source[range.clone()] != fragment.text
            {
                return Err(
                    "comment fragment is not ordered literal text within its envelope".into(),
                );
            }
            previous = range.end;
        }
        if let Some(context) = &comment.context {
            span(source, context)?;
        } else if comment.context_complete {
            return Err("missing context cannot be complete".into());
        }
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[tokio::test]
    #[allow(clippy::unwrap_used, reason = "test fixture")]
    async fn changed_extractor_invalidates_cached_comments_for_uppercase_suffix() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        std::fs::write(root.join("manifest.json"), json!({"protocol":2,"id":"comments","version":"1.0.0","command":["python3","./extract.py"],"adapters":{"source":{"provides":["prose","omnicaliber/code-comments@1"],"options_schema":{"type":"object"}}}}).to_string()).unwrap();
        std::fs::write(root.join("policy.json"), json!({"plugins":[{"manifest":"manifest.json","version":"1.0.0"}],"rules":{},"formats":{"rs":{"id":"comments/source","options":{}}}}).to_string()).unwrap();
        let path = root.join("sample.RS");
        let source = "// reason";
        std::fs::write(&path, source).unwrap();
        let host = Host::load(crate::test_registry(), &root.join("policy.json")).unwrap();
        let mut cache = super::super::FactCache::default();
        for message in ["first", "second"] {
            std::fs::write(root.join("extract.py"), format!("import json,sys\nr=json.loads(sys.stdin.readline())\nprint(json.dumps({{'protocol':2,'request':r['request'],'export':r['export'],'id':'comments','version':'1.0.0','result':{{'snapshot':r['snapshot'],'comments':[],'errors':['{message}']}}}}))\n")).unwrap();
            let extraction = host
                .cached_comments(&path, source, &mut cache, &Cancellation::default())
                .await
                .unwrap();
            assert_eq!(extraction.errors, [message]);
        }
    }

    #[tokio::test]
    #[allow(clippy::unwrap_used, reason = "test fixture")]
    async fn aliased_sources_keep_their_selected_grammar() {
        let directory = tempfile::tempdir().unwrap();
        let policy_path = directory.path().join("policy.json");
        std::fs::write(&policy_path, r#"{"rules":{}}"#).unwrap();
        let host = Host::load(crate::test_registry(), &policy_path).unwrap();
        let rust = directory.path().join("sample.rs");
        let typescript = directory.path().join("sample.ts");
        let source = "// reason\nfn value() -> i32 { 1 }";
        std::fs::write(&rust, source).unwrap();
        std::os::unix::fs::symlink(&rust, &typescript).unwrap();
        let mut cache = super::super::FactCache::default();
        let cancellation = Cancellation::default();
        let rust = host
            .cached_comments(&rust, source, &mut cache, &cancellation)
            .await
            .unwrap();
        let typescript = host
            .cached_comments(&typescript, source, &mut cache, &cancellation)
            .await
            .unwrap();
        assert_eq!(rust.errors, [""; 0]);
        assert_ne!(typescript.errors.len(), 0);
    }
}
