//! Exact decision reuse across calls and process restarts.
pub mod adapter;

use crate::accounting::CacheSavings;
use crate::decisions::{ChoiceAnswer, Detection, Grounded};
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

#[derive(Clone, Deserialize, Serialize)]
#[serde(untagged)]
pub(crate) enum Cached {
    Decisions(Grounded),
    Detection {
        detection: Detection,
    },
    Localization {
        localization: serde_json::Value,
        #[serde(skip)]
        rejected: bool,
        model: String,
    },
}

impl Cached {
    fn complete(&self) -> bool {
        match self {
            Self::Decisions(_) => true,
            Self::Localization { rejected, .. } => !rejected,
            Self::Detection { detection } => detection.errors.is_empty(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Sharing {
    SnapshotAndRemote,
    RemoteOnly,
    None,
}

#[derive(Clone, Deserialize, Serialize)]
struct Stored {
    #[serde(skip_serializing_if = "Option::is_none")]
    cost_usd: Option<f64>,
    #[serde(skip)]
    origin: Option<RequestContext>,
    // A grounded request can return no citations. Mark eligibility at dispatch.
    #[serde(skip_serializing_if = "Option::is_none")]
    snapshot_namespace: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    remote_namespace: Option<String>,
    #[serde(flatten)]
    result: Cached,
    created: i64,
    expires: i64,
}

impl Stored {
    fn validate(self) -> Result<Self, String> {
        let valid = match &self.result {
            Cached::Decisions(answer) => answer
                .answers
                .values()
                .chain(answer.choices.values().flat_map(|c| c.scores.values()))
                .all(|value| (0.0..=1.0).contains(value)),
            Cached::Detection { detection } => detection.valid_scores(),
            Cached::Localization { model, .. } => !model.trim().is_empty(),
        };
        if !valid
            || self
                .cost_usd
                .is_some_and(|cost| !cost.is_finite() || cost < 0.0)
        {
            return Err("invalid decision cache entry".into());
        }
        Ok(self)
    }
}

/// An exact answer from a trusted host. Only probabilities can enter snapshots.
#[derive(Clone, Deserialize)]
pub struct RemoteDecision {
    created: i64,
    expires: i64,
    cost_usd: Option<f64>,
    #[serde(flatten)]
    payload: RemotePayload,
}

#[derive(Clone, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum RemotePayload {
    Probabilities {
        snapshot_namespace: String,
        answers: BTreeMap<String, f64>,
    },
    Choices {
        remote_namespace: String,
        answers: BTreeMap<String, f64>,
        choices: BTreeMap<String, ChoiceAnswer>,
    },
    Localization {
        remote_namespace: String,
        model: String,
        localization: serde_json::Value,
    },
}

type LookupFuture =
    std::pin::Pin<Box<dyn Future<Output = Result<Option<RemoteDecision>, String>> + Send>>;
type Fetch = Arc<dyn Fn(String) -> LookupFuture + Send + Sync>;

impl RemoteDecision {
    fn checked(self, namespace: &str, sharing: Sharing) -> Result<Stored, String> {
        let (scope, result) = match self.payload {
            RemotePayload::Probabilities {
                snapshot_namespace,
                answers,
            } if sharing == Sharing::SnapshotAndRemote && !answers.is_empty() => (
                snapshot_namespace,
                Cached::Decisions(Grounded {
                    answers,
                    ..Grounded::default()
                }),
            ),
            RemotePayload::Choices {
                remote_namespace,
                answers,
                choices,
            } if sharing == Sharing::RemoteOnly && !choices.is_empty() => (
                remote_namespace,
                Cached::Decisions(Grounded {
                    answers,
                    choices,
                    citations: Vec::new(),
                }),
            ),
            RemotePayload::Localization {
                remote_namespace,
                model,
                localization,
            } if sharing == Sharing::RemoteOnly => (
                remote_namespace,
                Cached::Localization {
                    model,
                    localization,
                    rejected: false,
                },
            ),
            _ => return Err("unexpected remote decision type".into()),
        };
        if scope != digest(namespace.as_bytes())
            || self.created < 0
            || !(1..=31_536_000).contains(&self.expires.saturating_sub(self.created))
        {
            return Err("invalid remote decision".into());
        }
        Stored {
            created: self.created,
            expires: self.expires,
            snapshot_namespace: None,
            remote_namespace: None,
            cost_usd: self.cost_usd,
            origin: None,
            result,
        }
        .validate()
    }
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
    pending: crate::cache_directory::Pending,
    pub(crate) namespace: String,
    pub(crate) diagnostics: Option<crate::cache_diagnostics::Diagnostics>,
    ttl: i64,
    pub(crate) trace: Option<Arc<crate::decision_trace::Trace>>,
    metrics: Arc<std::sync::Mutex<Metrics>>,
    remote: Option<adapter::Lookup>,
    memory: Cache<String, Stored>,
    clock: Arc<dyn Fn() -> Result<i64, String> + Send + Sync>,
}

impl DecisionCache {
    /// Open a local cache database, creating its parent directories as needed.
    /// Use a new namespace to invalidate answers after a model alias changes.
    /// # Errors
    /// Rejects zero or excessive TTLs, blank namespaces, and storage failures.
    pub async fn open(
        path: impl Into<crate::cache_directory::Database>,
        ttl: Duration,
        namespace: &str,
    ) -> Result<Self, String> {
        Self::open_with_clock(path, ttl, namespace, Arc::new(now)).await
    }

    async fn open_with_clock(
        path: impl Into<crate::cache_directory::Database>,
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
        let mut database = path.into();
        database.path = std::path::absolute(&database.path)
            .map_err(|_| "cannot resolve decision cache path")?;
        let path = Arc::new(database.path.clone());
        let pending = database.pending.clone();
        let database_clock = clock.clone();
        blocking(move || {
            database
                .prepare()
                .map_err(|_| "cannot create decision cache directory")?;
            let connection = connect(&database.path)?;
            crate::cache_directory::enable_wal(&connection)
                .map_err(|_| "cannot enable decision cache write-ahead logging")?;
            connection
                .execute_batch(
                    "CREATE TABLE IF NOT EXISTS decisions_v1 (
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
            pending,
            namespace: namespace.into(),
            diagnostics: None,
            clock,
            ttl: i64::try_from(ttl.as_secs()).map_err(|_| "invalid cache TTL")?,
            trace: None,
            metrics: Arc::default(),
            remote: None,
            memory: Cache::builder()
                .max_capacity(10_000)
                .time_to_live(ttl)
                .build(),
        })
    }

    /// Ask the host for eligible decisions missing from the run's scratch store.
    /// Only a confirmed miss or an expired answer permits a provider request.
    #[must_use]
    pub fn with_remote_lookup(mut self, lookup: adapter::Lookup) -> Self {
        self.remote = Some(lookup);
        self
    }

    pub(crate) fn reject_hit(&self) {
        if let Some(remote) = &self.remote {
            remote.reject();
        }
    }

    async fn read_for_lookup(
        &self,
        key: String,
        sharing: Sharing,
    ) -> Result<(Option<Stored>, &'static str), String> {
        let Some(remote) = self.remote.as_ref().filter(|_| sharing != Sharing::None) else {
            return Ok((self.read(key).await?, "disk_hit"));
        };
        if let Some(stored) = self.read(key.clone()).await?
            && self.rejection(&stored)?.is_none()
        {
            return Ok((Some(stored), "disk_hit"));
        }
        let row = (remote.fetch)(key)
            .await?
            .map(|row| row.checked(&self.namespace, sharing))
            .transpose()
            .inspect_err(|_| remote.reject())?;
        if let Some(stored) = &row
            && stored.created > (self.clock)()?
        {
            remote.reject();
            return Err("remote decision has a future timestamp".into());
        }
        Ok((row, "remote_hit"))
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

    fn record_miss(&self, account: Option<&crate::accounting::Account>) -> Result<(), String> {
        self.metrics()?.savings.misses += 1;
        if let Some(account) = account {
            account.cache_miss()?;
        }
        Ok(())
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

    pub(crate) async fn inspect_decision(
        &self,
        key: String,
        sharing: Sharing,
    ) -> Result<Option<(Cached, Hit)>, String> {
        if sharing == Sharing::None || self.remote.is_none() {
            return Err("decision cannot use remote storage".into());
        }
        let (row, _) = self.read_for_lookup(key.clone(), sharing).await?;
        if let Some(stored) = row
            && self.rejection(&stored)?.is_none()
        {
            return Ok(Some((
                stored.result,
                Hit {
                    key,
                    created: stored.created,
                    origin: stored.origin,
                    cost: stored.cost_usd,
                },
            )));
        }
        self.metrics()?.savings.misses += 1;
        Ok(None)
    }

    pub(crate) async fn decide<F, Fut>(
        &self,
        key: String,
        context: &RequestContext,
        sharing: Sharing,
        account: Option<&crate::accounting::Account>,
        fetch: F,
    ) -> Result<(Grounded, Option<Hit>), ExecutionError>
    where
        F: Fn() -> Fut,
        Fut: Future<Output = Result<(Grounded, Option<f64>), ExecutionError>>,
    {
        let (result, hit) = self
            .lookup(key, context, sharing, account, || async {
                let (answer, cost) = fetch().await?;
                Ok((Cached::Decisions(answer), cost))
            })
            .await?;
        match result {
            Cached::Decisions(answer) => Ok((answer, hit)),
            Cached::Detection { .. } | Cached::Localization { .. } => {
                self.reject_hit();
                Err("invalid decision cache result type".into())
            }
        }
    }

    pub(crate) async fn lookup<F, Fut>(
        &self,
        key: String,
        context: &RequestContext,
        sharing: Sharing,
        account: Option<&crate::accounting::Account>,
        fetch: F,
    ) -> Result<(Cached, Option<Hit>), ExecutionError>
    where
        F: Fn() -> Fut,
        Fut: Future<Output = Result<(Cached, Option<f64>), ExecutionError>>,
    {
        let observe = |outcome| {
            if let Some(d) = &self.diagnostics {
                d.outcome(context, outcome);
            }
        };
        let fetched = AtomicBool::new(false);
        loop {
            let initialized = AtomicBool::new(false);
            let stored = self
                .memory
                .try_get_with(key.clone(), async {
                    initialized.store(true, Ordering::Relaxed);
                    let _guard = self.pending.acquire(&key).await;
                    match self.read_for_lookup(key.clone(), sharing).await {
                        Ok((Some(stored), source)) => match self.rejection(&stored)? {
                            None => {
                                observe(source);
                                return Ok::<_, ExecutionError>(stored);
                            }
                            Some(outcome) => observe(outcome),
                        },
                        Ok((None, _)) => observe("absent"),
                        Err(error) => {
                            observe("lookup_error");
                            return Err(error.into());
                        }
                    }
                    fetched.store(true, Ordering::Relaxed);
                    self.record_miss(account)?;
                    let (result, cost_usd) = fetch().await?;
                    let created = (self.clock)()?;
                    let stored = Stored {
                        cost_usd,
                        origin: Some(context.clone()),
                        remote_namespace: (sharing == Sharing::RemoteOnly && self.remote.is_some())
                            .then(|| digest(self.namespace.as_bytes())),
                        snapshot_namespace: (sharing == Sharing::SnapshotAndRemote)
                            .then(|| digest(self.namespace.as_bytes())),
                        result,
                        created,
                        expires: created
                            .checked_add(self.ttl)
                            .ok_or("cache expiry overflow")?,
                    };
                    if !stored.result.complete() {
                        return Ok(stored);
                    }
                    self.write(key.clone(), stored.clone())
                        .await
                        .inspect_err(|_| observe("store_error"))
                        .map_err(|error| ExecutionError::from_request(error, context))?;
                    Ok(stored)
                })
                .await;
            let stored = match stored {
                Ok(stored) => stored,
                Err(error) => {
                    if !initialized.load(Ordering::Relaxed) {
                        observe("shared_error");
                    }
                    if error.origin.is_some() && !fetched.load(Ordering::Relaxed) {
                        self.record_miss(account)?;
                    }
                    return Err((*error).clone());
                }
            };
            if !stored.result.complete() {
                self.memory.invalidate(&key).await;
                return Ok((stored.result, None));
            }
            // A disk hit can expire sooner than the memory cache's insertion TTL.
            if let Some(reason) = self.rejection(&stored)? {
                observe(reason);
                self.memory.invalidate(&key).await;
            } else {
                if !initialized.load(Ordering::Relaxed)
                    && let Some(d) = &self.diagnostics
                {
                    d.record(serde_json::json!({
                        "kind":"lookup", "id":context.request_id, "outcome":"shared_hit",
                        "origin":stored.origin.as_ref().map(|o|o.request_id)
                    }));
                }
                return Ok((
                    stored.result,
                    (!fetched.load(Ordering::Relaxed)).then_some(Hit {
                        key,
                        created: stored.created,
                        origin: stored.origin,
                        cost: stored.cost_usd,
                    }),
                ));
            }
        }
    }

    fn rejection(&self, stored: &Stored) -> Result<Option<&'static str>, String> {
        let current = (self.clock)()?;
        Ok(if stored.created < 0 || stored.created > current {
            Some("invalid_timestamp")
        } else if current >= stored.expires || current - stored.created >= self.ttl {
            Some("expired")
        } else {
            None
        })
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
        stored.validate().map(Some)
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
    async fn remote_decisions_coalesce_and_gate_provider_work() -> Result<(), String> {
        let directory = tempfile::tempdir().map_err(|e| e.to_string())?;
        let lookups = Arc::new(AtomicU32::new(0));
        let counter = lookups.clone();
        let cache = DecisionCache::open_with_clock(
            &directory.path().join("decisions.sqlite3"),
            Duration::from_secs(60),
            "scope",
            Arc::new(|| Ok(100)),
        )
        .await?
        .with_remote_lookup(adapter::Lookup::new(move |key| {
            counter.fetch_add(1, Ordering::SeqCst);
            async move {
                let mut row = RemoteDecision {
                    created: 99,
                    expires: 150,
                    cost_usd: Some(0.01),
                    payload: RemotePayload::Probabilities {
                        snapshot_namespace: digest(if key == "invalid" {
                            b"other"
                        } else {
                            b"scope"
                        }),
                        answers: BTreeMap::from([("answer".into(), 0.8)]),
                    },
                };
                match key.as_str() {
                    "wrong-type" => {
                        row.payload = RemotePayload::Localization {
                            remote_namespace: digest(b"scope"),
                            model: "test".into(),
                            localization: serde_json::json!({}),
                        };
                    }
                    "unknown" => return Err("unavailable".into()),
                    "future" => row.created = 101,
                    "expired" => row.expires = 100,
                    "old" => row.created = 40,
                    "miss" => return Ok(None),
                    _ => {}
                }
                Ok(Some(row))
            }
        }));
        let calls = AtomicU32::new(0);
        let context = RequestContext::new("test", "test");
        let run = |key: &str, sharing| {
            cache.decide(key.into(), &context, sharing, None, || async {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok((Grounded::default(), None))
            })
        };
        let (a, b) = tokio::join!(
            run("hit", Sharing::SnapshotAndRemote),
            run("hit", Sharing::SnapshotAndRemote)
        );
        for result in [a, b] {
            let (answer, hit) = result.map_err(|e| e.to_string())?;
            assert_eq!(answer.answers["answer"], 0.8);
            assert_eq!(hit.and_then(|h| h.cost), Some(0.01));
        }
        assert_eq!(lookups.load(Ordering::SeqCst), 1);
        assert!(cache.read("hit".into()).await?.is_none());
        let remote = cache.remote.as_ref().ok_or("missing lookup")?;
        assert!(!remote.rejected.load(Ordering::Relaxed));
        assert!(run("wrong-type", Sharing::RemoteOnly).await.is_err());
        assert!(remote.rejected.load(Ordering::Relaxed));
        for key in ["unknown", "invalid", "future"] {
            assert!(run(key, Sharing::SnapshotAndRemote).await.is_err());
        }
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        for key in ["old", "expired", "miss"] {
            assert!(
                run(key, Sharing::SnapshotAndRemote)
                    .await
                    .map_err(|e| e.to_string())?
                    .1
                    .is_none()
            );
        }
        assert!(
            run("private", Sharing::None)
                .await
                .map_err(|e| e.to_string())?
                .1
                .is_none()
        );
        assert_eq!(calls.load(Ordering::SeqCst), 4);
        assert_eq!(lookups.load(Ordering::SeqCst), 8);
        Ok(())
    }

    #[tokio::test]
    async fn worktree_decisions_wait_for_publication_and_survive_restart() -> Result<(), String> {
        let directory = tempfile::tempdir().map_err(|e| e.to_string())?;
        let db = crate::cache_directory::Database::from(directory.path().join("decisions.sqlite3"))
            .coordinate_processes();
        let open = || DecisionCache::open(db.clone(), Duration::from_secs(60), "team");
        let (a, b, c) = tokio::try_join!(open(), open(), open())?;
        let calls = AtomicU32::new(0);
        let context = RequestContext::new("test", "test");
        let fetch = || async {
            calls.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(80)).await;
            Ok((
                Grounded {
                    answers: BTreeMap::from([("answer".into(), 0.7)]),
                    ..Grounded::default()
                },
                None,
            ))
        };
        let run = |cache: DecisionCache| {
            let context = &context;
            async move {
                cache
                    .decide(
                        "same".into(),
                        context,
                        Sharing::SnapshotAndRemote,
                        None,
                        fetch,
                    )
                    .await
                    .map(|(value, hit)| (value.answers["answer"], hit.is_some()))
                    .map_err(|e| e.to_string())
            }
        };
        let (one, two, three) = tokio::try_join!(run(a), run(b), run(c))?;
        assert_eq!([one, two, three].iter().filter(|(_, hit)| *hit).count(), 2);
        assert_eq!(run(open().await?).await?, (0.7, true));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        Ok(())
    }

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
        let diagnostics = crate::cache_diagnostics::Diagnostics::new([1; 32], "input");
        let mut cache = cache;
        cache.diagnostics = Some(diagnostics.clone());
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
                    .decide(
                        "key".into(),
                        context,
                        Sharing::SnapshotAndRemote,
                        None,
                        fetch,
                    )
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
        assert!(
            diagnostics.report()["events"]
                .as_array()
                .is_some_and(|events| events.iter().any(|e| e["outcome"] == "expired"))
        );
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
