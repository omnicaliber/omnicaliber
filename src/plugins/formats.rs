//! Native views of configured formats, read with the adapters that `formats`
//! entries select.
use super::{Cancellation, Host, dependencies::fingerprint, protocol};
use crate::artifacts::prose::ProseView;
use crate::config::plugins::Selection;
use crate::extractors::ConfiguredPrograms;
use crate::formats::{Format, FormatId};
use crate::rule_id::RuleId;
use serde_json::{Value, json};
use std::path::Path;

/// What a configured format's adapter returned.
pub(crate) enum AdaptedView {
    /// Prose mapped to the original file.
    Prose(ProseView),
    /// Code comments with their syntax context.
    Comments(protocol::ExtractedComments),
}

impl Host {
    fn configured(&self, format: FormatId) -> Result<(&str, &Selection), String> {
        self.settings()
            .formats
            .iter()
            .nth(format.index)
            .map(|(extension, selection)| (extension.as_str(), selection))
            .ok_or_else(|| "the format belongs to another configuration".into())
    }

    /// Whether the configuration names a reporter.
    #[must_use]
    pub fn has_reporter(&self) -> bool {
        self.settings().reporter.is_some()
    }

    /// Why a worker rule has nothing to check in an input, if it doesn't. Standard
    /// input has no `path`. A missing or blocked program is no such reason: that
    /// check is due, so the rule fails when it runs.
    ///
    /// # Errors
    /// Reports a named source or an `adapters` entry that can't supply an input
    /// that the rule declares, because no checked file can fix that.
    pub fn worker_rejection(
        &self,
        path: Option<&Path>,
        rule: &RuleId,
    ) -> Result<Option<String>, String> {
        let path = path.unwrap_or(super::no_path());
        let id = rule.as_str();
        if self
            .plugins
            .rule_worker(id)?
            .manifest
            .browser_module
            .is_some()
        {
            return Ok(Some("needs a live page".into()));
        }
        let rule = self.rule_definition(id)?;
        for input in rule
            .inputs
            .values()
            .filter(|input| input.source != "primary")
        {
            let source = self.source_path(path, &input.source)?;
            if !self.supplies(&source, &input.capability)? {
                return Err(format!(
                    "{id}: source {} can't supply {}",
                    input.source, input.capability
                ));
            }
        }
        let document = rule.document();
        if document.is_some_and(|inputs| inputs.source) {
            let extension = self.extension(path);
            let text = self.settings().formats.contains_key(&extension)
                || Format::from_extension(&extension).is_some_and(Format::is_text);
            if !text {
                return Ok(Some("needs a text file".into()));
            }
        }
        if document.is_some_and(|inputs| inputs.front_matter)
            && !matches!(
                Format::from_extension(&self.extension(path)),
                Some(Format::Markdown | Format::Mdx)
            )
        {
            return Ok(Some("needs a Markdown or MDX file".into()));
        }
        if document.is_some_and(|inputs| inputs.data) && self.data_format(path).is_none() {
            return Ok(Some("needs a YAML or JSON file".into()));
        }
        if document.is_some_and(|inputs| !inputs.prose) {
            return Ok(None);
        }
        let Ok(format) = self.format(path) else {
            return Ok(Some("worker rules can't read this type of file".into()));
        };
        for input in rule
            .inputs
            .values()
            .filter(|input| input.source == "primary")
        {
            if !self.supplies(path, &input.capability)? {
                return Ok(Some(format!("needs {}", input.capability)));
            }
        }
        let prose = self.code_format(&format)
            || Format::from_extension(&format)
                .is_some_and(|format| format.capabilities().contains(&"prose"));
        Ok((document.is_some() && !prose).then(|| "needs prose".into()))
    }

    /// Whether a file's format supplies `capability`, even when the extractor
    /// for it is missing or blocked.
    fn supplies(&self, path: &Path, capability: &str) -> Result<bool, String> {
        let Ok(extension) = self.format(path) else {
            return Ok(false);
        };
        let format = Format::from_extension(&extension);
        if matches!(
            capability,
            "omnicaliber/code-dependencies@1" | "omnicaliber/code-diagnostics@1"
        ) && format == Some(Format::Json)
            && !self.settings().adapters.contains_key(capability)
        {
            return Err(format!("select an adapter for {capability} in `adapters`"));
        }
        Ok(self.supports_fact(path, capability)?
            || capability == "omnicaliber/mapped-prose@1"
                && !self.code_format(&extension)
                && format.is_some_and(|format| format.capabilities().contains(&capability)))
    }

    /// Why a configured format's adapter can't run here, if it can't.
    pub(crate) fn adapter_unavailable(&self, format: FormatId) -> Option<String> {
        let ConfiguredPrograms::Blocked { hint } = self.programs else {
            return None;
        };
        Some(match self.configured(format) {
            Ok((extension, _)) => {
                format!("formats.{extension} names a program, which isn't run here; {hint}")
            }
            Err(error) => error,
        })
    }

    /// What a configured format's views depend on, for evaluation identities.
    pub(crate) fn adapter_identity(
        &self,
        format: FormatId,
        cancellation: &Cancellation,
    ) -> Result<Value, String> {
        let (_, selection) = self.configured(format)?;
        Ok(json!({"adapter": self.adapter_facts(selection, cancellation)?}))
    }

    /// Read a configured format's native view with its adapter.
    ///
    /// # Errors
    /// Names the `formats` entry when the adapter fails, returns invalid
    /// mappings, or changes while it runs.
    pub(crate) async fn read_format(
        &self,
        format: FormatId,
        source: &str,
        cancellation: &Cancellation,
    ) -> Result<AdaptedView, String> {
        let (extension, selection) = self.configured(format)?;
        let read = async {
            let before = self.adapter_revision(selection, cancellation)?;
            let view = if format.comments {
                self.adapt_comments(selection, source, cancellation)
                    .await
                    .map(AdaptedView::Comments)
            } else {
                self.adapt(selection, source, cancellation)
                    .await
                    .map(|(view, _)| AdaptedView::Prose(view))
            }?;
            if self.adapter_revision(selection, cancellation)? != before {
                return Err("the adapter changed while it ran; run the check again".into());
            }
            Ok(view)
        };
        read.await
            .map_err(|error: String| format!("formats.{extension}: {error}"))
    }

    /// Revision of an adapter's program, for comparison within one run.
    fn adapter_revision(
        &self,
        selection: &Selection,
        cancellation: &Cancellation,
    ) -> Result<String, String> {
        let files = self
            .plugins
            .adapter_worker(&selection.id)?
            .implementation_files()?;
        fingerprint(&files, &self.root, cancellation, &self.digests)
    }
}
