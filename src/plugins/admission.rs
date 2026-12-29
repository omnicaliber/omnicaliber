//! Source memory for the files of one run that worker rules check.
//!
//! Worker inputs stay in memory while a file runs, so concurrent files share
//! one allowance. Mapped prose grows after extraction. A file that can need it
//! takes the whole allowance first, because files that each held part of it
//! could otherwise wait for one another forever.
use super::{
    Cancellation, Host, SourceCache,
    sources::{file_size, units},
};
use crate::{config::WorkerRule, texts::Texts};
use std::{
    path::Path,
    sync::{Arc, Mutex, PoisonError},
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// The named sources of one run, and the allowance left beside them.
struct Shared {
    sources: SourceCache,
    memory: Arc<Semaphore>,
}

/// What a host supplies to the files of one run.
#[derive(Default)]
pub(super) struct Inputs {
    shared: Mutex<Option<Arc<Shared>>>,
    pub(super) references: super::set_calls::ReferenceCollections,
    texts: Texts,
}

/// Memory that one file's worker rules hold until its checks finish.
pub struct Admission(Result<Grant, String>);

struct Grant {
    sources: SourceCache,
    /// The largest content that the reservation covers.
    maximum: u64,
    permit: OwnedSemaphorePermit,
}

impl Admission {
    /// The run's named sources with this file's content, and the reservation to
    /// hold while its rules run.
    ///
    /// # Errors
    /// Reports a file that exceeds the allowance, or that grew after admission.
    pub(crate) fn capture(
        self,
        path: &Path,
        bytes: &[u8],
    ) -> Result<(SourceCache, OwnedSemaphorePermit), String> {
        let mut grant = self.0?;
        if bytes.len() as u64 > grant.maximum {
            return Err("source grew beyond its memory reservation; run the check again".into());
        }
        grant.sources.set_primary(path, bytes)?;
        Ok((grant.sources, grant.permit))
    }
}

impl Host {
    /// Read these named sources from memory instead of disk.
    #[must_use]
    pub(crate) fn with_texts(mut self, texts: Texts) -> Self {
        self.inputs.texts = texts;
        self
    }

    /// The texts that this host reads instead of files.
    pub(crate) fn texts(&self) -> Texts {
        self.inputs.texts.clone()
    }

    /// Read the named sources again for the next file, and start new plugin
    /// processes for it, because a worker can keep what it read. A run that
    /// fixes files calls this after each change.
    pub(crate) fn refresh_sources(&self) {
        *self
            .inputs
            .shared
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
        self.inputs.references.clear();
        self.pool.retire();
    }

    pub(crate) fn reference_sources(&self) -> SourceCache {
        self.shared().sources.clone()
    }

    fn shared(&self) -> Arc<Shared> {
        let mut shared = self
            .inputs
            .shared
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        Arc::clone(shared.get_or_insert_with(|| {
            let sources = self.capture_sources(&self.inputs.texts);
            Arc::new(Shared {
                memory: Arc::new(Semaphore::new(sources.remaining_mib() as usize)),
                sources,
            })
        }))
    }

    /// Wait for the memory that `rules` need to check `path`, before the caller
    /// reads it. Pass `length` for content that isn't a file on disk. A failed
    /// admission fails the worker rules and no others.
    pub async fn admit(
        &self,
        path: &Path,
        length: Option<u64>,
        rules: &[WorkerRule],
        cancel: &Cancellation,
    ) -> Admission {
        Admission(self.reserve(path, length, rules, cancel).await)
    }

    async fn reserve(
        &self,
        path: &Path,
        length: Option<u64>,
        rules: &[WorkerRule],
        cancel: &Cancellation,
    ) -> Result<Grant, String> {
        let shared = self.shared();
        let mut sources = shared.sources.clone();
        let total = sources.remaining_mib();
        let length = length.map_or_else(|| file_size(path), Ok)?;
        let required = sources.additional_mib(path, length)?;
        let mut exclusive = false;
        for rule in rules {
            exclusive |= self.maps_prose(rule.id().as_str())?;
        }
        let permit = tokio::select! {
            permit = Arc::clone(&shared.memory)
                .acquire_many_owned(if exclusive { total } else { required }) =>
                permit.map_err(|error| error.to_string())?,
            () = cancel.wait() => return Err("cancelled".into()),
        };
        Ok(Grant {
            sources,
            maximum: u64::from(units(length)?) * 1_048_576,
            permit,
        })
    }

    /// Whether a rule's inputs can include mapped prose. A planning rule names
    /// its inputs only once it runs.
    fn maps_prose(&self, id: &str) -> Result<bool, String> {
        let rule = self.rule_definition(id)?;
        Ok(rule.requires == ["omnicaliber/plan-inputs@1"]
            || rule
                .inputs
                .values()
                .any(|input| input.capability == "omnicaliber/mapped-prose@1"))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test fixtures")]
mod tests {
    use super::*;
    use futures_util::FutureExt as _;

    /// A host that shares `mib` between its files, less 1 MiB for a named source.
    fn host(root: &Path, mib: u32) -> Host {
        let config = root.join("omnicaliber.json");
        let settings = serde_json::json!({
            "rules": {}, "sources": {"reference": "reference.json"}, "source_memory_mib": mib,
        });
        std::fs::write(root.join("reference.json"), "{}").unwrap();
        std::fs::write(&config, settings.to_string()).unwrap();
        Host::load(crate::test_registry(), &config).unwrap()
    }

    #[tokio::test]
    async fn a_file_waits_for_memory_and_can_be_cancelled() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("primary.json");
        let bytes = vec![b'x'; 3_000_000];
        std::fs::write(&path, &bytes).unwrap();
        let host = host(dir.path(), 4);
        let cancel = Cancellation::default();
        let first = host.admit(&path, None, &[], &cancel).await;
        assert!(
            host.admit(&path, None, &[], &cancel)
                .now_or_never()
                .is_none()
        );
        let cancelled = Cancellation::default();
        cancelled.cancel();
        let refused = host.admit(&path, None, &[], &cancelled).await;
        assert_eq!(refused.capture(&path, &bytes).err().unwrap(), "cancelled");
        drop(first);
        let second = host.admit(&path, None, &[], &cancel).await;
        assert!(second.capture(&path, &bytes).is_ok());
    }

    #[tokio::test]
    async fn an_impossible_reservation_fails_at_once_and_growth_is_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("primary.json");
        let large = vec![b'x'; 3_000_000];
        std::fs::write(&path, &large).unwrap();
        let host = host(dir.path(), 3);
        let cancel = Cancellation::default();
        let refused = host
            .admit(&path, None, &[], &cancel)
            .now_or_never()
            .unwrap();
        let error = refused.capture(&path, &large).err().unwrap();
        assert!(error.contains("source_memory_mib"), "{error}");
        std::fs::write(&path, "small").unwrap();
        let admission = host.admit(&path, None, &[], &cancel).await;
        let error = admission.capture(&path, &large).err().unwrap();
        assert!(error.contains("grew beyond"), "{error}");
    }
}
