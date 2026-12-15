//! Load captured website facts and verify image bytes before rule execution.
use crate::artifacts::{evidence::Snapshot, website::Document};
use serde::Deserialize;
use std::{collections::BTreeMap, path::Path};

#[derive(Deserialize)]
struct Manifest {
    version: u32,
    complete: bool,
    errors: Vec<String>,
    artifacts: Vec<Artifact>,
}
#[derive(Deserialize)]
struct Artifact {
    path: String,
    bytes: usize,
    sha256: String,
}
fn verified(root: &Path, manifest: &Manifest, file: &str) -> Result<Vec<u8>, String> {
    if Path::new(file)
        .components()
        .any(|part| !matches!(part, std::path::Component::Normal(_)))
    {
        return Err(format!("invalid capture artifact path: {file}"));
    }
    let matches: Vec<_> = manifest
        .artifacts
        .iter()
        .filter(|a| a.path == file)
        .collect();
    let [artifact] = matches.as_slice() else {
        return Err(format!("missing or duplicate capture artifact: {file}"));
    };
    if artifact.bytes > 16 * 1024 * 1024 {
        return Err(format!("capture artifact too large: {file}"));
    }
    let path = root
        .join(file)
        .canonicalize()
        .map_err(|e| format!("{file}: {e}"))?;
    if !path.starts_with(root) {
        return Err(format!("artifact escapes capture directory: {file}"));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("{file}: {e}"))?;
    let snapshot = Snapshot::new(&bytes);
    if bytes.len() != artifact.bytes || snapshot.digest() != artifact.sha256 {
        return Err(format!("capture identity mismatch: {file}"));
    }
    Ok(bytes)
}

/// Read the website capture in the directory at `path`.
///
/// # Errors
/// Reports a capture that is missing, unreadable, or invalid.
pub fn load(path: &Path) -> Result<Document, String> {
    let path = path.canonicalize().map_err(|error| error.to_string())?;
    let root = path
        .parent()
        .ok_or("website input has no capture directory")?;
    let manifest: Manifest = serde_json::from_slice(
        &std::fs::read(root.join("manifest.json")).map_err(|error| error.to_string())?,
    )
    .map_err(|error| error.to_string())?;
    if manifest.version != 1 {
        return Err("unsupported website manifest version".into());
    }
    let file = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("invalid website capture filename")?;
    let source =
        String::from_utf8(verified(root, &manifest, file)?).map_err(|error| error.to_string())?;
    let inventory = Document::parse(source.clone(), BTreeMap::new(), Vec::new())?;
    let images = inventory
        .records()
        .iter()
        .filter_map(|record| record.image.as_ref())
        .map(|file| (file.clone(), verified(root, &manifest, file)))
        .collect();
    let mut errors = manifest.errors;
    if !manifest.complete {
        errors.push("Website capture is incomplete".into());
    }
    Document::parse(source, images, errors)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test fixtures")]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn capture_loader_verifies_context_and_retains_pixel_failures() {
        let root = std::env::temp_dir().join(format!(
            "website-input-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let source = json!({"version":1,"errors":[],"records":[{"index":0,"status":"ready","alt":"A notebook","context":{"pageTitle":"Shop","heading":"Notebook","nearbyText":"Notebook","link":null},"image":"missing.png"}]}).to_string();
        let path = root.join("image-alt-contexts.json");
        std::fs::write(&path, &source).unwrap();
        let manifest = json!({"version":1,"complete":true,"errors":[],"artifacts":[{"path":"image-alt-contexts.json","bytes":source.len(),"sha256":Snapshot::new(source.as_bytes()).digest()}]});
        std::fs::write(root.join("manifest.json"), manifest.to_string()).unwrap();
        let document = load(&path).unwrap();
        assert_eq!(document.records().len(), 1);
        assert!(document.pixels("missing.png").is_err());
        std::fs::write(&path, "changed").unwrap();
        assert!(load(&path).err().unwrap().contains("identity mismatch"));
        let manifest: Manifest = serde_json::from_value(manifest).unwrap();
        assert!(verified(&root, &manifest, "../outside.png").is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
}
