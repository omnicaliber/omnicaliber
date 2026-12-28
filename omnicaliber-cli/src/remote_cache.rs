//! Select storage and coordinate staging cleanup with the signal handler.
pub(super) use adapter::Lookup;
use omnicaliber_core::{config::CachePolicy, decision_cache::adapter};
use std::path::PathBuf;

struct Staging;

pub(super) struct Session {
    inner: adapter::Session,
    _staging: Staging,
}

impl Session {
    pub(super) async fn finish(self) -> Result<(), String> {
        self.inner.finish().await
    }
}

// A check owns one staging directory. The signal thread must also be able
// to remove it because process exit skips destructors.
static STAGING: std::sync::Mutex<Option<tempfile::TempDir>> = std::sync::Mutex::new(None);

fn stage() -> Result<PathBuf, String> {
    let mut current = STAGING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if current.is_some() {
        return Err("remote cache session already active".into());
    }
    let directory = adapter::staging_directory()?;
    let path = directory.path().to_owned();
    *current = Some(directory);
    Ok(path)
}

pub(super) fn exit(code: i32) -> ! {
    // Keep the lock until exit so a concurrent check cannot start staging.
    let mut current = STAGING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *current = None;
    std::process::exit(code)
}

impl Drop for Staging {
    fn drop(&mut self) {
        *STAGING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }
}

pub(super) async fn prepare(
    args: &mut super::Arguments,
    policy: &CachePolicy,
) -> Result<Option<Session>, String> {
    let CachePolicy::Remote { remote } = policy else {
        return Ok(None);
    };
    let cache = &mut args.host.cache;
    if args.plan
        || cache.network.no_cache
        || cache.network.cache_dir.is_some()
        || args.worktree_cache.is_some()
    {
        return Ok(None);
    }
    if args.sandbox_only || args.worker_cache.is_some() || args.estimate_reuse_from.is_some() {
        return Err(
            "remote cache conflicts with sandbox-only checks, worker storage or reuse estimates"
                .into(),
        );
    }
    if cache.cache_namespace != "default" && cache.cache_namespace != *remote {
        return Err("cache namespace must match the remote cache name".into());
    }
    let directory = stage()?;
    let staging = Staging;
    let (session, lookup) = adapter::Session::open(remote, directory).await?;
    cache.remote = Some(lookup);
    cache.network.cache_dir = Some(session.cache_dir());
    cache.cache_namespace.clone_from(remote);
    Ok(Some(Session {
        inner: session,
        _staging: staging,
    }))
}
