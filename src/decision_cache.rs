//! Exact decision reuse across calls and process restarts.
use crate::accounting::CacheSavings;
use crate::decisions::{Citation, Grounded};
use crate::{accounting::RequestContext, execution::ExecutionError};
use base64::Engine;
use moka::future::Cache;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    future::Future,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

type Answers = BTreeMap<String, f64>;

#[derive(Clone, Deserialize, Serialize)]
struct Stored {
    #[serde(skip_serializing_if = "Option::is_none")]
    cost_usd: Option<f64>,
    #[serde(skip)]
    origin: Option<RequestContext>,
    // A grounded request can return no citations. Mark eligibility at dispatch.
    #[serde(skip_serializing_if = "Option::is_none")]
    snapshot_namespace: Option<String>,
    answers: Answers,
    /// Calibrated per-option `choice` scores. Defaulted so a cache row recorded
    /// before the choice primitive still deserializes as having none.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    choices: BTreeMap<String, crate::decisions::ChoiceAnswer>,
    /// Web-grounding evidence, absent for an ungrounded answer. Defaulted so a
    /// pre-grounding (v1) cache row still deserializes as having no citations.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    citations: Vec<Citation>,
    created: i64,
    expires: i64,
}

/// Reuse of live decision entries across all namespaces in one database.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct CacheUtilization {
    /// Entries within both expiry limits at the start of measurement.
    pub starting_entries: usize,
    /// Distinct starting entries served at least once.
    pub reused_entries: usize,
    /// Share reused, absent for an empty starting cache.
    pub utilization_percent: Option<f64>,
}

#[derive(Default)]
struct Metrics {
    savings: CacheSavings,
    priced_misses: usize,
    spend: f64,
    inventory: Option<Inventory>,
}

#[derive(Default)]
struct Inventory {
    starting: usize,
    unused: BTreeMap<String, i64>,
}

pub(crate) struct Hit {
    pub origin: Option<RequestContext>,
    pub cost: Option<f64>,
    key: String,
    created: i64,
}

/// Persistent `SQLite` decisions with bounded memory and in-process coalescing.
/// Clones share memory; independently opened caches share only disk results.
#[derive(Clone)]
pub struct DecisionCache {
    path: Arc<PathBuf>,
    namespace: String,
    ttl: i64,
    pub(crate) trace: Option<Arc<crate::decision_trace::Trace>>,
    metrics: Arc<std::sync::Mutex<Metrics>>,
    memory: Cache<String, Stored>,
    clock: Arc<dyn Fn() -> Result<i64, String> + Send + Sync>,
}

impl DecisionCache {
    /// Open a local cache database, creating its parent directories as needed.
    /// Use a new namespace to invalidate answers after a model alias changes.
    /// # Errors
    /// Rejects zero or excessive TTLs, blank namespaces, and storage failures.
    pub async fn open(
        path: impl AsRef<Path>,
        ttl: Duration,
        namespace: &str,
    ) -> Result<Self, String> {
        Self::open_with_clock(path, ttl, namespace, Arc::new(now)).await
    }

