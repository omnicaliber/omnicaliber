//! Host-installed transports for protocol-2 components.
use super::{Cancellation, Host, Worker, calls};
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
    /// Reset failures scoped to the previous check when a host attaches this transport.
    fn begin_check(&self) {}

    /// Identify every OCR dependency outside the registered component bytes.
    /// Return None unless the approved transport is available and the same
    /// inputs and settings always produce the same recognition.
    ///
    /// # Errors
    /// Report cancellation or a failed sandbox startup before lookup.
    fn ocr_cache_dependencies(&self, _: &Cancellation) -> Result<Option<Value>, String> {
        Ok(None)
    }

    /// Execute one request in a fresh instance.
    ///
    /// # Errors
    /// Reports unavailable components, traps and resource exhaustion.
    fn invoke(&self, request: Value, cancel: &Cancellation) -> Result<Value, String>;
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
        transport.begin_check();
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
                let answer = transport.invoke(message.clone(), &Cancellation::default())?;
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

struct ComponentRecognition {
    ocr: ComponentOcr,
    cancel: Cancellation,
    cache: Option<crate::view_cache::ViewCache>,
}

impl OcrBackend for ComponentRecognition {
    fn recognize(&self, image: &[u8], language: &str) -> Result<Document, String> {
        crate::ocr::validate_image(image)?;
        if image.len() > 8 * 1024 * 1024 {
            return Err("image exceeds 8 MiB".into());
        }
        let snapshot = Snapshot::new(image);
        let ocr = &self.ocr;
        let validate = |response: Value| {
            let document = ocr.validate(response.clone(), &snapshot, image)?;
            Ok::<_, String>((response, document))
        };
        let build = || {
            let response = ocr.transport.invoke(
                json!({
                    "protocol":2, "operation":"image-ocr", "request":1, "export":ocr.export,
                    "snapshot":snapshot.digest(), "language":language,
                    "data_base64":base64::engine::general_purpose::STANDARD.encode(image)
                }),
                &self.cancel,
            )?;
            validate(response)
        };
        let (_, document) = if let Some(cache) = &self.cache {
            if let Some(dependencies) = ocr
                .cache_dependencies(&self.cancel)
                .inspect_err(|_| cache.skip_ocr(image, language))?
            {
                cache.reuse_as(
                    "image-ocr",
                    image,
                    &("image-ocr@1", ocr.identity(), language, dependencies),
                    build,
                    |response| validate(response).ok(),
                    |(response, _)| Ok((response, None)),
                )?
            } else {
                cache.skip_ocr(image, language);
                build()?
            }
        } else {
            build()?
        };
        Ok(document)
    }
}

impl ComponentOcr {
    pub(crate) fn backend(
        &self,
        cache: Option<crate::view_cache::ViewCache>,
        cancel: &Cancellation,
    ) -> Box<dyn OcrBackend + Send + Sync> {
        Box::new(ComponentRecognition {
            ocr: self.clone(),
            cancel: cancel.clone(),
            cache,
        })
    }

    fn cache_dependencies(&self, cancel: &Cancellation) -> Result<Option<Value>, String> {
        if !self
            .worker
            .manifest
            .component_digest
            .as_ref()
            .is_some_and(|digest| {
                digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
            })
        {
            return Ok(None);
        }
        self.transport.ocr_cache_dependencies(cancel)
    }

