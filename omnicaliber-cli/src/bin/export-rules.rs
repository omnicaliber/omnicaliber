//! Export rule-owned metadata and schemas without constructing evaluators.
use std::{fmt::Write as _, path::Path};

use omnicaliber_core::rule_definition::{Registry, markdown_text};
use serde_json::{Value, json};

fn update(path: &Path, expected: &str, check: bool) -> Result<(), String> {
    if check {
        let actual = std::fs::read_to_string(path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        if actual != expected {
            return Err(format!(
                "{} is stale; run bash tools/rule-codegen/generate.sh",
                path.display()
            ));
        }
    } else {
        std::fs::write(path, expected).map_err(|error| format!("{}: {error}", path.display()))?;
    }
    Ok(())
}

fn relocate_refs(value: &mut Value, prefix: &str) {
    match value {
        Value::Object(object) => {
            for (key, value) in object {
                if key == "$ref"
                    && let Some(reference) =
                        value.as_str().and_then(|value| value.strip_prefix('#'))
                {
                    *value = Value::String(format!("{prefix}{reference}"));
                } else {
                    relocate_refs(value, prefix);
                }
            }
        }
        Value::Array(values) => values
            .iter_mut()
            .for_each(|value| relocate_refs(value, prefix)),
        _ => {}
    }
}

fn pointer_key(value: &str) -> String {
    value.replace('~', "~0").replace('/', "~1")
}

/// Rule IDs that only a plugin manifest can describe. The `omnicaliber` scope is
/// closed, so a misspelled first-party ID still fails.
const WORKER_RULE_ID: &str = r"^(?!(?:omnicaliber|builtin)/)[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$";

fn config_schema(root: &Path, registry: &Registry) -> Result<Value, String> {
    let source = std::fs::read_to_string(root.join("schemas/omnicaliber-base.schema.json"))
        .map_err(|error| error.to_string())?;
    let mut schema: Value = serde_json::from_str(&source).map_err(|error| error.to_string())?;
    let mut rules = serde_json::Map::new();
    let mut patches = serde_json::Map::new();
    for descriptor in registry.definitions() {
        let metadata = descriptor.metadata();
        let id = metadata.id();
        let key = format!("options:{id}");
        let reference = format!("#/$defs/{}", pointer_key(&key));
        let mut options = descriptor.options_schema().clone();
        relocate_refs(&mut options, &reference);
        schema["$defs"][&key] = options;
        let mut properties = json!({
            "enabled": {"type": "boolean", "default": true},
            "allow_inline_suppression": {"type": "boolean", "default": true},
            "severity": {"$ref": "#/$defs/severityPatch"},
            "requires": {"anyOf": [{"$ref": "#/$defs/conceptualType"}, {"type": "null"}]},
            "derivations": {"anyOf": [{"$ref": "#/$defs/derivations"}, {"type": "null"}]},
            "options": {"$ref": reference},
            "confidence_threshold": {"type": "null"},
        });
        if metadata.supports_confidence_threshold() {
            properties["confidence_threshold"] =
                json!({"$ref": "#/$defs/confidenceThresholdPatch"});
        }
        let mut envelope =
            json!({"type": "object", "additionalProperties": false, "properties": properties});
        if descriptor
            .options_schema()
            .get("required")
            .and_then(Value::as_array)
            .is_some_and(|required| !required.is_empty())
        {
            envelope["anyOf"] = json!([
                {"required": ["options"]},
                {"required": ["enabled"], "properties": {"enabled": {"const": false}}}
            ]);
        }
        rules.insert(id.to_owned(), envelope);
        let mut patch = json!({
            "type": "object", "additionalProperties": false,
            "properties": {
                "enabled": {"type": ["boolean", "null"]},
                "allow_inline_suppression": {"type": ["boolean", "null"]},
                "requires": {"anyOf": [{"$ref": "#/$defs/conceptualType"}, {"type": "null"}]},
                "derivations": {"anyOf": [{"$ref": "#/$defs/derivations"}, {"type": "null"}]},
                "severity": {"$ref": "#/$defs/severityPatch"},
                "options": {"anyOf": [{"$ref": reference}, {"type": "null"}]},
                "confidence_threshold": {"type": "null"},
            },
        });
        if metadata.supports_confidence_threshold() {
            patch["properties"]["confidence_threshold"] =
                json!({"$ref": "#/$defs/confidenceThresholdPatch"});
        }
        patches.insert(id.to_owned(), patch);
    }
    schema["$defs"]["rules"] = json!({
        "type": "object", "additionalProperties": false, "properties": rules,
        "patternProperties": {WORKER_RULE_ID: {"$ref": "#/$defs/workerRule"}},
    });
    schema["$defs"]["rulePatches"] = json!({
        "type": "object", "additionalProperties": false, "properties": patches,
        "patternProperties": {WORKER_RULE_ID: {"$ref": "#/$defs/workerRulePatch"}},
    });
    schema["$comment"] = json!(
        "Generated by export-rules from the engine template and rule-owned definitions. Run bash tools/rule-codegen/generate.sh."
    );
    Ok(schema)
}

fn run() -> Result<(), String> {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let check = match arguments.as_slice() {
        [] => false,
        [argument] if argument == "--check" => true,
        _ => return Err("usage: export-rules [--check]".into()),
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let registry = Registry::new(
        omnicaliber_core::rules::suite()
            .into_iter()
            .chain(rules_standard::suite())
            .chain(rules_engineering::suite())
            .chain(rules_contrib::suite())
            .chain(rules_unslop::suite()),
    )?;
    let mut config = serde_json::to_string_pretty(&config_schema(&root, &registry)?)
        .map_err(|error| error.to_string())?;
    config.push('\n');
    update(
        &root.join("schemas/omnicaliber.schema.json"),
        &config,
        check,
    )?;
    let browser = registry.for_browser();
    for (name, profile) in [("native", &registry), ("browser", &browser)] {
        let mut serialized =
            serde_json::to_string_pretty(&profile.catalog()).map_err(|error| error.to_string())?;
        serialized.push('\n');
        update(
            &root.join(format!("schemas/rules-{name}.json")),
            &serialized,
            check,
        )?;
    }
    let schemas: serde_json::Map<_, _> = registry
        .definitions()
        .map(|descriptor| {
            let id = descriptor.metadata().id();
            let mut options = descriptor.options_schema().clone();
            relocate_refs(&mut options, &format!("#/properties/{}", pointer_key(id)));
            (id.to_owned(), options)
        })
        .collect();
    let mut schemas = serde_json::to_string_pretty(&json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "First-party rule options",
        "type": "object",
        "additionalProperties": false,
        "properties": schemas,
    }))
    .map_err(|error| error.to_string())?;
    schemas.push('\n');
    update(
        &root.join("schemas/rule-options.schema.json"),
        &schemas,
        check,
    )?;
    write_reference(&root, &registry, check)
}

