//! Host-installed transports for protocol-2 components.
use super::{Host, Worker, calls};
use crate::{
    artifacts::{
        evidence::Snapshot,
        image::{Document, Recognition},
    },
    config::{
        Config,
        plugins::{self, Manifest, Selection},
    },
    ocr::OcrBackend,
};
use base64::Engine as _;
use serde_json::{Value, json};
use std::sync::Arc;

/// A host-owned instance factory. A checkout cannot supply this transport.
pub trait Component: Send + Sync + std::fmt::Debug {
    /// Execute one request in a fresh instance.
    ///
    /// # Errors
    /// Reports unavailable components, traps and resource exhaustion.
    fn invoke(&self, request: Value) -> Result<Value, String>;
}

impl Config {
    /// Reject repository-defined programs and auxiliary file sources.
    ///
    /// # Errors
    /// Reports any program pin, source or configured executable.
    pub fn sandbox_only(&self) -> Result<(), String> {
        if !self.plugins.is_empty()
            || !self.sources.is_empty()
            || self
                .extractors
                .0
                .values()
                .flatten()
                .any(|e| e.command.is_some())
        {
            return Err(
                "sandbox-only policy rejects command plugins, sources and executable paths".into(),
            );
        }
        Ok(())
    }

    /// Register only the declarations that the host approved for this run.
    ///
    /// # Errors
    /// Reports incompatible declarations, duplicate adapters and invalid IDs.
    pub fn register_component(
        &mut self,
        declaration: Value,
        digest: String,
        formats: Vec<(String, String)>,
    ) -> Result<(), String> {
        let mut manifest: Manifest =
            serde_json::from_value(declaration).map_err(|e| e.to_string())?;
        plugins::identity(&manifest.id)?;
        plugins::version(&manifest.version)?;
        if matches!(manifest.id.as_str(), "builtin" | "omnicaliber")
            || self.component.is_some()
            || manifest.protocol != 2
            || !manifest.command.is_empty()
            || manifest.browser_module.is_some()
            || manifest.encoding.is_some()
            || !manifest.reporters.is_empty()
            || !manifest.fetchers.is_empty()
            || manifest.rules.values().any(|r| {
                r.requires != ["prose"]
                    || !r.services.is_empty()
                    || !r.inputs.is_empty()
                    || !r.sets.is_empty()
            })
            || manifest.adapters.values().any(|a| a.provides != ["prose"])
        {
            return Err("unsupported component declaration".into());
        }
        for (extension, export) in formats {
            if !manifest.adapters.contains_key(&export) || self.formats.contains_key(&extension) {
                return Err(format!("unknown or conflicting adapter for {extension}"));
            }
            self.formats.insert(
                extension,
                Selection {
                    id: format!("{}/{export}", manifest.id),
                    options: json!({}),
                },
            );
        }
        manifest.component_digest = Some(digest);
        self.component = Some(manifest);
        Ok(())
    }
}

fn project(request: &Value, export: &str) -> Result<Value, String> {
    let mut message = json!({
        "protocol":2, "request":1, "snapshot":request["snapshot"]
    });

    match request["operation"].as_str() {
        Some("check") => {
            let check = request["checks"]
                .as_array()
                .and_then(|items| items.iter().find(|item| item["export"] == export))
                .ok_or("missing approved rule")?;
            message["operation"] = json!("check");
            if request["cache_enabled"] == true {
                message["cache_enabled"] = json!(true);
            }
            message["root"] = json!("/");
            message["checks"] = json!([check]);
            message["prose"] = request["prose"].clone();
        }
        Some("adapt") if request["export"] == export => {
            message["operation"] = json!("adapt");
            message["export"] = json!(export);
            message["source"] = request["source"].clone();
            message["options"] = request["options"].clone();
        }
        _ => return Err("unsupported component operation".into()),
    }
    Ok(message)
}

