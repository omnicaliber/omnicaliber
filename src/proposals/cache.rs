//! Persistent proposal reuse, separated from classification answers.
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use super::Candidate;
use rusqlite::{Connection, OptionalExtension, params};

/// Exact candidate cache. Reused candidates are always revalidated by the host.
#[derive(Clone)]
pub struct ProposalCache {
    path: Arc<PathBuf>,
    namespace: String,
    ttl: i64,
}
impl ProposalCache {
    /// Open a cache with a bounded TTL and explicit invalidation namespace.
    /// Stored replacements contain source-derived text; protect the database as source.
    /// # Errors
    /// Rejects invalid settings and reports storage failures.
    pub async fn open(
        path: impl AsRef<Path>,
        namespace: &str,
        ttl: Duration,
    ) -> Result<Self, String> {
        if namespace.trim().is_empty()
            || ttl.as_secs() == 0
            || ttl.as_secs() > 31_536_000
            || ttl.subsec_nanos() != 0
        {
            return Err(
                "proposal cache requires a namespace and whole-second TTL in 1..31536000".into(),
            );
        }
        let cache = Self {
            path: Arc::new(std::path::absolute(path).map_err(|e| e.to_string())?),
            namespace: namespace.into(),
            ttl: i64::try_from(ttl.as_secs()).map_err(|e| e.to_string())?,
        };
        cache
            .access(|db| {
                db.execute_batch(
                    "PRAGMA journal_mode=WAL;
                CREATE TABLE IF NOT EXISTS proposals_v1 (
                    key TEXT PRIMARY KEY, value TEXT NOT NULL, created INTEGER NOT NULL, expires INTEGER NOT NULL
                );",
                )
                .map_err(|e| e.to_string())
            })
            .await?;
        Ok(cache)
    }

    pub(super) fn key(&self, endpoint: &str, scope: &str, body: &serde_json::Value) -> String {
        // Proposal keys retain their original schema and credential partition.
        crate::decision_cache::canonical_digest(serde_json::json!([
            "decision-cache-v1",
            format!("proposals-v1:{}", self.namespace),
            endpoint,
            scope,
            body
        ]))
    }

    pub(super) async fn read(&self, key: &str) -> Result<Option<Candidate>, String> {
        let key = key.to_owned();
        let ttl = self.ttl;
        self.access(move |db| {
            let row: Option<(String, i64, i64)> = db
                .query_row(
                    "SELECT value, created, expires FROM proposals_v1 WHERE key = ?1",
                    [key],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            let now = now()?;
            row.filter(|(_, created, expires)| {
                *created >= 0 && *created <= now && now < *expires && now - created < ttl
            })
            .map(|(value, _, _)| serde_json::from_str(&value).map_err(|e| e.to_string()))
            .transpose()
        })
        .await
    }

    pub(super) async fn write(&self, key: &str, candidate: &Candidate) -> Result<(), String> {
        let key = key.to_owned();
        let ttl = self.ttl;
        let value = serde_json::to_string(candidate).map_err(|e| e.to_string())?;
        self.access(move |db| {
            let tx = db.transaction().map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT OR REPLACE INTO proposals_v1 VALUES (?1, ?2, ?3, ?4)",
                params![key, value, now()?, now()? + ttl],
            )
            .map_err(|e| e.to_string())?;
            tx.execute(
                "DELETE FROM proposals_v1 WHERE key IN (
                SELECT key FROM proposals_v1 ORDER BY created
                LIMIT MAX((SELECT COUNT(*) FROM proposals_v1) - 10000, 0))",
                [],
            )
            .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())
        })
        .await
    }

    async fn access<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Connection) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                crate::cache_directory::ignore_generated_files(parent);
            }
            let mut db = Connection::open(path.as_ref()).map_err(|e| e.to_string())?;
            db.busy_timeout(Duration::from_secs(5))
                .map_err(|e| e.to_string())?;
            work(&mut db)
        })
        .await
        .map_err(|e| e.to_string())?
    }
}

fn now() -> Result<i64, String> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())
        .and_then(|d| i64::try_from(d.as_secs()).map_err(|e| e.to_string()))
}

#[tokio::test]
async fn proposal_key_retains_v1_format_and_credential_scope() -> Result<(), String> {
    let dir = tempfile::tempdir().map_err(|error| error.to_string())?;
    let cache =
        ProposalCache::open(dir.path().join("cache"), "test", Duration::from_secs(60)).await?;
    let body = serde_json::json!({"model":"test","input":"abc"});
    let key = |scope| cache.key("https://example.org", scope, &body);
    assert_eq!(
        key("scope-a"),
        "22Rh-Mt3Z6fR2gc3B2BcypMr1TRLf_fO4iyWUfjn75c"
    );
    assert_ne!(key("scope-a"), key("scope-b"));
    Ok(())
}
