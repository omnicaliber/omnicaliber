//! Bounded reuse of retrieval observations, independent of status policy.
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use moka::future::Cache;
use tokio::sync::Mutex;

use super::{FetchOutcome, UrlFetcher};
use crate::cancellation::Cancellation;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct Observation {
    outcome: FetchOutcome,
    completed: SystemTime,
}

impl Observation {
    fn fresh(&self, ttl: Duration) -> bool {
        self.completed.elapsed().is_ok_and(|age| age < ttl)
    }
}

type Slot = Arc<Mutex<Option<Observation>>>;

/// Retrieval observation together with its cache provenance.
#[derive(Debug)]
pub struct FetchResult {
    /// Observed response status or transport failure.
    pub outcome: FetchOutcome,
    /// Whether this observation came from the managed cache.
    pub cached: bool,
}

impl FetchResult {
    fn fresh(outcome: FetchOutcome) -> Self {
        Self {
            outcome,
            cached: false,
        }
    }
    fn cached(outcome: FetchOutcome) -> Self {
        Self {
            outcome,
            cached: true,
        }
    }
}

pub(super) struct FetchCache {
    slots: Cache<String, Slot>,
    storage: super::CacheStorage,
}

impl Default for FetchCache {
    fn default() -> Self {
        Self::new(super::CacheStorage::Memory)
    }
}

impl FetchCache {
    pub(super) fn new(storage: super::CacheStorage) -> Self {
        Self {
            slots: Cache::builder().max_capacity(10_000).build(),
            storage,
        }
    }

    pub(super) async fn fetch(
        &self,
        fetcher: &dyn UrlFetcher,
        url: &str,
        ttl: Duration,
        retry_count: u32,
        timeout: Duration,
        cancel: &Cancellation,
    ) -> FetchResult {
        let work = async {
            if ttl.is_zero() || matches!(self.storage, super::CacheStorage::Disabled) {
                return FetchResult::fresh(
                    fetch_with_retries(fetcher, url, retry_count, timeout, cancel).await,
                );
            }
            let slot = self
                .slots
                .get_with(url.to_owned(), async { Arc::new(Mutex::new(None)) })
                .await;
            // Waiters recheck freshness after the active request completes.
            let mut observation = slot.lock().await;
            if let Some(stored) = observation.as_ref()
                && stored.fresh(ttl)
            {
                return FetchResult::cached(stored.outcome.clone());
            }
            let _guard = match &self.storage {
                super::CacheStorage::Database(database) => database.pending.acquire(url).await,
                _ => None,
            };
            if let super::CacheStorage::Database(database) = &self.storage
                && let Some(stored) = super::storage::read(&database.path, url).await
                && stored.fresh(ttl)
            {
                let outcome = stored.outcome.clone();
                *observation = Some(stored);
                return FetchResult::cached(outcome);
            }
            let outcome = fetch_with_retries(fetcher, url, retry_count, timeout, cancel).await;
            if !cancel.cancelled() {
                *observation = Some(Observation {
                    outcome: outcome.clone(),
                    completed: SystemTime::now(),
                });
                if let super::CacheStorage::Database(database) = &self.storage
                    && let Some(stored) = observation.as_ref()
                {
                    super::storage::write(database, url, stored.clone()).await;
                }
            }
            FetchResult::fresh(outcome)
        };
        tokio::select! {
            biased;
            () = cancel.wait() => FetchResult::fresh(FetchOutcome::Transport("cancelled".into())),
            outcome = work => outcome,
        }
    }
}