impl Host {
    /// Attach a transport to the registered component and optional OCR derivation.
    ///
    /// # Errors
    /// Rejects a missing registration or conflicting extractor.
    pub fn with_component(
        mut self,
        transport: Arc<dyn Component>,
        ocr: Option<String>,
    ) -> Result<Self, String> {
        if let Some(export) = ocr {
            let manifest = self
                .settings()
                .component
                .as_ref()
                .ok_or("missing component")?;
            if self.settings().extractors.0.contains_key("image-ocr") {
                return Err("conflicting image-ocr registration".into());
            }
            self.extractors.install_ocr(ComponentOcr {
                worker: self.plugins.workers[&manifest.id].clone(),
                export,
                transport: transport.clone(),
            })?;
        }
        self.component = Some(transport);
        Ok(self)
    }

    pub(super) async fn component_call(
        &self,
        worker: &Worker,
        request: &Result<Value, String>,
        export: &str,
    ) -> Result<Value, String> {
        let transport = self.component.clone().ok_or("missing sandbox transport")?;
        let mut message = project(request.as_ref().map_err(Clone::clone)?, export)?;
        let cache = self.partition(worker);
        let answer = tokio::task::spawn_blocking(move || {
            let mut ids = std::collections::BTreeSet::new();
            loop {
                let answer = transport.invoke(message.clone())?;
                if message["operation"] != "check" || answer["operation"] != "cache@1" {
                    return Ok::<_, String>(answer);
                }
                let id = answer["id"]
                    .as_str()
                    .ok_or("missing cache callback id")?
                    .to_owned();
                if id.is_empty() || id.len() > 128 || !ids.insert(id.clone()) || ids.len() > 4 {
                    return Err("invalid or excessive component cache callbacks".into());
                }
                let result = super::cache::answer(cache.as_ref(), answer);
                message["cache_reply"] = json!({"id":id,"result":result});
            }
        })
        .await
        .map_err(|e| e.to_string())??;
        let result = calls::result(worker, 1, export, answer)??;
        for field in ["findings", "fragments"] {
            if result[field]
                .as_array()
                .is_some_and(|items| items.len() > 4096)
            {
                return Err(format!("too many {field}"));
            }
        }
        Ok(result)
    }
}

#[derive(Clone)]
pub(crate) struct ComponentOcr {
    worker: Worker,
    export: String,
    transport: Arc<dyn Component>,
}

impl ComponentOcr {
    pub(crate) fn identity(&self) -> Value {
        let manifest = &self.worker.manifest;
        json!({
            "backend":"component","id":manifest.id,"version":manifest.version,
            "sha256":manifest.component_digest,"export":self.export,"language":"eng"
        })
    }
}

impl std::fmt::Debug for ComponentOcr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("ComponentOcr").field(&self.export).finish()
    }
}
impl PartialEq for ComponentOcr {
    fn eq(&self, other: &Self) -> bool {
        self.identity() == other.identity()
    }
}
impl Eq for ComponentOcr {}