fn fix_markdown(text: &str) -> String {
    text.lines()
        .map(|line| {
            if line.starts_with('{') && serde_json::from_str::<serde_json::Value>(line).is_ok() {
                format!("\n```json\n{line}\n```\n")
            } else {
                markdown_text(line)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn write_reference(root: &Path, registry: &Registry, check: bool) -> Result<(), String> {
    let mut documentation = String::from(
        "---\ndocumentation-type: reference\ntitle: Rules\ndescription: First-party rules, their default severity, and their required analysis.\n---\n\n<!-- Generated from rule definitions by `bash tools/rule-codegen/generate.sh`. Do not edit. -->\n",
    );
    for descriptor in registry.definitions() {
        let metadata = descriptor.metadata();
        let docs = metadata.docs();
        let origin = descriptor.provenance();
        write!(
            &mut documentation,
            "\n## `{}`\n\n{}\n\n{}\n\n{}\n\n",
            metadata.id(),
            markdown_text(docs.summary),
            markdown_text(docs.rationale),
            fix_markdown(docs.fix),
        )
        .map_err(|error| error.to_string())?;
        if !docs.limitations.is_empty() {
            documentation.push_str("Limitations:\n\n");
            for limitation in docs.limitations {
                writeln!(&mut documentation, "- {}", markdown_text(limitation))
                    .map_err(|error| error.to_string())?;
            }
            documentation.push('\n');
        }
        writeln!(
            &mut documentation,
            "Suite: `{}`. Maturity: `{}`. Maintainer: {}. Attribution: {}.\n\n{}Default severity: `{}`. Required analysis: `{}`. Locality: `{}`.",
            origin.suite,
            origin.maturity(),
            markdown_text(origin.maintainer),
            markdown_text(origin.attribution),
            if metadata.on_by_default {
                "On by default. "
            } else {
                ""
            },
            metadata.default_severity().id(),
            metadata.analysis().id(),
            metadata.locality().id()
        )
        .map_err(|error| error.to_string())?;
    }
    update(
        &root.join("docs-site/src/content/docs/reference/rules.md"),
        &documentation,
        check,
    )
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