async fn fetch_with_retries(
    fetcher: &dyn UrlFetcher,
    url: &str,
    retry_count: u32,
    timeout: Duration,
    cancel: &Cancellation,
) -> FetchOutcome {
    let mut remaining = retry_count;
    loop {
        let outcome = tokio::time::timeout(timeout, fetcher.fetch(url, cancel))
            .await
            .unwrap_or_else(|_| {
                FetchOutcome::Transport(format!(
                    "request timed out after {} seconds",
                    timeout.as_secs_f64()
                ))
            });
        if !matches!(outcome, FetchOutcome::Transport(_)) || remaining == 0 || cancel.cancelled() {
            return outcome;
        }
        remaining -= 1;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test fixtures")]
mod tests {
    use super::*;
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Stub {
        calls: AtomicUsize,
        outcome: FetchOutcome,
    }

    impl UrlFetcher for Stub {
        fn fetch<'a>(
            &'a self,
            _url: &'a str,
            _cancel: &'a Cancellation,
        ) -> Pin<Box<dyn Future<Output = FetchOutcome> + Send + 'a>> {
            Box::pin(async move {
                self.calls.fetch_add(1, Ordering::SeqCst);
                tokio::task::yield_now().await;
                self.outcome.clone()
            })
        }
    }

    #[tokio::test]
    async fn attempt_timeouts_retry_and_cache_the_final_failure() {
        struct Hanging(AtomicUsize);
        impl UrlFetcher for Hanging {
            fn fetch<'a>(
                &'a self,
                _url: &'a str,
                _cancel: &'a Cancellation,
            ) -> Pin<Box<dyn Future<Output = FetchOutcome> + Send + 'a>> {
                Box::pin(async move {
                    self.0.fetch_add(1, Ordering::SeqCst);
                    std::future::pending().await
                })
            }
        }
        let cache = FetchCache::default();
        let stub = Hanging(AtomicUsize::new(0));
        let cancel = Cancellation::default();
        let ttl = Duration::from_secs(300);
        let result = cache
            .fetch(&stub, "slow", ttl, 1, Duration::from_millis(1), &cancel)
            .await;
        assert!(!result.cached);
        assert_eq!(
            result.outcome,
            FetchOutcome::Transport("request timed out after 0.001 seconds".into())
        );
        assert_eq!(stub.0.load(Ordering::SeqCst), 2);
        let cached = cache
            .fetch(&stub, "slow", ttl, 1, Duration::from_secs(10), &cancel)
            .await;
        assert!(cached.cached);
        assert_eq!(cached.outcome, result.outcome);
        assert_eq!(stub.0.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn retries_transport_failures_before_caching_the_final_outcome() {
        struct Recovering {
            calls: AtomicUsize,
            failures: usize,
        }
        impl UrlFetcher for Recovering {
            fn fetch<'a>(
                &'a self,
                _url: &'a str,
                _cancel: &'a Cancellation,
            ) -> Pin<Box<dyn Future<Output = FetchOutcome> + Send + 'a>> {
                Box::pin(async move {
                    if self.calls.fetch_add(1, Ordering::SeqCst) < self.failures {
                        FetchOutcome::Transport("connection failed".into())
                    } else {
                        FetchOutcome::Status(404)
                    }
                })
            }
        }
        for (failures, retries, expected_calls) in [(1, 1, 2), (3, 2, 3), (1, 0, 1), (0, 2, 1)] {
            let cache = FetchCache::default();
            let stub = Recovering {
                calls: AtomicUsize::new(0),
                failures,
            };
            let cancel = Cancellation::default();
            let ttl = Duration::from_secs(300);
            let first = cache
                .fetch(&stub, "url", ttl, retries, Duration::from_secs(10), &cancel)
                .await;
            assert!(!first.cached);
            let expected = if expected_calls > failures {
                FetchOutcome::Status(404)
            } else {
                FetchOutcome::Transport("connection failed".into())
            };
            assert_eq!(first.outcome, expected);
            // Increasing retries does not refetch a fresh cached failure.
            let second = cache
                .fetch(&stub, "url", ttl, 10, Duration::from_secs(10), &cancel)
                .await;
            assert!(second.cached);
            assert_eq!(second.outcome, expected);
            assert_eq!(stub.calls.load(Ordering::SeqCst), expected_calls);
        }
        for (storage, ttl) in [
            (super::super::CacheStorage::Memory, Duration::ZERO),
            (
                super::super::CacheStorage::Disabled,
                Duration::from_secs(300),
            ),
        ] {
            let cache = FetchCache::new(storage);
            let stub = Recovering {
                calls: AtomicUsize::new(0),
                failures: 1,
            };
            let result = cache
                .fetch(
                    &stub,
                    "url",
                    ttl,
                    1,
                    Duration::from_secs(10),
                    &Cancellation::default(),
                )
                .await;
            assert_eq!(result.outcome, FetchOutcome::Status(404));
            assert!(!result.cached);
            assert_eq!(stub.calls.load(Ordering::SeqCst), 2);
        }
    }

    #[tokio::test]
    async fn reuses_success_http_failure_and_transport_failure() {
        for outcome in [
            FetchOutcome::Status(200),
            FetchOutcome::Status(404),
            FetchOutcome::Status(429),
            FetchOutcome::Transport("DNS failure".into()),
        ] {
            let cache = FetchCache::default();
            let stub = Stub {
                calls: AtomicUsize::new(0),
                outcome: outcome.clone(),
            };
            let cancel = Cancellation::default();
            let ttl = Duration::from_secs(300);
            let (first, second) = tokio::join!(
                cache.fetch(&stub, "url", ttl, 0, Duration::from_secs(10), &cancel),
                cache.fetch(&stub, "url", ttl, 0, Duration::from_secs(10), &cancel),
            );
            assert!(!first.cached);
            assert!(second.cached);
            assert_eq!(first.outcome, outcome);
            assert_eq!(second.outcome, outcome);
            assert_eq!(
                cache
                    .fetch(&stub, "url", ttl, 0, Duration::from_secs(10), &cancel)
                    .await
                    .outcome,
                outcome
            );
            assert_eq!(stub.calls.load(Ordering::SeqCst), 1);
        }
    }

    #[tokio::test]
    async fn shorter_ttl_refreshes_and_zero_bypasses_reads_and_writes() {
        let cache = FetchCache::default();
        let stub = Stub {
            calls: AtomicUsize::new(0),
            outcome: FetchOutcome::Status(200),
        };
        let cancel = Cancellation::default();
        cache
            .slots
            .insert(
                "url".into(),
                Arc::new(Mutex::new(Some(Observation {
                    outcome: FetchOutcome::Status(404),
                    completed: SystemTime::now()
                        .checked_sub(Duration::from_secs(30))
                        .unwrap(),
                }))),
            )
            .await;
        assert_eq!(
            cache
                .fetch(
                    &stub,
                    "url",
                    Duration::from_secs(300),
                    0,
                    Duration::from_secs(10),
                    &cancel
                )
                .await
                .outcome,
            FetchOutcome::Status(404)
        );
        assert_eq!(
            cache
                .fetch(
                    &stub,
                    "url",
                    Duration::ZERO,
                    0,
                    Duration::from_secs(10),
                    &cancel
                )
                .await
                .outcome,
            FetchOutcome::Status(200)
        );
        assert_eq!(
            cache
                .fetch(
                    &stub,
                    "url",
                    Duration::from_secs(300),
                    0,
                    Duration::from_secs(10),
                    &cancel
                )
                .await
                .outcome,
            FetchOutcome::Status(404)
        );
        assert_eq!(
            cache
                .fetch(
                    &stub,
                    "url",
                    Duration::from_secs(10),
                    0,
                    Duration::from_secs(10),
                    &cancel
                )
                .await
                .outcome,
            FetchOutcome::Status(200)
        );
        cache
            .fetch(
                &stub,
                "url",
                Duration::ZERO,
                0,
                Duration::from_secs(10),
                &cancel,
            )
            .await;
        assert_eq!(stub.calls.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn disk_reuse_expiry_and_bypass_share_the_decision_database() {
        let directory = std::env::temp_dir().join(format!(
            "lint-url-cache-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path = directory.join("decisions.sqlite3");
        let database = crate::cache_directory::Database::from(&path);
        let ttl = Duration::from_secs(300);
        let cancel = Cancellation::default();
        let _decisions = crate::decision_cache::DecisionCache::open(&path, ttl, "default")
            .await
            .unwrap();
        for (url, outcome) in [
            ("ok", FetchOutcome::Status(200)),
            ("dead", FetchOutcome::Status(404)),
            ("error", FetchOutcome::Transport("DNS failure".into())),
        ] {
            let stub = Stub {
                calls: AtomicUsize::new(0),
                outcome: outcome.clone(),
            };
            let cache = FetchCache::new(super::super::CacheStorage::Database(database.clone()));
            assert_eq!(
                cache
                    .fetch(&stub, url, ttl, 0, Duration::from_secs(10), &cancel)
                    .await
                    .outcome,
                outcome
            );
            drop(cache);
            let reopened = FetchCache::new(super::super::CacheStorage::Database(database.clone()));
            assert_eq!(
                reopened
                    .fetch(&stub, url, ttl, 0, Duration::from_secs(10), &cancel)
                    .await
                    .outcome,
                outcome
            );
            assert_eq!(stub.calls.load(Ordering::SeqCst), 1);
        }
        super::super::storage::write(
            &database,
            "expired",
            Observation {
                outcome: FetchOutcome::Status(404),
                completed: SystemTime::now()
                    .checked_sub(Duration::from_secs(300))
                    .unwrap(),
            },
        )
        .await;
        let stub = Stub {
            calls: AtomicUsize::new(0),
            outcome: FetchOutcome::Status(200),
        };
        let reopened = FetchCache::new(super::super::CacheStorage::Database(database.clone()));
        assert_eq!(
            reopened
                .fetch(&stub, "expired", ttl, 0, Duration::from_secs(10), &cancel)
                .await
                .outcome,
            FetchOutcome::Status(200)
        );
        let bypass = FetchCache::new(super::super::CacheStorage::Disabled);
        bypass
            .fetch(&stub, "dead", ttl, 0, Duration::from_secs(10), &cancel)
            .await;
        bypass
            .fetch(&stub, "dead", ttl, 0, Duration::from_secs(10), &cancel)
            .await;
        assert_eq!(stub.calls.load(Ordering::SeqCst), 3);
        let unopened = directory.join("unused.sqlite3");
        let zero = FetchCache::new(super::super::CacheStorage::Database((&unopened).into()));
        zero.fetch(
            &stub,
            "ok",
            Duration::ZERO,
            0,
            Duration::from_secs(10),
            &cancel,
        )
        .await;
        assert!(!unopened.exists());
        let connection = rusqlite::Connection::open(&path).unwrap();
        assert_eq!(
            connection
                .query_row("SELECT COUNT(*) FROM decisions_v1", [], |row| row
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
        drop(connection);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[tokio::test]
    async fn cancelled_waiter_does_not_cancel_the_active_fetch() {
        struct Blocking {
            started: tokio::sync::Notify,
            release: tokio::sync::Notify,
            calls: AtomicUsize,
        }
        impl UrlFetcher for Blocking {
            fn fetch<'a>(
                &'a self,
                _url: &'a str,
                _cancel: &'a Cancellation,
            ) -> Pin<Box<dyn Future<Output = FetchOutcome> + Send + 'a>> {
                Box::pin(async move {
                    self.calls.fetch_add(1, Ordering::SeqCst);
                    self.started.notify_one();
                    self.release.notified().await;
                    FetchOutcome::Status(404)
                })
            }
        }
        let cache = FetchCache::default();
        let stub = Blocking {
            started: tokio::sync::Notify::new(),
            release: tokio::sync::Notify::new(),
            calls: AtomicUsize::new(0),
        };
        let active_cancel = Cancellation::default();
        let waiter_cancel = Cancellation::default();
        let ttl = Duration::from_secs(300);
        let active = cache.fetch(
            &stub,
            "url",
            ttl,
            0,
            Duration::from_secs(10),
            &active_cancel,
        );
        let waiter = async {
            stub.started.notified().await;
            let request = cache.fetch(
                &stub,
                "url",
                ttl,
                0,
                Duration::from_secs(10),
                &waiter_cancel,
            );
            tokio::pin!(request);
            assert!(futures_util::poll!(&mut request).is_pending());
            waiter_cancel.cancel();
            let result = request.await;
            stub.release.notify_one();
            result
        };
        let (active_result, waiter_result) = tokio::join!(active, waiter);
        assert_eq!(active_result.outcome, FetchOutcome::Status(404));
        assert_eq!(
            waiter_result.outcome,
            FetchOutcome::Transport("cancelled".into())
        );
        assert_eq!(
            cache
                .fetch(
                    &stub,
                    "url",
                    ttl,
                    0,
                    Duration::from_secs(10),
                    &active_cancel
                )
                .await
                .outcome,
            FetchOutcome::Status(404)
        );
        assert_eq!(stub.calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn cancellation_during_fetch_is_not_cached() {
        struct CancelFirst(AtomicUsize);
        impl UrlFetcher for CancelFirst {
            fn fetch<'a>(
                &'a self,
                _url: &'a str,
                cancel: &'a Cancellation,
            ) -> Pin<Box<dyn Future<Output = FetchOutcome> + Send + 'a>> {
                Box::pin(async move {
                    if self.0.fetch_add(1, Ordering::SeqCst) == 0 {
                        cancel.cancel();
                        FetchOutcome::Transport("cancelled".into())
                    } else {
                        FetchOutcome::Status(200)
                    }
                })
            }
        }
        let cache = FetchCache::default();
        let stub = CancelFirst(AtomicUsize::new(0));
        let ttl = Duration::from_secs(300);
        cache
            .fetch(
                &stub,
                "url",
                ttl,
                3,
                Duration::from_secs(10),
                &Cancellation::default(),
            )
            .await;
        assert_eq!(
            cache
                .fetch(
                    &stub,
                    "url",
                    ttl,
                    3,
                    Duration::from_secs(10),
                    &Cancellation::default()
                )
                .await
                .outcome,
            FetchOutcome::Status(200)
        );
        assert_eq!(stub.0.load(Ordering::SeqCst), 2);
    }
}
