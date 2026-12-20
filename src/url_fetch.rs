//! Host-owned URL retrieval with managed caching, retries, and cancellation.
mod cache;
mod storage;

pub use cache::FetchResult;

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use crate::cancellation::Cancellation;

/// The result of attempting to retrieve a URL.
///
/// A [`Status`](Self::Status) is a reachable response whatever its code; the rule
/// decides which codes count as failures. A [`Transport`](Self::Transport) error
/// established no status at all (DNS, TLS, connect, or timeout), so it is an
/// incomplete observation, never a verdict about the link.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum FetchOutcome {
    /// The server answered with this HTTP status code.
    Status(u16),
    /// No status was established; the string is a short human-readable reason.
    Transport(String),
}

/// A retrieval backend for the `omnicaliber/url-reachability` rule.
///
/// Object-safe on purpose: the async method returns a boxed future so a
/// `dyn UrlFetcher` can be supplied by a host. An implementer
/// must observe the [`Cancellation`] so a cancelled run drops the in-flight request
/// (ADR 0011).
pub trait UrlFetcher: Send + Sync {
    /// Retrieve `url`, observing `cancel`.
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        cancel: &'a Cancellation,
    ) -> Pin<Box<dyn Future<Output = FetchOutcome> + Send + 'a>>;
}

/// A host's retrieval backend and independent observation cache.
/// Share an instance explicitly to reuse observations across runs.
pub struct UrlRetrieval {
    fetcher: Arc<dyn UrlFetcher>,
    cache: cache::FetchCache,
    progress: tokio::sync::watch::Sender<UrlCounts>,
}

/// Logical URL checks across all documents using this service.
#[derive(Clone, Copy, Default)]
pub struct UrlCounts {
    /// Checks that returned an observation, including failures and cache hits.
    pub completed: usize,
    /// Queued and in-flight checks.
    pub pending: usize,
}

/// Tracks a document's outstanding checks until completion or cancellation.
pub struct UrlBatch<'a> {
    progress: &'a tokio::sync::watch::Sender<UrlCounts>,
    remaining: usize,
}

impl UrlBatch<'_> {
    /// Record one final result, regardless of the number of attempts.
    ///
    /// # Panics
    /// Panics if the batch has no checks left.
    pub fn complete_one(&mut self) {
        assert!(self.remaining > 0, "URL batch already complete");
        self.remaining -= 1;
        self.progress.send_modify(|counts| {
            counts.pending -= 1;
            counts.completed += 1;
        });
    }
}

impl Drop for UrlBatch<'_> {
    fn drop(&mut self) {
        if self.remaining > 0 {
            self.progress
                .send_modify(|counts| counts.pending -= self.remaining);
        }
    }
}

/// Storage for URL observations. Hosts should use a distinct database path for
/// each retrieval backend or backend configuration.
pub enum CacheStorage {
    /// Bypass cache reads, writes, and request coalescing.
    Disabled,
    /// Reuse observations only within this service.
    Memory,
    /// Persist observations in a separate table in this `SQLite` database.
    Database(crate::cache_directory::Database),
}

impl UrlRetrieval {
    /// Construct a service with the requested backend and cache policy.
    /// Database storage is opened lazily and persistence remains best-effort.
    #[must_use]
    pub fn new(fetcher: Arc<dyn UrlFetcher>, storage: CacheStorage) -> Self {
        Self {
            fetcher,
            cache: cache::FetchCache::new(storage),
            progress: tokio::sync::watch::channel(UrlCounts::default()).0,
        }
    }

    /// Subscribe to aggregate reachability counts without exposing destinations.
    #[must_use]
    pub fn progress(&self) -> tokio::sync::watch::Receiver<UrlCounts> {
        self.progress.subscribe()
    }

    /// Include queued destinations before the evaluator limits concurrency.
    #[must_use]
    pub fn begin_batch(&self, size: usize) -> UrlBatch<'_> {
        self.progress.send_modify(|counts| counts.pending += size);
        UrlBatch {
            progress: &self.progress,
            remaining: size,
        }
    }

    /// Retrieve with managed caching, timeout, retries, and cancellation.
    pub async fn fetch_cached(
        &self,
        url: &str,
        ttl: Duration,
        retry_count: u32,
        timeout: Duration,
        cancel: &Cancellation,
    ) -> FetchResult {
        self.cache
            .fetch(
                self.fetcher.as_ref(),
                url,
                ttl,
                retry_count,
                timeout,
                cancel,
            )
            .await
    }
}

/// The built-in HTTP retrieval backend: a `HEAD` request with a `GET` fallback
/// when a server rejects `HEAD`, bounded redirects, and a per-request timeout.
/// The free MVP backend (ADR 0028); it cannot tell a genuine block from a bot
/// wall, which is why the rule tolerates wall statuses by default.
pub struct HttpFetcher {
    client: reqwest::Client,
}

impl HttpFetcher {
    /// Build a fetcher with an optional backend timeout and redirect bound.
    /// Pass `None` to let each rule enforce its own per-attempt timeout.
    ///
    /// # Errors
    /// Fails if the underlying `reqwest` client cannot be constructed.
    pub fn new(timeout: impl Into<Option<Duration>>, max_redirects: usize) -> Result<Self, String> {
        let mut builder = reqwest::Client::builder();
        if let Some(timeout) = timeout.into() {
            builder = builder.timeout(timeout);
        }
        let client = builder
            .redirect(reqwest::redirect::Policy::limited(max_redirects))
            .user_agent(concat!("omnicaliber/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|_| "could not create the URL reachability HTTP client".to_owned())?;
        Ok(Self { client })
    }
}

impl UrlFetcher for HttpFetcher {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        cancel: &'a Cancellation,
    ) -> Pin<Box<dyn Future<Output = FetchOutcome> + Send + 'a>> {
        Box::pin(async move {
            let request = async {
                // Many servers mishandle HEAD; fall back to GET when they reject
                // the method itself, not when they return any other status.
                let head = self.client.head(url).send().await;
                let response = match head {
                    Ok(response) if matches!(response.status().as_u16(), 405 | 501) => {
                        self.client.get(url).send().await
                    }
                    other => other,
                };
                match response {
                    Ok(response) => FetchOutcome::Status(response.status().as_u16()),
                    Err(error) => FetchOutcome::Transport(transport_reason(&error)),
                }
            };
            // Cancelling drops this future, which aborts the in-flight reqwest
            // request; the discarded run is the harness's concern (ADR 0011).
            tokio::select! {
                outcome = request => outcome,
                () = cancel.wait() => FetchOutcome::Transport("cancelled".to_owned()),
            }
        })
    }
}

fn transport_reason(error: &reqwest::Error) -> String {
    let category = if error.is_timeout() {
        "request timed out"
    } else if error.is_connect() {
        "could not connect"
    } else if error.is_redirect() {
        "too many redirects"
    } else {
        "request failed"
    };
    // Append the underlying cause (TLS handshake, DNS resolution, connection
    // reset) so a flagged link can be triaged. The source carries the detail
    // without the request URL, which the rule already reports alongside this.
    match std::error::Error::source(error) {
        Some(cause) => format!("{category}: {cause}"),
        None => category.to_owned(),
    }
}
