//! Dependency facts over policy-bound source captures.
use super::facts::{FactEvidence, PreparedFacts};
use super::manifests::MAX_SOURCES;
use super::{Cancellation, CapturedSource, FactCache, Host, local_name, protocol};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Inventory {
    files: BTreeMap<String, String>,
    #[serde(default)]
    terminals: Vec<String>,
}

impl Host {
    pub(super) async fn prepare_code_input(
        &self,
        capability: &str,
        path: &std::path::Path,
        inventory: &Arc<CapturedSource>,
        cache: &mut FactCache,
        cancel: &Cancellation,
    ) -> Option<Result<PreparedFacts, String>> {
        if capability == super::declarations::CAPABILITY {
            return Some(self.prepare_declarations(path, inventory, cancel).await);
        }
        if matches!(
            capability,
            "omnicaliber/code-dependencies@1" | "omnicaliber/code-diagnostics@1"
        ) {
            Some(
                self.prepare_code_dependencies(capability, inventory, cache, cancel)
                    .await,
            )
        } else {
            None
        }
    }

    pub(super) async fn prepare_code_dependencies(
        &self,
        capability: &str,
        inventory: &Arc<CapturedSource>,
        cache: &mut FactCache,
        cancel: &Cancellation,
    ) -> Result<PreparedFacts, String> {
        let declaration: Inventory = serde_json::from_str(inventory.text()?)
            .map_err(|error| format!("invalid code inventory: {error}"))?;
        if declaration.files.is_empty() || declaration.files.len() > MAX_SOURCES {
            return Err(format!("code inventory requires 1 to {MAX_SOURCES} files"));
        }
        let selection = self
            .settings()
            .adapters
            .get(capability)
            .ok_or_else(|| format!("no adapter supplies {capability}"))?;
        let worker = self.plugins.adapter_worker(&selection.id)?;
        let mut captures = BTreeMap::new();
        let mut files = BTreeMap::new();
        let mut identities = BTreeMap::new();
        let mut outcomes = Vec::new();
        for (file, role) in &declaration.files {
            if cancel.cancelled() {
                return Err("cancelled".into());
            }
            if file.is_empty()
                || file.contains('\\')
                || file
                    .split('/')
                    .any(|part| part.is_empty() || part == "." || part == "..")
                || file.starts_with('/')
            {
                return Err("code inventory paths must be portable relative paths".into());
            }
            if role == "primary" {
                return Err("code files require named source roles".into());
            }
            let path = self.source_path(&inventory.path, role)?;
            match cache.sources.capture(&path).and_then(|capture| {
                capture.text()?;
                Ok(capture)
            }) {
                Ok(capture) => {
                    identities.insert(
                        file.clone(),
                        json!({"role":role,"path":capture.path,"snapshot":capture.snapshot}),
                    );
                    files.insert(
                        file.clone(),
                        protocol::DependencySource {
                            source: capture.text()?.into(),
                            snapshot: (&capture.snapshot).into(),
                        },
                    );
                    captures.insert(file.clone(), (role.clone(), capture));
                }
                Err(error) => {
                    identities.insert(file.clone(), json!({"role":role,"path":path,"error":error}));
                    outcomes.push(json!({"target":file,"status":"failed","reason":error}));
                }
            }
        }
        let (identity, response) = self
            .extract_code(
                worker,
                capability,
                selection,
                (files.into_iter().collect(), &declaration.terminals),
                cancel,
            )
            .await?;
        let projection = Projection {
            capability,
            inventory,
            identity,
            captures,
            identities,
            outcomes,
            selection: json!(selection),
            terminals: declaration.terminals,
        };
        if capability == "omnicaliber/code-diagnostics@1" {
            projection.diagnostics(response)
        } else {
            projection.dependencies(response, cancel)
        }
    }
    async fn extract_code(
        &self,
        worker: &super::Worker,
        capability: &str,
        selection: &crate::config::plugins::Selection,
        inventory: (
            std::collections::BTreeMap<String, protocol::DependencySource>,
            &[String],
        ),
        cancel: &Cancellation,
    ) -> Result<(String, Value), String> {
        let files = protocol::RecordDependencySource(inventory.0);
        if capability == "omnicaliber/code-diagnostics@1" {
            let mut request = protocol::ExtractCodeDiagnosticsRequest {
                operation:
                    protocol::ExtractCodeDiagnosticsRequestOperation::ExtractCodeDiagnostics1,
                protocol: worker.manifest.protocol.into(),
                request: super::requests::UNNUMBERED,
                export: local_name(&selection.id)?.into(),
                options: super::requests::object(&selection.options)?,
                files,
                terminals: inventory.1.to_vec(),
                request_identity: String::new(),
            };
            let identity = super::requests::identity(&request, false)?;
            request.request_identity = identity.clone();
            Ok((identity, self.call(worker, request, cancel, None).await?))
        } else {
            let mut request = protocol::ExtractDependenciesRequest {
                operation: protocol::ExtractDependenciesRequestOperation::ExtractDependencies1,
                protocol: worker.manifest.protocol.into(),
                request: super::requests::UNNUMBERED,
                export: local_name(&selection.id)?.into(),
                options: super::requests::object(&selection.options)?,
                files,
                terminals: inventory.1.to_vec(),
                request_identity: String::new(),
            };
            let identity = super::requests::identity(&request, false)?;
            request.request_identity = identity.clone();
            Ok((identity, self.call(worker, request, cancel, None).await?))
        }
    }
}

