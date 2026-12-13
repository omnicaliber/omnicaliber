//! Worker-specific adaptation; pure mappings remain in `artifacts::prose`.
use super::{Cancellation, Host, local_name, protocol, requests};
use crate::artifacts::{
    evidence::Snapshot,
    prose::{ProseBuilder, ProseView},
    text::ProseArtifact,
};
use crate::config::plugins::Selection;
use crate::formats::Format;
// Wire types are generated from the versioned schema; see ADR 0009.
use super::protocol::{Adapted, Checked, Finding};
use serde_json::{Value, json};
use std::path::Path;

impl Host {
    pub(crate) async fn prose(
        &self,
        path: &Path,
        source: &str,
        cancellation: &Cancellation,
    ) -> Result<ProseView, String> {
        if cancellation.cancelled() {
            return Err("cancelled".into());
        }
        let format = self.format(path)?;
        match Format::from_extension(&format) {
            Some(Format::Markdown) => {
                Ok(crate::artifacts::markdown::Document::parse(source).prose())
            }
            Some(Format::Mdx) => Ok(crate::artifacts::markdown::Document::parse_mdx(source)
                .map_err(|e| e.to_string())?
                .prose()),
            Some(Format::Html) => Ok(crate::artifacts::html::Document::parse(source)
                .map_err(|e| e.to_string())?
                .prose()),
            _ => {
                self.adapt(&self.settings().formats[&format], source, cancellation)
                    .await
            }
        }
    }

    /// Run a prose adapter and validate its mappings.
    pub(super) async fn adapt(
        &self,
        selection: &Selection,
        source: &str,
        cancellation: &Cancellation,
    ) -> Result<ProseView, String> {
        let worker = self.plugins.adapter_worker(&selection.id)?;
        let snapshot = json!(Snapshot::new(source.as_bytes()));
        let value = self
            .call(
                worker,
                protocol::AdaptRequest {
                    operation: protocol::AdaptRequestOperation::Adapt,
                    protocol: worker.manifest.protocol.into(),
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
                None => builder.separator(),
            }
        }
        Ok(builder.finish())
    }

    pub(crate) async fn check_worker(
        &self,
        id: &str,
        options: &Value,
        source: &str,
        prose: &ProseView,
        cancellation: &Cancellation,
    ) -> Result<Vec<Finding>, String> {
        let worker = self.plugins.rule_worker(id)?;
        let response = self
            .call(
                worker,
                protocol::CheckRequest {
                    operation: protocol::CheckRequestOperation::Check,
                    protocol: worker.manifest.protocol.into(),
                    export: local_name(id)?.into(),
                    options: requests::object(options)?,
                    prose: protocol::Prose {
                        text: prose.text().into(),
                        words: prose.words() as u64,
                    },
                    snapshot: (&Snapshot::new(source.as_bytes())).into(),
                },
                cancellation,
                None,
            )
            .await?;
        let result: Checked = serde_json::from_value(response)
            .map_err(|e| format!("{id}: invalid rule result: {e}"))?;
        Ok(result.findings)
    }
}
