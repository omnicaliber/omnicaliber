//! Validated declaration extraction for the `omnicaliber/declarations@1` fact.
use super::{
    Cancellation, Host,
    facts::{FactEvidence, PreparedFacts},
    local_name, protocol,
};
use crate::artifacts::{
    declarations::{ConfigFormat, extract_config_declarations},
    evidence::Snapshot,
};
use omnicaliber_syntax::{Declaration, Language, LiteralKind, Value};
use serde_json::json;
use std::{collections::BTreeMap, ops::Range, path::Path};

pub(crate) const CAPABILITY: &str = "omnicaliber/declarations@1";

/// What produces declarations for one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Provider {
    /// A linked first-party grammar.
    Code(Language),
    /// The first-party JSON, YAML, or TOML reader.
    Config(ConfigFormat),
    /// The worker adapter the policy selects for the extension.
    Adapter,
}

impl Provider {
    /// The first-party provider for an extension, if any.
    pub(crate) fn native(extension: &str) -> Option<Self> {
        Language::from_extension(extension)
            .map(Self::Code)
            .or_else(|| ConfigFormat::from_extension(extension).map(Self::Config))
    }
}

impl Host {
    /// The provider for `path`. A policy `formats` entry selects its adapter,
    /// which must declare the capability; otherwise a first-party provider
    /// applies. `None` means the extension is unsupported.
    pub(crate) fn declaration_provider(&self, path: &Path) -> Result<Option<Provider>, String> {
        let format = self.format(path)?;
        let Some(selection) = self.settings().formats.get(&format) else {
            return Ok(Provider::native(&format));
        };
        let worker = self.plugins.adapter_worker(&selection.id)?;
        Ok(worker.manifest.adapters[local_name(&selection.id)?]
            .provides
            .iter()
            .any(|capability| capability == CAPABILITY)
            .then_some(Provider::Adapter))
    }

    /// Extract declarations with the selected provider and validate their
    /// original-byte evidence. Parse errors remain in the result alongside the
    /// declarations the parser recovered.
    ///
    /// # Errors
    /// Rejects unsupported extensions, failed workers, mismatched snapshots,
    /// unordered declarations, transformed comment text, and invalid ranges.
    pub async fn extract_declarations(
        &self,
        path: &Path,
        source: &str,
        cancellation: &Cancellation,
    ) -> Result<protocol::ExtractedDeclarations, String> {
        Ok(self.extract_with_parts(path, source, cancellation).await?.0)
    }

    /// Show the projection for a file-set member with its original byte ranges.
    ///
    /// # Errors
    /// Returns the same provider and evidence errors as declaration collection.
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn preview_declarations(
        &self,
        path: &Path,
        source: &str,
        cancel: &Cancellation,
    ) -> Result<serde_json::Value, String> {
        let (prepared, view) = self
            .member_declarations(path, source, &mut super::FactCache::default(), cancel)
            .await?;
        let locations: BTreeMap<_, _> = prepared
            .evidence()
            .iter()
            .map(|(id, evidence)| (id, span(&evidence.span)))
            .collect();
        Ok(json!({"facts": view, "locations": locations}))
    }