impl OcrBackend for ComponentOcr {
    fn recognize(&self, image: &[u8], language: &str) -> Result<Document, String> {
        crate::ocr::validate_image(image)?;
        if image.len() > 8 * 1024 * 1024 {
            return Err("image exceeds 8 MiB".into());
        }
        let snapshot = Snapshot::new(image);
        let response = self.transport.invoke(json!({
            "protocol":2, "operation":"image-ocr", "request":1, "export":self.export,
            "snapshot":snapshot.digest(), "language":language,
            "data_base64":base64::engine::general_purpose::STANDARD.encode(image)
        }))?;
        let result = calls::result(&self.worker, 1, &self.export, response)??;
        if result["snapshot"] != snapshot.digest()
            || result["complete"] != true
            || result["schema"] != "recognition@1"
        {
            return Err("incomplete OCR, wrong snapshot or unknown view schema".into());
        }
        let recognition: Recognition =
            serde_json::from_value(result["view"].clone()).map_err(|e| e.to_string())?;
        if recognition.words.len() > 4096 {
            return Err("too many OCR words".into());
        }
        Document::from_recognition(recognition)?.with_snapshot(image, &self.worker.manifest.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn only_approved_prose_reaches_a_rule() -> Result<(), String> {
        let request = json!({"operation":"check","root":"secret","path":"secret","source":"secret",
            "data_base64":"secret","checks":[{"export":"a"},{"export":"b","options":{"key":"secret"}}],
            "prose":{"text":"visible"}});
        let projected = project(&request, "a")?;
        assert!(!projected.to_string().contains("secret"));
        assert_eq!(projected["prose"]["text"], "visible");
        assert!(project(&request, "c").is_err());
        Ok(())
    }

    #[derive(Debug)]
    struct Partial;

    impl Component for Partial {
        fn invoke(&self, request: Value) -> Result<Value, String> {
            assert!(request["data_base64"].is_string());
            Ok(
                json!({"id":"ocr","request":1,"version":"1.0.0","protocol":2,"export":"glyph",
                "result":{"complete":false,"snapshot":request["snapshot"],"schema":"recognition@1",
                    "view":{"width":1,"height":1,"words":[]}}}),
            )
        }
    }

    #[test]
    fn incomplete_ocr_is_not_a_clean_empty_transcript() -> Result<(), serde_json::Error> {
        let worker = Worker {
            manifest: serde_json::from_value(json!({"id":"ocr","version":"1.0.0","protocol":2}))?,
            directory: std::path::PathBuf::new(),
            timeout: Duration::from_secs(1),
        };
        let backend = ComponentOcr {
            worker,
            export: "glyph".into(),
            transport: Arc::new(Partial),
        };
        let outcome = backend.recognize(b"\x89PNG\r\n\x1a\n", "eng");
        assert!(matches!(outcome,Err(e) if e.contains("incomplete OCR")));
        Ok(())
    }

    #[test]
    fn ocr_identity_tracks_the_component_and_export() -> Result<(), String> {
        use crate::extractors::{ConfiguredPrograms, ExtractorConfig};
        let mut extractors = ExtractorConfig::default()
            .resolve(std::path::Path::new("."), ConfiguredPrograms::Allowed)?;
        let mut manifest: Manifest =
            serde_json::from_value(json!({"id":"ocr","version":"1.0.0","protocol":2}))
                .map_err(|e| e.to_string())?;
        let mut install = |digest: &str, export: &str| -> Result<Value, String> {
            manifest.component_digest = Some(digest.into());
            let worker = Worker {
                manifest: manifest.clone(),
                directory: std::path::PathBuf::new(),
                timeout: Duration::from_secs(1),
            };
            extractors.install_ocr(ComponentOcr {
                worker,
                export: export.into(),
                transport: Arc::new(Partial),
            })?;
            let resolved = extractors.get("image-ocr").ok_or("missing OCR")?;
            assert!(resolved.executable.is_none());
            Ok(resolved.identity())
        };
        let first = install("a", "glyph")?;
        assert_ne!(first, install("b", "glyph")?);
        assert_ne!(first, install("a", "other")?);
        Ok(())
    }

    #[test]
    fn checkout_cannot_supply_commands_or_development_grants() -> Result<(), serde_json::Error> {
        for value in [
            json!({"rules":{},"plugins":[{"manifest":"run.json","version":"1.0.0"}]}),
            json!({"rules":{},"sources":{"extra":"secret"}}),
            json!({"rules":{},"extractors":{"image-ocr":{"backend":"command","command":"run"}}}),
        ] {
            assert!(
                serde_json::from_value::<Config>(value)?
                    .sandbox_only()
                    .is_err()
            );
        }
        assert!(
            serde_json::from_value::<Config>(json!({"rules":{},"allow_development":true})).is_err()
        );
        Ok(())
    }
}