    fn validate(
        &self,
        response: Value,
        snapshot: &Snapshot,
        image: &[u8],
    ) -> Result<Document, String> {
        let mut result = calls::result(&self.worker, 1, &self.export, response)??;
        if result["snapshot"] != snapshot.digest()
            || result["complete"] != true
            || result["schema"] != "recognition@1"
        {
            return Err("incomplete OCR, wrong snapshot or unknown view schema".into());
        }
        let recognition: Recognition =
            serde_json::from_value(result["view"].take()).map_err(|e| e.to_string())?;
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

    use crate::{artifacts::text::TextSource as _, view_cache::ViewCache};
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

    const IMAGE: &[u8] = b"\x89PNG\r\n\x1a\nprivate";

    #[derive(Debug, Default)]
    struct Reader {
        calls: AtomicUsize,
        model: Option<&'static str>,
        failures: bool,
    }

    impl Component for Reader {
        fn ocr_cache_dependencies(&self, _: &Cancellation) -> Result<Option<Value>, String> {
            Ok(self.model.map(Value::from))
        }

        fn invoke(&self, request: Value, _: &Cancellation) -> Result<Value, String> {
            let call = self.calls.fetch_add(1, Relaxed);
            assert!(call < 12);
            let mut result = json!({"complete":true,"snapshot":request["snapshot"],"schema":"recognition@1",
                "view":{"width":2,"height":1,"words":[{"text":"private","line":1,
                    "bounds":{"x":1,"y":0,"width":1,"height":1}}]}});
            if self.failures {
                match call {
                    0 => return Err("trap".into()),
                    1 => result["complete"] = json!(false),
                    2 => result["snapshot"] = json!("stale"),
                    3 => result["schema"] = json!("other"),
                    4 => result["view"]["words"][0]["bounds"]["width"] = json!(2),
                    5 => {
                        result["view"]["words"] =
                            json!(vec![result["view"]["words"][0].clone(); 4097]);
                    }
                    _ => {}
                }
            }
            Ok(
                json!({"id":"ocr","request":1,"version":"1.0.0","protocol":2,
                "export":request["export"],"result":result}),
            )
        }
    }

    fn component(reader: Arc<Reader>) -> Result<ComponentOcr, String> {
        let mut manifest: Manifest =
            serde_json::from_value(json!({"id":"ocr","version":"1.0.0","protocol":2}))
                .map_err(|e| e.to_string())?;
        manifest.component_digest = Some("a".repeat(64));
        Ok(ComponentOcr {
            worker: Worker {
                manifest,
                directory: std::path::PathBuf::new(),
                timeout: Duration::from_secs(1),
            },
            export: "glyph".into(),
            transport: reader,
        })
    }

    #[test]
    fn component_ocr_retries_until_valid_and_restores_evidence() -> Result<(), String> {
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        let reader = Arc::new(Reader {
            model: Some("model"),
            failures: true,
            ..Reader::default()
        });
        let ocr = component(reader.clone())?;
        let open = || ViewCache::new(dir.path(), "test", Duration::from_secs(60));
        let check = || {
            ocr.backend(Some(open()), &Cancellation::default())
                .recognize(IMAGE, "eng")
        };
        for _ in 0..6 {
            assert!(check().is_err());
        }
        let first = check()?;
        let hit = check()?;
        assert_eq!(reader.calls.load(Relaxed), 7);
        assert_eq!(hit.source(), "private");
        assert_eq!(hit.original_snapshot()?, Snapshot::new(IMAGE));
        assert_eq!(hit.words()[0].bounds, first.words()[0].bounds);
        assert_eq!(hit.words()[0].span, first.words()[0].span);
        let backend = ocr.backend(Some(open()), &Cancellation::default());
        assert!(backend.recognize(b"bad", "eng").is_err());
        let mut large = IMAGE.to_vec();
        large.resize((8 << 20) + 1, 0);
        assert!(backend.recognize(&large, "eng").is_err());
        assert_eq!(reader.calls.load(Relaxed), 7);
        let other = tempfile::tempdir().map_err(|e| e.to_string())?;
        for cache in [
            ViewCache::new(other.path(), "test", Duration::from_secs(60)),
            ViewCache::new(dir.path(), "other", Duration::from_secs(60)),
            ViewCache::new(dir.path(), "test", Duration::ZERO),
        ] {
            ocr.backend(Some(cache), &Cancellation::default())
                .recognize(IMAGE, "eng")?;
        }
        assert_eq!(reader.calls.load(Relaxed), 10);
        Ok(())
    }

    #[test]
    fn component_ocr_reuses_only_identified_dependencies() -> Result<(), String> {
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        let mut cache = ViewCache::new(dir.path(), "test", Duration::from_secs(60));
        let diagnostics = crate::cache_diagnostics::Diagnostics::new([1; 32], "test");
        cache.diagnostics = Some(diagnostics.clone());
        let reader = Arc::new(Reader {
            model: Some("first"),
            ..Reader::default()
        });
        let mut ocr = component(reader.clone())?;
        let run = |ocr: &ComponentOcr, image: &[u8], language: &str| {
            ocr.backend(Some(cache.clone()), &Cancellation::default())
                .recognize(image, language)
        };
        run(&ocr, IMAGE, "eng")?;
        run(&ocr, IMAGE, "eng")?;
        run(&ocr, IMAGE, "fra")?;
        run(&ocr, b"\xff\xd8\xff", "eng")?;
        ocr.export = "other".into();
        run(&ocr, IMAGE, "eng")?;
        ocr.worker.manifest.component_digest = Some("b".repeat(64));
        run(&ocr, IMAGE, "eng")?;
        assert_eq!(reader.calls.load(Relaxed), 5);
        let mut renamed = ocr.clone();
        renamed.worker.manifest.id = "different".into();
        assert!(run(&renamed, IMAGE, "eng").is_err());
        let mut updated = ocr.clone();
        updated.worker.manifest.version = "2.0.0".into();
        assert!(run(&updated, IMAGE, "eng").is_err());
        assert_eq!(reader.calls.load(Relaxed), 7);
        ocr.transport = Arc::new(Reader {
            model: Some("second"),
            ..Reader::default()
        });
        run(&ocr, IMAGE, "eng")?;
        ocr.transport = Arc::new(Reader::default());
        run(&ocr, IMAGE, "eng")?;
        ocr.worker.manifest.component_digest = None;
        ocr.transport = reader;
        run(&ocr, IMAGE, "eng")?;
        assert_eq!(cache.statistics(), (1, 8, 2));
        let report = diagnostics.report().to_string();
        for outcome in ["hit", "absent", "unsupported"] {
            assert!(report.contains(outcome));
        }
        assert!(!report.contains("private"));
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
                transport: Arc::new(Reader::default()),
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