    async fn extract_with_parts(
        &self,
        path: &Path,
        source: &str,
        cancellation: &Cancellation,
    ) -> Result<(protocol::ExtractedDeclarations, Vec<Declaration>), String> {
        let mut parts = Vec::new();
        let provider = self.declaration_provider(path)?.ok_or_else(|| {
            format!(
                "no {CAPABILITY} provider for {}; select an adapter in `formats`",
                path.display()
            )
        })?;
        if cancellation.cancelled() {
            return Err("cancelled".into());
        }
        let result = match provider {
            // In-process parsing is bounded by the source size. The policy's
            // worker timeout and memory limits apply only to adapter processes.
            Provider::Code(language) => {
                let native = omnicaliber_syntax::extract_declarations(source, language);
                let result = wire(source, &native);
                parts = native.declarations;
                result
            }
            Provider::Config(format) => wire(source, &extract_config_declarations(source, format)),
            Provider::Adapter => {
                let format = self.format(path)?;
                let selection = &self.settings().formats[&format];
                let worker = self.plugins.adapter_worker(&selection.id)?;
                let value = self
                    .call(
                        worker,
                        protocol::ExtractDeclarationsRequest {
                            operation:
                                protocol::ExtractDeclarationsRequestOperation::ExtractDeclarations1,
                            protocol: worker.manifest.protocol.into(),
                            request: super::requests::UNNUMBERED,
                            export: local_name(&selection.id)?.into(),
                            options: super::requests::object(&selection.options)?,
                            source: source.into(),
                            snapshot: (&Snapshot::new(source.as_bytes())).into(),
                        },
                        cancellation,
                        None,
                    )
                    .await?;
                serde_json::from_value(value).map_err(|error| error.to_string())?
            }
        };
        validate(source, &result)?;
        Ok((result, parts))
    }
}

impl Host {
    /// Declaration facts for a captured input. `path` selects the provider, so
    /// an aliased file keeps the grammar its own extension names.
    pub(crate) async fn prepare_declarations(
        &self,
        path: &Path,
        captured: &super::CapturedSource,
        cancellation: &Cancellation,
    ) -> Result<PreparedFacts, String> {
        let source = captured.text()?;
        let (result, parts) = self.extract_with_parts(path, source, cancellation).await?;
        prepare(source, &result, &parts)
    }
}

fn span(range: &Range<usize>) -> protocol::Span {
    protocol::Span {
        start: range.start as u64,
        end: range.end as u64,
    }
}

/// Convert a first-party extraction to the `omnicaliber/declarations@1` wire form.
#[must_use]
pub(crate) fn wire(
    source: &str,
    extraction: &omnicaliber_syntax::Declarations,
) -> protocol::ExtractedDeclarations {
    protocol::ExtractedDeclarations {
        declarations: extraction
            .declarations
            .iter()
            .map(|declaration| protocol::SourceDeclaration {
                name: declaration.name.clone(),
                kind: match declaration.kind {
                    omnicaliber_syntax::Kind::Constant => protocol::DeclarationKind::Constant,
                    omnicaliber_syntax::Kind::Static => protocol::DeclarationKind::Static,
                    omnicaliber_syntax::Kind::Variable => protocol::DeclarationKind::Variable,
                    omnicaliber_syntax::Kind::Key => protocol::DeclarationKind::Key,
                },
                span: span(&declaration.span),
                name_span: span(&declaration.name_span),
                value_span: declaration.value_span.as_ref().map(span),
                value: value(&declaration.value),
                leading_comments: declaration
                    .leading_comments
                    .iter()
                    .map(|fragment| protocol::MappedText {
                        text: fragment.text.clone(),
                        span: span(&fragment.span),
                    })
                    .collect(),
            })
            .collect(),
        errors: extraction.errors.clone(),
        snapshot: (&Snapshot::new(source.as_bytes())).into(),
    }
}

/// The wire form of a typed declaration value.
#[must_use]
pub(crate) fn value(value: &Value) -> protocol::DeclarationValue {
    use protocol::DeclarationValue as Wire;
    match value {
        Value::String(text) => Wire::StringValue(protocol::StringValue {
            kind: "string".into(),
            value: text.clone(),
        }),
        Value::Number(number) => Wire::NumberValue(protocol::NumberValue {
            kind: "number".into(),
            value: number.clone(),
        }),
        Value::Boolean(flag) => Wire::BooleanValue(protocol::BooleanValue {
            kind: "boolean".into(),
            value: *flag,
        }),
        Value::Null => Wire::NullValue(protocol::NullValue {
            kind: "null".into(),
        }),
        Value::NotEvaluable(reason) => Wire::NotEvaluableValue(protocol::NotEvaluableValue {
            kind: "not-evaluable".into(),
            reason: reason.clone(),
        }),
    }
}

