//! One bounded request round; domain predicates stay in worker code.
use super::{Cancellation, Host, local_name, protocol, requests};
use crate::formats::Format;
use crate::{artifacts::evidence::Snapshot, config::plugins::FactInput};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};

pub(super) const MAX_INPUTS: usize = 32;
const MAX_FIELDS: usize = 128;
const MAX_SELECTOR_BYTES: usize = 16_384;

const FACT_CAPABILITIES: &[(&str, &str)] = &[
    (
        "omnicaliber/code-diagnostics@1",
        "scanner diagnostics over captured code; no selectors",
    ),
    (
        "omnicaliber/code-dependencies@1",
        "explicit captured code inventory; no selectors",
    ),
    (
        "omnicaliber/structured-records@1",
        "bounded records with relative scalar selectors; errors preserved per record",
    ),
    (
        "omnicaliber/source-text@1",
        "original UTF-8 text; no selectors",
    ),
    (
        "omnicaliber/mapped-prose@1",
        "native mapped text segments; no selectors",
    ),
    (
        "omnicaliber/relationships@1",
        "bounded explicit JSON inventory; graph scope and kinds required",
    ),
    (
        "omnicaliber/code-comments@1",
        "comments and bounded syntax context; no selectors",
    ),
    (
        "omnicaliber/declarations@1",
        "named declarations with typed literal values and leading comments; no selectors",
    ),
    (
        "omnicaliber/headings@1",
        "complete native heading sequence; no selectors",
    ),
    (
        "omnicaliber/email-addresses@1",
        "email addresses in links, text, and code; no selectors",
    ),
    (
        "omnicaliber/structured-fields@1",
        "named JSONPath scalar selectors over one JSON/YAML root; missing has no evidence",
    ),
];

pub(super) fn digest(value: &Value) -> Result<String, String> {
    let bytes = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    json!(Snapshot::new(&bytes))["digest"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| "missing snapshot digest".into())
}

pub(crate) fn validate_inputs(inputs: &BTreeMap<String, FactInput>) -> Result<(), String> {
    if inputs.is_empty() || inputs.len() > MAX_INPUTS {
        return Err("fact requests require between 1 and 32 inputs".into());
    }
    let fields: usize = inputs.values().map(|input| input.fields.len()).sum();
    let bytes: usize = inputs
        .values()
        .flat_map(|input| input.fields.values().chain(input.records.iter()))
        .map(String::len)
        .sum();
    if fields > MAX_FIELDS || bytes > MAX_SELECTOR_BYTES {
        return Err("fact requests exceed 128 fields or 16384 selector bytes".into());
    }
    for (name, input) in inputs {
        bounded_name(name)?;
        bounded_name(&input.source)?;
        if input.capability != "omnicaliber/relationships@1" && input.graph.is_some() {
            return Err("graph selection requires relationships@1".into());
        }
        if input.records.is_some() != (input.capability == "omnicaliber/structured-records@1") {
            return Err("record selection requires structured-records@1".into());
        }
        if let Some(records) = &input.records {
            crate::artifacts::structured::FieldSelector::new(records).map_err(|e| e.to_string())?;
        }
        match input.capability.as_str() {
            "omnicaliber/relationships@1" if input.fields.is_empty() => {
                input
                    .graph
                    .as_ref()
                    .ok_or("missing graph selection")?
                    .validate()?;
            }
            "omnicaliber/code-diagnostics@1"
            | "omnicaliber/code-dependencies@1"
            | "omnicaliber/headings@1"
            | "omnicaliber/email-addresses@1"
            | "omnicaliber/code-comments@1"
            | "omnicaliber/declarations@1"
            | "omnicaliber/source-text@1"
            | "omnicaliber/mapped-prose@1"
                if input.fields.is_empty() => {}
            "omnicaliber/structured-fields@1" | "omnicaliber/structured-records@1"
                if !input.fields.is_empty() =>
            {
                for (alias, selector) in &input.fields {
                    bounded_name(alias)?;
                    crate::artifacts::structured::FieldSelector::new(selector)
                        .map_err(|e| format!("{name}/{alias}: {e}"))?;
                }
            }
            _ => return Err(format!("{name}: unsupported capability or fields")),
        }
    }
    Ok(())
}
fn bounded_name(name: &str) -> Result<(), String> {
    crate::config::plugins::identity(name)?;
    if name.len() > 64 {
        return Err("input and field names are limited to 64 bytes".into());
    }
    Ok(())
}