    async fn open_with_clock(
        path: impl AsRef<Path>,
        ttl: Duration,
        namespace: &str,
        clock: Arc<dyn Fn() -> Result<i64, String> + Send + Sync>,
    ) -> Result<Self, String> {
        if ttl.as_secs() == 0
            || ttl.as_secs() > 31_536_000
            || ttl.subsec_nanos() != 0
            || namespace.trim().is_empty()
        {
            return Err(
                "decision cache requires a TTL of 1..31536000 seconds and a namespace".into(),
            );
        }
        let path =
            Arc::new(std::path::absolute(path).map_err(|_| "cannot resolve decision cache path")?);
        let database = path.clone();
        let database_clock = clock.clone();
        blocking(move || {
            if let Some(parent) = database.parent().filter(|p| !p.as_os_str().is_empty()) {
                std::fs::create_dir_all(parent)
                    .map_err(|_| "cannot create decision cache directory")?;
            }
            let connection = connect(&database)?;
            connection
                .execute_batch(
                    "PRAGMA journal_mode=WAL;
                 CREATE TABLE IF NOT EXISTS decisions_v1 (
                   key TEXT PRIMARY KEY, value TEXT NOT NULL, expires INTEGER NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS decisions_v1_expiry ON decisions_v1(expires);",
                )
                .map_err(|_| "cannot initialize decision cache")?;
            connection
                .execute(
                    "DELETE FROM decisions_v1 WHERE expires <= ?1",
                    [database_clock()?],
                )
                .map_err(|_| "cannot prune decision cache")?;
            Ok(())
        })
        .await?;
        Ok(Self {
            path,
            namespace: namespace.into(),
            clock,
            ttl: i64::try_from(ttl.as_secs()).map_err(|_| "invalid cache TTL")?,
            trace: None,
            metrics: Arc::default(),
            memory: Cache::builder()
                .max_capacity(10_000)
                .time_to_live(ttl)
                .build(),
        })
    }

    /// Record pseudonymous lookups using a random salt shared only within one study.
    /// # Errors
    /// Fails if the destination exists or the header cannot be written.
    pub fn with_trace(mut self, path: &Path, salt: [u8; 32]) -> Result<Self, String> {
        self.trace = Some(Arc::new(crate::decision_trace::Trace::create(
            path, salt, self.ttl,
        )?));
        Ok(self)
    }

    pub(crate) fn key(&self, endpoint: &str, body: &serde_json::Value) -> String {
        decision_key(&self.namespace, endpoint, body)
    }

    /// Capture live keys before the first lookup. Includes every namespace.
    /// # Errors
    /// Fails if the inventory cannot be read or the statistics lock is poisoned.
    pub async fn track_utilization(self) -> Result<Self, String> {
        let path = self.path.clone();
        let ttl = self.ttl;
        let at = (self.clock)()?;
        let unused = blocking(move || {
            let db = connect(&path)?;
            let mut query = db
                .prepare(
                    "SELECT key, json_extract(value, '$.created') AS created
                 FROM decisions_v1 WHERE expires > ?1 AND created >= 0
                 AND created <= ?1 AND created > ?2",
                )
                .map_err(|_| "cannot prepare decision cache inventory")?;
            query
                .query_map(params![at, at - ttl], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
                })
                .and_then(Iterator::collect::<Result<BTreeMap<_, _>, _>>)
                .map_err(|_| "cannot read decision cache inventory".into())
        })
        .await?;
        self.metrics()?.inventory = Some(Inventory {
            starting: unused.len(),
            unused,
        });
        Ok(self)
    }

