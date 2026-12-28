//! Resolve a private cache shared by trusted checkouts of one Git repository.
use std::{fs, path::PathBuf, time::Duration};

use omnicaliber_core::{
    artifacts::evidence::Snapshot,
    config::{CachePolicy, CacheScope},
};

pub(super) struct Shared {
    pub(super) directory: PathBuf,
    pub(super) checkout: PathBuf,
}

/// Return updated options only when the effective storage changes.
pub(super) async fn change(
    args: &super::Arguments,
    policy: &CachePolicy,
) -> Result<Option<super::NetworkArguments>, String> {
    let current = &args.host.cache.network;
    let label = if args.plan || current.no_cache || current.cache_dir.is_some() {
        None
    } else {
        match (args.worktree_cache.as_deref(), policy) {
            (Some(label), _) => Some(label),
            (
                None,
                CachePolicy::Local {
                    scope: CacheScope::Repository,
                },
            ) if args.plugin_override.is_none() => Some("default"),
            (None, CachePolicy::Remote { .. }) if args.watch.enabled => {
                return Err("remote cache does not support --watch".into());
            }
            _ => None,
        }
    };
    if label.is_none()
        && args.worker_cache_scope.is_some()
        && args.worker_cache.is_none()
        && !args.plan
    {
        return Err(
            "--worker-cache-scope requires --worker-cache or repository cache sharing".into(),
        );
    }
    if label.is_some() == current.shared.is_some() {
        return Ok(None);
    }
    let mut next = current.clone();
    next.shared = match label {
        Some(label) => Some(std::sync::Arc::new(resolve(label).await?)),
        None => None,
    };
    Ok(Some(next))
}

async fn resolve(label: &str) -> Result<Shared, String> {
    if label.trim().is_empty() {
        return Err("--worktree-cache needs a nonempty trust label".into());
    }
    let mut git = tokio::process::Command::new("git");
    git.args([
        "rev-parse",
        "--path-format=absolute",
        "--git-common-dir",
        "--show-toplevel",
    ])
    .kill_on_drop(true);
    let output = tokio::time::timeout(Duration::from_secs(5), git.output())
        .await
        .map_err(|_| "timed out resolving the repository cache")?
        .map_err(|e| format!("cannot run Git for the repository cache: {e}"))?;
    let invalid = "repository cache sharing requires a Git worktree with identifiable paths. Use --cache-dir DIR for local storage";
    if !output.status.success() {
        return Err(invalid.into());
    }
    let mut paths = std::str::from_utf8(&output.stdout)
        .map_err(|_| invalid)?
        .lines();
    let mut next = || {
        let path = PathBuf::from(paths.next().ok_or(invalid)?);
        if !path.is_absolute() || !path.is_dir() {
            return Err(invalid.to_owned());
        }
        path.canonicalize()
            .map_err(|e| format!("cannot resolve Git path: {e}"))
    };
    let common = next()?;
    let checkout = next()?;
    if paths.next().is_some() {
        return Err(invalid.into());
    }
    let directory = common.join("omnicaliber-cache");
    let scope = directory.join(Snapshot::new(label.as_bytes()).digest());
    for path in [&directory, &scope] {
        let builder = &mut fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt as _;
            builder.mode(0o700);
        }
        match builder.create(path) {
            Ok(()) => (),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => (),
            Err(error) => return Err(format!("cannot create worktree cache: {error}")),
        }
        let metadata = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
        if !metadata.is_dir() {
            return Err("worktree cache path must be a directory, not a symlink".into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            if metadata.permissions().mode() & 0o077 != 0 {
                return Err("worktree cache directories must be private (mode 0700)".into());
            }
        }
    }
    Ok(Shared {
        directory: scope,
        checkout,
    })
}
