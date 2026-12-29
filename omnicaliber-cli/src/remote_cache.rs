//! Select storage and coordinate staging cleanup with the signal handler.
pub(super) use adapter::Lookup;
use omnicaliber_core::{config::CachePolicy, decision_cache::adapter};
use std::path::PathBuf;

struct Staging;

pub(super) struct Session {
    inner: adapter::Session,
    _staging: Staging,
}

pub(super) type Pending = std::sync::Arc<std::sync::OnceLock<(PathBuf, serde_json::Value)>>;

pub(super) fn defer(
    pending: &Pending,
    path: &std::path::Path,
    report: serde_json::Value,
) -> Result<(), String> {
    pending
        .set((path.to_owned(), report))
        .map_err(|_| "duplicate accounting report".into())
}

pub(super) fn lookup_status(pending: &Pending, successful: bool) -> &'static str {
    if !successful {
        return "failed";
    }
    match pending
        .get()
        .and_then(|(_, report)| report["cache_savings"]["misses"].as_u64())
    {
        Some(0) => "complete",
        Some(_) => "outstanding",
        None => "failed",
    }
}

pub(super) fn required<'a>(
    args: &super::Arguments,
    policy: &'a CachePolicy,
) -> Result<&'a str, &'static str> {
    let CachePolicy::Remote { remote } = policy else {
        return Err("remote_required");
    };
    let cache = &args.host.cache;
    if cache.network.no_cache
        || cache.network.cache_dir.is_some()
        || args.worktree_cache.is_some()
        || args.worker_cache.is_some()
        || args.sandbox_only
        || (cache.cache_namespace != "default" && cache.cache_namespace != *remote)
    {
        return Err("remote_bypassed");
    }
    Ok(remote)
}

pub(super) async fn access(args: &super::Arguments, role: &str) -> u8 {
    let result = async {
        let (config, _) = super::read_config(args).map_err(|_| "configuration")?;
        let remote = required(args, &config.cache)?;
        let directory = stage().map_err(|_| "startup")?;
        let _staging = Staging;
        adapter::probe(remote, role == "publisher", &directory).await
    }
    .await;
    let status = match result {
        Ok(()) => "allowed",
        Err("denied") => "denied",
        Err(_) => "unknown",
    };
    println!(
        "{}",
        serde_json::json!({"role":role,"status":status,"reason":result.err()})
    );
    if result.is_ok() { 0 } else { 2 }
}

impl Session {
    pub(super) async fn finish(
        self,
        pending: &Pending,
        cache_only: bool,
        successful: bool,
    ) -> Result<(), String> {
        use adapter::Publication;
        let result = self.inner.finish(successful && !cache_only).await;
        let publication = result.as_ref().unwrap_or(&Publication::Skipped);
        if let Some((path, value)) = pending.get() {
            let mut report = value.clone();
            report["publication"] = serde_json::json!(publication);
            if cache_only {
                report["cache_only"] = lookup_status(pending, successful && result.is_ok()).into();
            }
            let json = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
            super::save_accounting(path, &json)
                .map_err(|_| "cannot write remote accounting report")?;
        }
        match result? {
            Publication::Skipped => Ok(()),
            Publication::Published(r) => {
                eprintln!(
                    "Remote cache published {} new entries, kept {} earlier results.",
                    r.inserted, r.existing
                );
                Ok(())
            }
            Publication::MissingReceipt => Err("remote cache publish missing receipt".into()),
            Publication::InvalidReceipt => Err("remote cache publish invalid receipt".into()),
            Publication::Failed => Err("remote cache publish failed".into()),
        }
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
