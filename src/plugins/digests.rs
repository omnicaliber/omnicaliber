//! Reuse executable digests while Unix file identity and change metadata agree.
use super::Cancellation;
use std::{collections::BTreeMap, path::Path, sync::Mutex};
#[cfg(unix)]
use std::{
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Default)]
pub(super) struct Digests {
    scripts: Mutex<BTreeMap<String, String>>,
    #[cfg(unix)]
    entries: Mutex<BTreeMap<PathBuf, (Stamp, String)>>,
}

#[cfg(unix)]
#[derive(Clone, PartialEq, Eq)]
struct Stamp {
    device: u64,
    inode: u64,
    length: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

#[cfg(unix)]
fn stamp(path: &Path) -> Result<Stamp, String> {
    use std::os::unix::fs::MetadataExt as _;
    let metadata = path.metadata().map_err(|error| error.to_string())?;
    if !metadata.is_file() {
        return Err("implementation must be a regular file".into());
    }
    Ok(Stamp {
        device: metadata.dev(),
        inode: metadata.ino(),
        length: metadata.len(),
        modified: (metadata.mtime(), metadata.mtime_nsec()),
        changed: (metadata.ctime(), metadata.ctime_nsec()),
    })
}

impl Digests {
    pub(super) fn script(&self, path: &Path, raw: String) -> String {
        let mut scripts = self
            .scripts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(known) = scripts.get(&raw) {
            return known.clone();
        }
        let identity =
            super::dependencies::script_identity(path, &raw).unwrap_or_else(|| raw.clone());
        if scripts.len() >= 256 {
            scripts.clear();
        }
        scripts.insert(raw, identity.clone());
        identity
    }

    #[cfg_attr(
        not(unix),
        allow(
            clippy::unused_self,
            reason = "non-Unix hosts retain the API without caching"
        )
    )]
    pub(super) fn digest(
        &self,
        path: &Path,
        cancellation: &Cancellation,
    ) -> Result<String, String> {
        if cancellation.cancelled() {
            return Err("cancelled".into());
        }
        #[cfg(unix)]
        {
            self.digest_observed(path, cancellation, SystemTime::now(), || stamp(path))
        }
        #[cfg(not(unix))]
        super::mapped::provider_digest(path, cancellation)
    }

    #[cfg(unix)]
    fn digest_observed(
        &self,
        path: &Path,
        cancellation: &Cancellation,
        started: SystemTime,
        mut observe: impl FnMut() -> Result<Stamp, String>,
    ) -> Result<String, String> {
        // Hold the lock through hashing so concurrent artifacts share the first read.
        let mut entries = self.entries.lock().map_err(|error| error.to_string())?;
        if cancellation.cancelled() {
            return Err("cancelled".into());
        }
        let before = observe()?;
        let reusable = before.cacheable_at(started);
        if reusable {
            if let Some((known, digest)) = entries.get(path)
                && *known == before
            {
                return Ok(digest.clone());
            }
        } else {
            entries.remove(path);
        }
        let digest = super::mapped::provider_digest(path, cancellation)?;
        if observe()? != before {
            entries.remove(path);
            return Err("implementation changed while hashing; refresh required".into());
        }
        // Never insert a recent observation: aging cannot make a possibly stale hash valid.
        if reusable {
            // A long-lived host can see new executable paths after PATH changes.
            if entries.len() >= 256 {
                entries.clear();
            }
            entries.insert(path.to_path_buf(), (before, digest.clone()));
        }
        Ok(digest)
    }
}

#[cfg(unix)]
impl Stamp {
    fn cacheable_at(&self, started: SystemTime) -> bool {
        let Some(cutoff) = started
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|time| time.checked_sub(Duration::from_secs(2)))
        else {
            return false;
        };
        // Unix timestamps may have coarse resolution despite exposing nanoseconds.
        let old_enough = |(seconds, nanos): (i64, i64)| {
            let (Ok(seconds), Ok(nanos)) = (u64::try_from(seconds), u32::try_from(nanos)) else {
                return false;
            };
            nanos < 1_000_000_000 && Duration::new(seconds, nanos) < cutoff
        };
        old_enough(self.modified) && old_enough(self.changed)
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used, reason = "test fixtures")]
mod tests {
    use super::*;
    use std::fs::{self, File, FileTimes};

    #[test]
    fn metadata_reuse_observes_edits_replacements_and_failures() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("worker");
        fs::write(&path, "first").unwrap();
        let modified = path.metadata().unwrap().modified().unwrap();
        let cache = Digests::default();
        let cancellation = Cancellation::default();
        let first = cache.digest(&path, &cancellation).unwrap();
        assert_eq!(cache.digest(&path, &cancellation).unwrap(), first);

        fs::write(&path, "other").unwrap();
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_times(FileTimes::new().set_modified(modified))
            .unwrap();
        let edited = cache.digest(&path, &cancellation).unwrap();
        assert_ne!(edited, first);

