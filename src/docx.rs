//! Local DOCX extraction with explicit identity for the derived JSON.
use std::{path::PathBuf, time::Duration};

use serde::Serialize;
use serde_json::Value;

use crate::{
    adapter_process,
    artifacts::evidence::Snapshot,
    extractors::{Gap, GapStatus},
};

const MIME: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.document";
const LIMIT: u64 = 64 * 1024 * 1024;
const CONFIG: &str = r#"{"concurrency":{"max_threads":2},"use_cache":false,"enable_quality_processing":false,"output_format":"plain","include_document_structure":true,"ocr_embedded_images":false,"content_filter":{"include_headers":true,"include_footers":true,"include_footnotes":true,"include_hidden_text":false,"include_comments":false,"strip_repeating_text":false}}"#;

/// Extraction output. JSON pointers and text offsets address `result`, never ZIP bytes.
/// Coverage is provider-defined and unverified; even warning-free output cannot
/// establish an absence or heading adjacency in the original document.
#[derive(Debug, Serialize)]
pub struct Extraction {
    /// Completeness has not been established for original DOCX stories.
    pub coverage: &'static str,
    /// All selected fields and JSON pointers address derived converter output.
    pub location_precision: &'static str,
    /// Identity of the exact DOCX bytes sent to the converter.
    pub original: Snapshot,
    /// Identity of the exact converter stdout retained in `raw_json`.
    pub output: Snapshot,
    /// Reported converter version, checked before extraction.
    pub provider: String,
    /// Explicit converter configuration, with discovery disabled.
    pub configuration: Value,
    /// Exact converter stdout for reproducibility and output-digest verification.
    pub raw_json: String,
    /// Complete decoded converter result, including structured nodes and warnings.
    pub result: Value,
    /// Diagnostics from successful version and extraction commands.
    pub diagnostics: Vec<String>,
}
impl Extraction {
    /// Build node-associated prose directly from the retained provider structure.
    /// Unsupported content remains an explicit omission; coverage stays unverified.
    ///
    /// # Errors
    /// Rejects missing structure and malformed text nodes or table cells.
    pub fn mapped_text(&self) -> Result<crate::artifacts::mapped_text::MappedText, String> {
        self.mapped_text_bounded(64 * 1_048_576)
    }

    /// Map provider nodes while limiting retained derived text and navigation strings.
    ///
    /// # Errors
    /// Rejects malformed nodes and representations exceeding the allowance.
    pub fn mapped_text_bounded(
        &self,
        maximum: usize,
    ) -> Result<crate::artifacts::mapped_text::MappedText, String> {
        use crate::artifacts::mapped_text::{MappedText, NodeLocation};
        let nodes = self
            .result
            .pointer("/document/nodes")
            .and_then(Value::as_array)
            .ok_or("Xberg output has no document nodes")?;
        let mut mapped = MappedText::new(
            self.original.clone(),
            format!("{}:{}:node-text-v1", self.provider, self.configuration),
        );
        let mut headings = Vec::new();
        for (index, node) in nodes.iter().enumerate() {
            let pointer = format!("/document/nodes/{index}");
            let content = node.get("content").ok_or("node has no content")?;
            let kind = content
                .get("node_type")
                .and_then(Value::as_str)
                .ok_or("node has no type")?;
            let location = NodeLocation {
                pointer: pointer.clone(),
                node_id: node
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or("node has no ID")?
                    .into(),
                story: node
                    .get("content_layer")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown")
                    .into(),
                ordinal: index + 1,
                headings: headings.clone(),
                cell: None,
                cell_extent: None,
                approximate_page: node
                    .get("page")
                    .and_then(Value::as_u64)
                    .and_then(|n| usize::try_from(n).ok()),
            };
            if location.story == "unknown" {
                mapped.omit(format!("{pointer}: unknown story"));
            }
            match kind {
                "paragraph" | "heading" | "list_item" | "code" => {
                    let text = content
                        .get("text")
                        .and_then(Value::as_str)
                        .ok_or("text node has no text")?;
                    push_bounded(&mut mapped, text, location, maximum)?;
                    if kind == "heading" {
                        let level = content.get("level").and_then(Value::as_u64).unwrap_or(1);
                        headings.truncate(usize::try_from(level.saturating_sub(1)).unwrap_or(0));
                        headings.push(text.into());
                    }
                }
                "table" => {
                    let cells = content
                        .pointer("/grid/cells")
                        .and_then(Value::as_array)
                        .ok_or("table has no cells")?;
                    for (cell_index, cell) in cells.iter().enumerate() {
                        let coordinate = |name| {
                            cell.get(name)
                                .and_then(Value::as_u64)
                                .and_then(|n| usize::try_from(n).ok())
                                .ok_or("invalid table coordinate")
                        };
                        let text = cell
                            .get("content")
                            .and_then(Value::as_str)
                            .ok_or("cell has no text")?;
                        let mut location = location.clone();
                        location.pointer = format!("{pointer}/content/grid/cells/{cell_index}");
                        location.cell = Some([coordinate("row")?, coordinate("col")?]);
                        let extent = |name| cell.get(name).map_or(Ok(1), |_| coordinate(name));
                        let extents = [extent("row_span")?, extent("col_span")?];
                        if extents.contains(&0) {
                            return Err("empty table cell extent".into());
                        }
                        location.cell_extent = Some(extents);
                        push_bounded(&mut mapped, text, location, maximum)?;
                    }
                }
                _ => mapped.omit(format!("{pointer}: unsupported {kind}")),
            }
        }
        Ok(mapped)
    }