struct Projection<'a> {
    capability: &'a str,
    inventory: &'a CapturedSource,
    identity: String,
    captures: BTreeMap<String, (String, Arc<CapturedSource>)>,
    identities: BTreeMap<String, Value>,
    outcomes: Vec<Value>,
    selection: Value,
    terminals: Vec<String>,
}
impl Projection<'_> {
    fn diagnostics(self, response: Value) -> Result<PreparedFacts, String> {
        let Self {
            capability,
            inventory,
            identity,
            captures,
            identities,
            mut outcomes,
            selection,
            terminals: _,
        } = self;
        let extraction: protocol::ExtractedCodeDiagnostics = serde_json::from_value(response)
            .map_err(|error| format!("invalid scanner extraction: {error}"))?;
        let scanned: BTreeSet<_> = extraction.scanned.iter().collect();
        if extraction.request_identity != identity
            || extraction.producer.trim().is_empty()
            || extraction.coverage.trim().is_empty()
            || extraction.diagnostics.len() > 50_000
            || scanned.len() != extraction.scanned.len()
            || scanned != captures.keys().collect()
        {
            return Err("scanner identity or captured-file accounting mismatch".into());
        }
        let mut evidence = BTreeMap::new();
        let mut diagnostics = Vec::new();
        for (index, diagnostic) in extraction.diagnostics.iter().enumerate() {
            let (role, capture) = captures
                .get(&diagnostic.file)
                .ok_or("uncaptured scanner evidence")?;
            let span = super::comments::span(capture.text()?, &diagnostic.span)?;
            if diagnostic.message.trim().is_empty() {
                return Err("empty scanner diagnostic".into());
            }
            let id = format!("diagnostic-{index}");
            evidence.insert(
                id.clone(),
                FactEvidence {
                    span,
                    mapped: None,
                    source: Some(Arc::clone(capture)),
                    role: role.clone(),
                    structured: None,
                },
            );
            diagnostics.push(json!({"id":id,"message":diagnostic.message}));
        }
        for outcome in &extraction.outcomes {
            if !captures.contains_key(&outcome.target) || outcome.reason.trim().is_empty() {
                return Err("invalid scanner outcome".into());
            }
            outcomes.push(json!(outcome));
        }
        PreparedFacts::new(
            json!({"capability":capability,"snapshot":inventory.snapshot,
                "complete":outcomes.is_empty(),"coverage":extraction.coverage,
                "extraction":{"producer":extraction.producer,"adapter":selection,"captures":identities},
                "diagnostics":diagnostics,"outcomes":outcomes}),
            evidence,
        )
    }
    fn dependencies(self, response: Value, cancel: &Cancellation) -> Result<PreparedFacts, String> {
        let Self {
            capability: _,
            inventory,
            identity,
            captures,
            identities,
            mut outcomes,
            selection,
            terminals,
        } = self;
        let extraction: protocol::ExtractedDependencies = serde_json::from_value(response)
            .map_err(|error| format!("invalid dependency extraction: {error}"))?;
        if extraction.request_identity != identity || extraction.producer.trim().is_empty() {
            return Err("dependency extractor identity mismatch or missing producer".into());
        }
        let scanned: BTreeSet<_> = extraction.scanned.iter().collect();
        if scanned.len() != extraction.scanned.len() || scanned != captures.keys().collect() {
            return Err("dependency extractor did not account for every captured file".into());
        }
        if extraction.nodes.len() > 10_000 || extraction.imports.len() > 50_000 {
            return Err("dependency graph exceeds 10000 nodes or 50000 imports".into());
        }
        let mut nodes = BTreeMap::new();
        for node in &extraction.nodes {
            if node.id.is_empty() || nodes.insert(&node.id, node).is_some() {
                return Err("empty or duplicate dependency node".into());
            }
            if let Some(file) = &node.file {
                if !captures.contains_key(file) {
                    return Err("dependency node references an uncaptured file".into());
                }
            } else if node.kind.to_string() == "module" {
                return Err("module dependency node lacks a captured file".into());
            }
            if node.kind.to_string() == "unresolved" {
                outcomes.push(json!({"target":node.id,"status":"inconclusive","reason":"unresolved dependency"}));
            }
        }
        for outcome in &extraction.outcomes {
            if outcome.reason.trim().is_empty()
                || !(nodes.contains_key(&outcome.target) || captures.contains_key(&outcome.target))
            {
                return Err("invalid dependency extraction outcome".into());
            }
            outcomes.push(json!(outcome));
        }
        let mut evidence = BTreeMap::new();
        let mut edges = Vec::new();
        for (index, import) in extraction.imports.iter().enumerate() {
            if cancel.cancelled() {
                return Err("cancelled".into());
            }
            let node = nodes
                .get(&import.source)
                .ok_or("unknown importing module")?;
            if !nodes.contains_key(&import.target) || node.file.as_ref() != Some(&import.file) {
                return Err("dependency edge endpoint or source file mismatch".into());
            }
            let (role, capture) = captures
                .get(&import.file)
                .ok_or("uncaptured import evidence")?;
            let span = super::comments::span(capture.text()?, &import.span)?;
            let id = format!("import-{index}");
            evidence.insert(
                id.clone(),
                FactEvidence {
                    span,
                    mapped: None,
                    source: Some(Arc::clone(capture)),
                    role: role.clone(),
                    structured: None,
                },
            );
            edges.push(json!({"source":import.source,"target":import.target,"kind":import.kind,"evidence":id}));
        }
        PreparedFacts::new(
            json!({
                "capability":"omnicaliber/code-dependencies@1","snapshot":inventory.snapshot,
                "complete":outcomes.is_empty(),"coverage":"declared files, standard library, and explicit terminal boundaries; no runtime execution",
                "extraction":{"producer":extraction.producer,"adapter":selection,"captures":identities,"terminals":terminals},
                "nodes":extraction.nodes,"edges":edges,"outcomes":outcomes,
            }),
            evidence,
        )
    }
}