        let replacement = directory.path().join("replacement");
        fs::write(&replacement, "third").unwrap();
        File::options()
            .write(true)
            .open(&replacement)
            .unwrap()
            .set_times(FileTimes::new().set_modified(modified))
            .unwrap();
        fs::rename(replacement, &path).unwrap();
        assert_ne!(cache.digest(&path, &cancellation).unwrap(), edited);
        cache
            .digest_observed(
                &path,
                &cancellation,
                SystemTime::now() + Duration::from_secs(3),
                || stamp(&path),
            )
            .unwrap();
        assert_eq!(cache.entries.lock().unwrap().len(), 1);
        fs::remove_file(&path).unwrap();
        assert!(cache.digest(&path, &cancellation).is_err());
        fs::create_dir(&path).unwrap();
        assert!(cache.digest(&path, &cancellation).is_err());
    }

    #[test]
    fn same_tick_edits_are_rehashed_even_after_the_window_expires() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("worker");
        fs::write(&path, "first").unwrap();
        let observed = Stamp {
            device: 1,
            inode: 1,
            length: 5,
            modified: (100, 0),
            changed: (100, 0),
        };
        let cache = Digests::default();
        let cancellation = Cancellation::default();
        let hash = |seconds| {
            cache
                .digest_observed(
                    &path,
                    &cancellation,
                    UNIX_EPOCH + Duration::from_secs(seconds),
                    || Ok(observed.clone()),
                )
                .unwrap()
        };
        let first = hash(101);
        fs::write(&path, "other").unwrap();
        let edited = hash(101);
        assert_ne!(edited, first);
        assert!(cache.entries.lock().unwrap().is_empty());
        fs::write(&path, "third").unwrap();
        let settled = hash(103);
        assert_ne!(settled, edited);
        assert_eq!(hash(104), settled);
        assert_eq!(cache.entries.lock().unwrap().len(), 1);
    }

    #[test]
    fn recent_observations_evict_an_eligible_entry() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("worker");
        fs::write(&path, "first").unwrap();
        let mut observed = Stamp {
            device: 1,
            inode: 1,
            length: 5,
            modified: (100, 0),
            changed: (100, 0),
        };
        let cache = Digests::default();
        let cancellation = Cancellation::default();
        let started = UNIX_EPOCH + Duration::from_secs(103);
        let first = cache
            .digest_observed(&path, &cancellation, started, || Ok(observed.clone()))
            .unwrap();
        assert_eq!(cache.entries.lock().unwrap().len(), 1);
        fs::write(&path, "other").unwrap();
        observed.changed = (102, 0);
        let recent = cache
            .digest_observed(&path, &cancellation, started, || Ok(observed.clone()))
            .unwrap();
        assert_ne!(recent, first);
        assert!(cache.entries.lock().unwrap().is_empty());
    }

    #[test]
    fn timestamp_cutoffs_and_clock_errors_disable_reuse() {
        let mut observed = Stamp {
            device: 1,
            inode: 1,
            length: 5,
            modified: (100, 0),
            changed: (100, 0),
        };
        assert!(!observed.cacheable_at(UNIX_EPOCH - Duration::from_secs(1)));
        assert!(!observed.cacheable_at(UNIX_EPOCH + Duration::from_secs(1)));
        assert!(!observed.cacheable_at(UNIX_EPOCH + Duration::from_secs(99)));
        assert!(!observed.cacheable_at(UNIX_EPOCH + Duration::from_secs(102)));
        assert!(observed.cacheable_at(UNIX_EPOCH + Duration::from_secs(103)));
        observed.modified = (104, 0);
        assert!(!observed.cacheable_at(UNIX_EPOCH + Duration::from_secs(103)));
        observed.modified = (100, 0);
        observed.changed = (104, 0);
        assert!(!observed.cacheable_at(UNIX_EPOCH + Duration::from_secs(103)));
    }

    #[test]
    fn cached_hash_does_not_hide_cancellation_or_symlink_retargeting() {
        let directory = tempfile::tempdir().unwrap();
        let first = directory.path().join("first");
        let second = directory.path().join("second");
        let link = directory.path().join("worker");
        fs::write(&first, "first").unwrap();
        fs::write(&second, "other").unwrap();
        std::os::unix::fs::symlink(&first, &link).unwrap();
        let cache = Digests::default();
        let cancellation = Cancellation::default();
        let started = SystemTime::now() + Duration::from_secs(3);
        let digest = || cache.digest_observed(&link, &cancellation, started, || stamp(&link));
        let before = digest().unwrap();
        assert_eq!(cache.entries.lock().unwrap().len(), 1);
        fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(second, &link).unwrap();
        assert_ne!(digest().unwrap(), before);
        cancellation.cancel();
        assert!(digest().is_err());
    }
}