    /// What every host must report beside findings over `mapped` text from
    /// this extraction. Coverage is always unverified, so the list is never
    /// empty, and text with no mapped node is inconclusive too. Omitted nodes,
    /// stderr, and provider warnings are failures.
    #[must_use]
    pub fn gaps(&self, mapped: &crate::artifacts::mapped_text::MappedText) -> Vec<Gap> {
        let warnings = self
            .result
            .get("processing_warnings")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|warning| {
                warning
                    .get("message")
                    .and_then(Value::as_str)
                    .map_or_else(|| warning.to_string(), str::to_owned)
            });
        let failed = |label: &str, reasons: Vec<String>| {
            reasons
                .into_iter()
                .enumerate()
                .map(|(index, reason)| Gap {
                    target: format!("{label}-{index}"),
                    status: GapStatus::Failed,
                    reason,
                })
                .collect::<Vec<_>>()
        };
        let inconclusive = |target: &str, reason: &str| Gap {
            target: target.into(),
            status: GapStatus::Inconclusive,
            reason: reason.into(),
        };
        let empty = mapped
            .segments()
            .iter()
            .all(|segment| segment.location.is_none());
        std::iter::once(inconclusive(
            "coverage",
            "DOCX original coverage is unverified",
        ))
        .chain(empty.then(|| inconclusive("content", "no mapped prose was extracted")))
        .chain(failed("omission", mapped.omissions().to_vec()))
        .chain(failed("diagnostic", self.diagnostics.clone()))
        .chain(failed("warning", warnings.collect()))
        .collect()
    }

    /// Whether provider warnings or stderr require review. False does not prove coverage.
    #[must_use]
    pub fn has_warnings(&self) -> bool {
        !self.diagnostics.is_empty()
            || self
                .result
                .get("processing_warnings")
                .is_some_and(|v| v.as_array().is_none_or(|warnings| !warnings.is_empty()))
    }
}

fn push_bounded(
    mapped: &mut crate::artifacts::mapped_text::MappedText,
    text: &str,
    location: crate::artifacts::mapped_text::NodeLocation,
    maximum: usize,
) -> Result<(), String> {
    let additional = text
        .len()
        .saturating_add(2)
        .saturating_add(location.pointer.len())
        .saturating_add(location.node_id.len())
        .saturating_add(location.story.len())
        .saturating_add(location.headings.iter().map(String::len).sum::<usize>());
    if additional > maximum.saturating_sub(mapped.retained_buffer_bytes()) {
        return Err("derived DOCX prose exceeds source-memory allowance".into());
    }
    mapped.push(text, location);
    Ok(())
}

/// Xberg 1.5.5 CLI adapter, isolated from discovered project/user configuration.
/// Runs locally with native text extraction and no OCR or model calls.
#[derive(Debug, Clone)]
pub struct Xberg {
    executable: PathBuf,
    timeout: Duration,
    output_limit: u64,
}
impl Default for Xberg {
    fn default() -> Self {
        Self::new("xberg")
    }
}
impl Xberg {
    /// Select an executable without invoking a shell.
    #[must_use]
    pub fn new(executable: impl Into<PathBuf>) -> Self {
        Self {
            executable: executable.into(),
            timeout: Duration::from_secs(60),
            output_limit: LIMIT,
        }
    }

    /// Set the deadline for each subprocess, including its pipe I/O.
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Bound each retained output pipe to the host's available allowance.
    #[must_use]
    pub fn with_output_limit(mut self, bytes: u64) -> Self {
        self.output_limit = bytes.min(LIMIT);
        self
    }