impl Host {
    pub(super) fn supports_fact(&self, path: &Path, capability: &str) -> Result<bool, String> {
        let format = self.format(path)?;
        if matches!(
            capability,
            "omnicaliber/code-dependencies@1" | "omnicaliber/code-diagnostics@1"
        ) {
            return Ok(Format::from_extension(&format) == Some(Format::Json)
                && self.settings().adapters.contains_key(capability));
        }
        if capability == super::declarations::CAPABILITY {
            return Ok(self.declaration_provider(path)?.is_some());
        }
        if capability == "omnicaliber/source-text@1" {
            return Ok(self.settings().formats.contains_key(&format)
                || Format::from_extension(&format).is_some_and(Format::is_text));
        }
        if self.code_format(&format) {
            return Ok(capability == "omnicaliber/code-comments@1" && self.comment_adapter(path)?);
        }
        let Some(source_format) = Format::from_extension(&format) else {
            return Ok(false);
        };
        if capability == "omnicaliber/relationships@1" {
            return Ok(source_format == Format::Json);
        }
        if !source_format.capabilities().contains(&capability) {
            return Ok(false);
        }
        Ok(capability != "omnicaliber/mapped-prose@1"
            || source_format == Format::Text
            || source_format
                .text_derivation()
                .is_some_and(|derivation| self.extractors.get(derivation.name).is_some()))
    }

    pub(super) async fn plan_inputs(
        &self,
        id: &str,
        options: &Value,
        path: &Path,
        snapshot: &Snapshot,
        cancellation: &Cancellation,
    ) -> Result<(BTreeMap<String, FactInput>, String), String> {
        let mut capabilities = Vec::new();
        for (capability, selection) in FACT_CAPABILITIES {
            capabilities.push(protocol::FactCapability {
                capability: (*capability).into(),
                supported: self.supports_fact(path, capability)?,
                selection: (*selection).into(),
            });
        }
        let mut sources = std::collections::BTreeMap::new();
        for role in
            std::iter::once("primary").chain(self.settings().sources.keys().map(String::as_str))
        {
            let source_path = self.source_path(path, role)?;
            let supported = FACT_CAPABILITIES
                .iter()
                .map(|(cap, _)| (*cap).to_owned())
                .filter(|cap| self.supports_fact(&source_path, cap).unwrap_or(false))
                .collect::<Vec<_>>();
            sources.insert(
                role.to_owned(),
                protocol::AvailableSource {
                    path: source_path
                        .to_str()
                        .ok_or("source path is not UTF-8")?
                        .into(),
                    capabilities: supported,
                },
            );
        }
        let worker = self.plugins.rule_worker(id)?;
        let mut request = protocol::InputPlanRequest {
            protocol: worker.manifest.protocol.into(),
            request: super::requests::UNNUMBERED,
            operation: protocol::InputPlanRequestOperation::PlanInputs1,
            export: local_name(id)?.into(),
            options: requests::object(options)?,
            snapshot: snapshot.into(),
            capabilities,
            sources: protocol::RecordAvailableSource(sources),
            limits: protocol::PlanLimits {
                inputs: i64::try_from(MAX_INPUTS).map_err(|error| error.to_string())?,
                fields: i64::try_from(MAX_FIELDS).map_err(|error| error.to_string())?,
                selector_bytes: i64::try_from(MAX_SELECTOR_BYTES)
                    .map_err(|error| error.to_string())?,
                name_bytes: 64,
            },
            request_identity: String::new(),
        };
        let identity = requests::identity(&request, true)?;
        request.request_identity = identity.clone();
        let response = self.call(worker, request, cancellation, None).await?;
        let plan: super::protocol::InputsPlanned =
            serde_json::from_value(response).map_err(|e| format!("malformed plan: {e}"))?;
        if plan.request_identity != identity {
            return Err("plan request identity mismatch".into());
        }
        if plan.requests.is_empty() || plan.requests.len() > MAX_INPUTS {
            return Err("plan requires between 1 and 32 inputs".into());
        }
        let mut inputs = BTreeMap::new();
        for request in plan.requests {
            let input = FactInput {
                records: request.records,
                graph: request
                    .graph
                    .map(|g| crate::relationships::inventory::Request {
                        scope: g.scope,
                        kinds: g.kinds,
                    }),
                capability: request.capability,
                source: request
                    .source
                    .unwrap_or_else(crate::config::plugins::primary_source),
                fields: request
                    .fields
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect(),
            };
            if inputs.insert(request.name, input).is_some() {
                return Err("duplicate plan input name".into());
            }
        }
        validate_inputs(&inputs)?;
        // Validate the entire plan before any extractor runs.
        for input in inputs.values() {
            if !self.supports_fact(&self.source_path(path, &input.source)?, &input.capability)? {
                return Err(format!(
                    "adapter lacks requested capability {}",
                    input.capability
                ));
            }
        }
        let plan_identity = digest(&json!({"request_identity": identity, "inputs": inputs}))?;
        Ok((inputs, plan_identity))
    }
}