/// Read a wire value, requiring a known kind and a canonical number.
///
/// # Errors
/// Rejects unknown kinds, mismatched payloads, noncanonical numbers, and empty reasons.
pub(crate) fn typed(value: &protocol::DeclarationValue) -> Result<Value, String> {
    let wire = json!(value);
    let text = |key: &str| {
        wire[key]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| format!("declaration value lacks `{key}`"))
    };
    match wire["kind"].as_str() {
        Some("string") => Ok(Value::String(text("value")?)),
        Some("number") => {
            let number = text("value")?;
            if omnicaliber_syntax::canonical_decimal(&number).as_deref() != Some(number.as_str()) {
                return Err(format!("declaration number `{number}` is not canonical"));
            }
            Ok(Value::Number(number))
        }
        Some("boolean") => wire["value"]
            .as_bool()
            .map(Value::Boolean)
            .ok_or_else(|| "declaration value lacks `value`".into()),
        Some("null") => Ok(Value::Null),
        Some("not-evaluable") => {
            let reason = text("reason")?;
            if reason.is_empty() {
                return Err("not-evaluable declaration needs a reason".into());
            }
            Ok(Value::NotEvaluable(reason))
        }
        _ => Err("unknown declaration value kind".into()),
    }
}

pub(crate) fn validate(
    source: &str,
    result: &protocol::ExtractedDeclarations,
) -> Result<(), String> {
    if json!(result.snapshot) != json!(Snapshot::new(source.as_bytes())) {
        return Err("declaration snapshot mismatch".into());
    }
    let mut previous = 0;
    for declaration in &result.declarations {
        let envelope = super::comments::span(source, &declaration.span)?;
        if envelope.start < previous {
            return Err("declarations are not in source order".into());
        }
        previous = envelope.start;
        let within = |range: &protocol::Span| -> Result<(), String> {
            let range = super::comments::span(source, range)?;
            if range.start < envelope.start || range.end > envelope.end {
                return Err("declaration name or value lies outside its declaration".into());
            }
            Ok(())
        };
        within(&declaration.name_span)?;
        if let Some(value) = &declaration.value_span {
            within(value)?;
        }
        if declaration.name.is_empty() {
            return Err("declaration name is empty".into());
        }
        typed(&declaration.value)?;
        let mut end = 0;
        for fragment in &declaration.leading_comments {
            let range = super::comments::span(source, &fragment.span)?;
            if range.start < end
                || range.end > envelope.start
                || source[range.clone()] != fragment.text
            {
                return Err(
                    "leading comment is not ordered literal text before its declaration".into(),
                );
            }
            end = range.end;
        }
    }
    Ok(())
}

fn add_expressions(
    source: &str,
    syntax: &Declaration,
    index: usize,
    fact: &mut serde_json::Value,
    add: &mut impl FnMut(String, Range<usize>),
) -> Result<(), String> {
    if let Some(operator) = &syntax.operator {
        fact["operator"] = json!(operator);
    }
    for (field, nodes) in [("parts", &syntax.parts), ("operand", &syntax.operand)] {
        if nodes.is_empty() {
            continue;
        }
        let part_id = |n: usize| format!("{field}-{index}-{n}");
        let mut items = Vec::with_capacity(nodes.len());
        for (n, node) in nodes.iter().enumerate() {
            let id = part_id(n);
            add(
                id.clone(),
                super::comments::span(source, &span(&node.span))?,
            );
            let mut item = json!({"id": id});
            if let Some(parent) = node.parent {
                item["parent"] = json!(part_id(parent));
            }
            if let Some(key) = &node.key {
                item["key"] = json!(key);
                let range = node.key_span.as_ref().ok_or("missing static key span")?;
                let key_id = format!("{field}-key-{index}-{n}");
                add(key_id.clone(), super::comments::span(source, &span(range))?);
                item["key_id"] = json!(key_id);
            }
            if let Some((range, reference)) = &node.computed_key {
                let key_id = format!("{field}-computed-key-{index}-{n}");
                add(key_id.clone(), range.clone());
                item["computed_key_id"] = json!(key_id);
                item["computed_key_text"] = json!(&source[range.clone()]);
                if let Some(name) = reference {
                    item["computed_key_reference"] = json!(name);
                }
            }
            item["kind"] = match &node.kind {
                LiteralKind::Set => json!("set"),
                LiteralKind::Array => json!("array"),
                LiteralKind::Object => json!("object"),
                LiteralKind::Spread => json!("spread"),
                LiteralKind::Reference { name, .. } => {
                    item["reference"] = json!(name);
                    item["value"] = json!({"kind":"not-evaluable","reason":"identifier"});
                    json!("leaf")
                }
                LiteralKind::Leaf(leaf) => {
                    item["value"] = json!(value(leaf));
                    json!("leaf")
                }
            };
            items.push(item);
        }
        fact[field] = items.into();
    }
    Ok(())
}