    /// Extract a captured DOCX snapshot. Each output pipe and the input are
    /// bounded to 64 MiB. Dropping the future kills the active subprocess.
    ///
    /// # Errors
    /// Rejects empty/oversized input, unsupported versions, process failures,
    /// deadlines, invalid JSON, duplicate keys, and missing/wrongly typed content.
    /// Successful output retains provider warnings alongside usable text.
    pub async fn extract(&self, bytes: &[u8]) -> Result<Extraction, String> {
        if bytes.is_empty() || bytes.len() as u64 > LIMIT {
            return Err("DOCX input must contain 1 to 67108864 bytes".into());
        }
        let version = adapter_process::capture_async(
            &self.executable,
            &["--version"],
            None,
            "Xberg version",
            self.timeout,
            Some(self.output_limit),
        )
        .await?;
        let provider = version.stdout.trim();
        if provider != "xberg 1.5.5" {
            return Err(format!("expected xberg 1.5.5, got {provider:?}"));
        }
        let output = adapter_process::capture_async(
            &self.executable,
            &[
                "extract",
                "--stdin",
                "--mime-type",
                MIME,
                "--format",
                "json",
                "--no-config-discovery",
                "--config-json",
                CONFIG,
            ],
            Some(bytes),
            "Xberg DOCX",
            self.timeout,
            Some(self.output_limit),
        )
        .await?;
        let mut extraction = decode(bytes, provider, output.stdout)?;
        extraction.diagnostics.extend(
            [version.stderr, output.stderr]
                .into_iter()
                .filter(|s| !s.trim().is_empty()),
        );
        Ok(extraction)
    }
}

fn decode(bytes: &[u8], provider: &str, raw_json: String) -> Result<Extraction, String> {
    let adapter_process::UniqueValue(mut wire) =
        serde_json::from_str(&raw_json).map_err(|e| format!("invalid Xberg JSON: {e}"))?;
    let result = wire
        .get_mut("result")
        .ok_or("Xberg JSON requires a result envelope")?
        .take();
    if result.get("content").and_then(Value::as_str).is_none()
        || result.get("mime_type").and_then(Value::as_str) != Some(MIME)
        || result
            .get("processing_warnings")
            .is_some_and(|v| !v.is_array())
    {
        return Err(
            "Xberg result requires DOCX mime_type, string content, and optional warning array"
                .into(),
        );
    }
    Ok(Extraction {
        coverage: "provider-defined; unverified",
        location_precision: "derived JSON; no original character locations",
        original: Snapshot::new(bytes),
        output: Snapshot::new(raw_json.as_bytes()),
        provider: provider.into(),
        configuration: serde_json::from_str(CONFIG).map_err(|e| e.to_string())?,
        raw_json,
        result,
        diagnostics: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn preserves_warnings_unicode_and_separate_identities() -> Result<(), String> {
        let raw = json!({"result":{"content":"café & café", "mime_type": MIME,
            "processing_warnings":[{"message":"missing footer"}],
            "document":{"nodes":[]}}})
        .to_string();
        let extracted = decode(b"original package", "xberg 1.5.5", raw.clone())?;
        assert_eq!(extracted.original, Snapshot::new(b"original package"));
        assert_eq!(extracted.output, Snapshot::new(raw.as_bytes()));
        assert_eq!(extracted.raw_json, raw);
        assert_eq!(extracted.result["content"], "café & café");
        assert!(extracted.has_warnings());
        Ok(())
    }

    #[test]
    fn validates_content_and_warning_types_without_rejecting_empty_text() {
        let valid = json!({"result":{"content":"", "mime_type":MIME}});
        let extracted = decode(b"package", "xberg 1.5.5", valid.to_string());
        assert!(extracted.is_ok_and(|extracted| !extracted.has_warnings()));
        for invalid in [
            json!({"result":{"content":null, "mime_type":MIME}}),
            json!({"result":{"content":"text", "mime_type":MIME, "processing_warnings":null}}),
            json!({"result":{"content":"text", "mime_type":MIME, "processing_warnings":{}}}),
        ] {
            assert!(decode(b"package", "xberg 1.5.5", invalid.to_string()).is_err());
        }
    }

    #[test]
    fn rejects_missing_content_wrong_format_and_ambiguous_json() {
        for raw in [
            "{}",
            "[]",
            r#"{"result":{"content":"a","content":"b"}}"#,
            r#"{"result":{"content":null}}"#,
            r#"{"result":{"content":"", "mime_type":"text/plain"}}"#,
        ] {
            assert!(decode(b"package", "xberg 1.5.5", raw.into()).is_err());
        }
    }
}
