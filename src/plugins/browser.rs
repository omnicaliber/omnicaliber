//! Resolve installed browser module metadata without interpreting rule policy.
use super::Host;
use std::path::PathBuf;

pub(crate) struct BrowserModule {
    pub id: String,
    pub version: String,
    pub path: PathBuf,
}

impl Host {
    pub(crate) fn browser_module(&self, id: &str) -> Result<Option<BrowserModule>, String> {
        let worker = self.plugins.rule_worker(id)?;
        worker
            .manifest
            .browser_module
            .as_ref()
            .map(|module| {
                let path = std::fs::canonicalize(worker.directory.join(module))
                    .map_err(|e| format!("{id}: browser module: {e}"))?;
                Ok(BrowserModule {
                    id: worker.manifest.id.clone(),
                    version: worker.manifest.version.clone(),
                    path,
                })
            })
            .transpose()
    }
}