    fn metrics(&self) -> Result<std::sync::MutexGuard<'_, Metrics>, String> {
        self.metrics
            .lock()
            .map_err(|_| "cache statistics lock poisoned".into())
    }

    /// Report distinct entries reused since tracking began.
    /// # Errors
    /// Reports a poisoned statistics lock.
    pub fn utilization(&self) -> Result<Option<CacheUtilization>, String> {
        Ok(self.metrics()?.inventory.as_ref().map(|inventory| {
            let starting_entries = inventory.starting;
            let reused_entries = starting_entries - inventory.unused.len();
            CacheUtilization {
                starting_entries,
                reused_entries,
                utilization_percent: crate::accounting::percentage(
                    reused_entries,
                    starting_entries,
                ),
            }
        }))
    }

    /// Sum reuse across all clones since opening this cache.
    /// # Errors
    /// Reports a poisoned statistics lock.
    pub fn savings(&self) -> Result<CacheSavings, String> {
        let metrics = self.metrics()?;
        let spend = (metrics.priced_misses == metrics.savings.misses).then_some(metrics.spend);
        Ok(metrics.savings.summary(spend))
    }

    pub(crate) fn price_miss(&self, cost: f64) -> Result<(), String> {
        let mut metrics = self.metrics()?;
        metrics.priced_misses += 1;
        metrics.spend += cost;
        Ok(())
    }

    pub(crate) fn record_hit(&self, hit: &Hit) -> Result<(), String> {
        let mut metrics = self.metrics()?;
        metrics.savings.record(hit.cost);
        if hit.origin.is_none()
            && let Some(inventory) = &mut metrics.inventory
            && inventory.unused.get(&hit.key) == Some(&hit.created)
        {
            inventory.unused.remove(&hit.key);
        }
        Ok(())
    }

    pub(crate) async fn decide<F, Fut>(
        &self,
        key: String,
        context: &RequestContext,
        snapshot_eligible: bool,
        account: Option<&crate::accounting::Account>,
        fetch: F,
    ) -> Result<(Grounded, Option<Hit>), ExecutionError>
    where
        F: Fn() -> Fut,
        Fut: Future<Output = Result<(Grounded, Option<f64>), ExecutionError>>,
    {
        let record_miss = || -> Result<(), String> {
            self.metrics()?.savings.misses += 1;
            if let Some(account) = account {
                account.cache_miss()?;
            }
            Ok(())
        };
        let fetched = AtomicBool::new(false);
        loop {
            let stored = self
                .memory
                .try_get_with(key.clone(), async {
                    if let Some(stored) = self.read(key.clone()).await? {
                        return Ok::<_, ExecutionError>(stored);
                    }
                    fetched.store(true, Ordering::Relaxed);
                    record_miss()?;
                    let (grounded, cost_usd) = fetch().await?;
                    let created = (self.clock)()?;
                    let stored = Stored {
                        cost_usd,
                        origin: Some(context.clone()),
                        snapshot_namespace: snapshot_eligible
                            .then(|| digest(self.namespace.as_bytes())),
                        answers: grounded.answers,
                        choices: grounded.choices,
                        citations: grounded.citations,
                        created,
                        expires: created
                            .checked_add(self.ttl)
                            .ok_or("cache expiry overflow")?,
                    };
                    self.write(key.clone(), stored.clone())
                        .await
                        .map_err(|error| ExecutionError::from_request(error, context))?;
                    Ok(stored)
                })
                .await;
            let stored = match stored {
                Ok(stored) => stored,
                Err(error) => {
                    if error.origin.is_some() && !fetched.load(Ordering::Relaxed) {
                        record_miss()?;
                    }
                    return Err((*error).clone());
                }
            };
            // A disk hit can expire sooner than the memory cache's insertion TTL.
            if self.valid(&stored)? {
                return Ok((
                    Grounded {
                        answers: stored.answers,
                        choices: stored.choices,
                        citations: stored.citations,
                    },
                    (!fetched.load(Ordering::Relaxed)).then_some(Hit {
                        key,
                        created: stored.created,
                        origin: stored.origin,
                        cost: stored.cost_usd,
                    }),
                ));
            }
            self.memory.invalidate(&key).await;
        }
    }

    fn valid(&self, stored: &Stored) -> Result<bool, String> {
        let current = (self.clock)()?;
        Ok(stored.created >= 0
            && stored.created <= current
            && current < stored.expires
            && current - stored.created < self.ttl)
    }

    async fn read(&self, key: String) -> Result<Option<Stored>, String> {
        let path = self.path.clone();
        let value: Option<String> = blocking(move || {
            connect(&path)?
                .query_row(
                    "SELECT value FROM decisions_v1 WHERE key = ?1",
                    [key],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|_| "cannot read decision cache".into())
        })
        .await?;
        let Some(value) = value else {
            return Ok(None);
        };
        let stored: Stored =
            serde_json::from_str(&value).map_err(|_| "invalid decision cache entry")?;
        let answers_valid = stored
            .answers
            .values()
            .all(|value| value.is_finite() && (0.0..=1.0).contains(value));
        let choices_valid = stored.choices.values().all(|choice| {
            choice
                .scores
                .values()
                .all(|value| value.is_finite() && (0.0..=1.0).contains(value))
        });
        if !answers_valid
            || !choices_valid
            || stored
                .cost_usd
                .is_some_and(|cost| !cost.is_finite() || cost < 0.0)
        {
            return Err("invalid decision cache entry".into());
        }
        Ok(self.valid(&stored)?.then_some(stored))
    }

    async fn write(&self, key: String, stored: Stored) -> Result<(), String> {
        let path = self.path.clone();
        blocking(move || {
            let mut connection = connect(&path)?;
            let transaction = connection
                .transaction()
                .map_err(|_| "cannot write decision cache")?;
            let value =
                serde_json::to_string(&stored).map_err(|_| "cannot encode decision cache entry")?;
            transaction
                .execute(
                    "INSERT OR REPLACE INTO decisions_v1(key, value, expires) VALUES (?1, ?2, ?3)",
                    params![key, value, stored.expires],
                )
                .map_err(|_| "cannot write decision cache")?;
            // Bound retained rows even in long-lived processes with no restart cleanup.
            transaction
                .execute(
                    "DELETE FROM decisions_v1 WHERE key IN (
                SELECT key FROM decisions_v1 ORDER BY expires
                LIMIT MAX((SELECT COUNT(*) FROM decisions_v1) - 100000, 0)
            )",
                    [],
                )
                .map_err(|_| "cannot prune decision cache")?;
            transaction
                .commit()
                .map_err(|_| "cannot commit decision cache".into())
        })
        .await
    }
}