/// Facts with opaque evidence IDs for each declaration, value, and leading comment.
pub(crate) fn prepare(
    source: &str,
    result: &protocol::ExtractedDeclarations,
    native: &[Declaration],
) -> Result<PreparedFacts, String> {
    let mut evidence = BTreeMap::new();
    let mut add = |id: String, range: Range<usize>| {
        evidence.insert(
            id,
            FactEvidence {
                span: range,
                source: None,
                mapped: None,
                role: "primary".into(),
                structured: None,
            },
        );
    };
    let mut declarations = Vec::new();
    for (index, declaration) in result.declarations.iter().enumerate() {
        let id = format!("declaration-{index}");
        add(
            id.clone(),
            super::comments::span(source, &declaration.span)?,
        );
        let mut fact = json!({"id": id, "name": declaration.name, "kind": declaration.kind,
            "value": declaration.value});
        if let Some(syntax) = native.get(index) {
            add_expressions(source, syntax, index, &mut fact, &mut add)?;
        }
        if let Some(range) = &declaration.value_span {
            let value_id = format!("value-{index}");
            add(value_id.clone(), super::comments::span(source, range)?);
            fact["value_id"] = json!(value_id);
        }
        if let (Some(first), Some(last)) = (
            declaration.leading_comments.first(),
            declaration.leading_comments.last(),
        ) {
            let comment_id = format!("comment-{index}");
            let start = super::comments::span(source, &first.span)?.start;
            let end = super::comments::span(source, &last.span)?.end;
            add(comment_id.clone(), start..end);
            let text: Vec<_> = declaration
                .leading_comments
                .iter()
                .map(|fragment| fragment.text.as_str())
                .collect();
            fact["comment"] = json!(text.join("\n"));
            fact["comment_id"] = json!(comment_id);
        }
        declarations.push(fact);
    }
    PreparedFacts::new(
        json!({"capability": CAPABILITY, "snapshot": result.snapshot,
            "complete": result.errors.is_empty(), "errors": result.errors,
            "declarations": declarations}),
        evidence,
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test fixtures")]
mod tests {
    use super::*;

    #[test]
    fn validation_rejects_transformed_comments_and_stray_ranges() {
        let source = "// note\nconst A: u8 = 1;\n";
        let mut result = wire(
            source,
            &omnicaliber_syntax::extract_declarations(source, Language::Rust),
        );
        validate(source, &result).unwrap();
        let facts = prepare(source, &result, &[]).unwrap().to_wire();
        assert_eq!(facts["declarations"][0]["comment"], "note");
        assert_eq!(
            facts["declarations"][0]["value"],
            json!({"kind":"number","value":"1"})
        );
        result.declarations[0].leading_comments[0].text = "changed".into();
        assert!(validate(source, &result).is_err());
        result.declarations[0].leading_comments.clear();
        result.declarations[0].value_span = Some(protocol::Span { start: 0, end: 2 });
        assert!(validate(source, &result).is_err());
    }
}