/// Persistent decisions and cassettes share request identity across API keys (ADR 0072).
pub(crate) fn decision_key(namespace: &str, endpoint: &str, body: &serde_json::Value) -> String {
    canonical_digest(serde_json::json!([
        "decision-cache-v2",
        namespace,
        endpoint,
        body
    ]))
}

pub(crate) fn canonical_digest(mut material: serde_json::Value) -> String {
    material.sort_all_objects();
    digest(material.to_string().as_bytes())
}

pub(crate) fn digest(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(bytes))
}

fn now() -> Result<i64, String> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "system clock precedes decision cache epoch")
        .and_then(|value| i64::try_from(value.as_secs()).map_err(|_| "cache clock overflow"))
        .map_err(str::to_owned)
}

fn connect(path: &Path) -> Result<Connection, String> {
    let connection = Connection::open(path).map_err(|_| "cannot open decision cache")?;
    connection
        .busy_timeout(Duration::from_secs(5))
        .map_err(|_| "cannot configure decision cache")?;
    Ok(connection)
}

async fn blocking<T: Send + 'static>(
    operation: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(operation)
        .await
        .map_err(|_| "decision cache worker failed")?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicI64, AtomicU32};

    #[tokio::test]
    async fn expiration_applies_in_memory_and_on_disk() -> Result<(), String> {
        let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
        let path = directory.path().join("decisions.sqlite3");
        let time = Arc::new(AtomicI64::new(1_000_000));
        let clock: Arc<dyn Fn() -> Result<i64, String> + Send + Sync> = {
            let time = time.clone();
            Arc::new(move || Ok(time.load(Ordering::SeqCst)))
        };
        let cache =
            DecisionCache::open_with_clock(&path, Duration::from_secs(3600), "test", clock.clone())
                .await?;
        let calls = AtomicU32::new(0);
        let fetch = || {
            let value = f64::from(calls.fetch_add(1, Ordering::SeqCst)) / 10.0;
            async move {
                Ok((
                    Grounded {
                        answers: BTreeMap::from([("test".into(), value)]),
                        ..Grounded::default()
                    },
                    None,
                ))
            }
        };
        let context = RequestContext::new("test", "test");
        let decide = |cache: DecisionCache| {
            let fetch = &fetch;
            let context = &context;
            async move {
                cache
                    .decide("key".into(), context, true, None, fetch)
                    .await
                    .map_err(|error| error.to_string())
            }
        };
        let (first, reused) = decide(cache.clone()).await?;
        assert!(reused.is_none());
        time.fetch_add(3599, Ordering::SeqCst);
        let (cached, reused) = decide(cache.clone()).await?;
        assert!(reused.is_some());
        assert_eq!(cached.answers, first.answers);

        // Advance to the stored deadline while the entry remains in memory.
        time.fetch_add(1, Ordering::SeqCst);
        let (refreshed, reused) = decide(cache.clone()).await?;
        assert!(reused.is_none());
        assert_ne!(refreshed.answers, first.answers);
        drop(cache);

        let reopened =
            DecisionCache::open_with_clock(&path, Duration::from_secs(7200), "test", clock.clone())
                .await?;
        let reopened = reopened.track_utilization().await?;
        let (disk, reused) = decide(reopened.clone()).await?;
        assert!(reused.is_some());
        assert_eq!(disk.answers, refreshed.answers);
        reopened.record_hit(&reused.ok_or("expected disk hit")?)?;
        assert_eq!(
            reopened
                .utilization()?
                .ok_or("missing inventory")?
                .reused_entries,
            1
        );
        time.fetch_add(1, Ordering::SeqCst);
        let short =
            DecisionCache::open_with_clock(&path, Duration::from_secs(1), "test", clock.clone())
                .await?
                .track_utilization()
                .await?;
        let empty = short.utilization()?.ok_or("missing inventory")?;
        assert_eq!(empty.starting_entries, 0);
        assert_eq!(empty.utilization_percent, None);
        drop(reopened);
        let reopened =
            DecisionCache::open_with_clock(&path, Duration::from_secs(7200), "test", clock).await?;
        time.fetch_add(3600, Ordering::SeqCst);
        let (expired, reused) = decide(reopened).await?;
        assert!(reused.is_none());
        assert_ne!(expired.answers, refreshed.answers);
        assert_eq!(calls.load(Ordering::SeqCst), 3);
        Ok(())
    }
}
