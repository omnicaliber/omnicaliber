//! Host-owned GitHub issue-state lookups with a managed, revalidating cache.
//!
//! Composition roots construct an [`IssueStates`] service and pass it through
//! `execution::Services` (ADR 0054). Rules ask it for an [`IssueLookup`]; any
//! outcome that is not [`checked`](IssueOutcome::checked) leaves the TODO
//! unverified rather than passing it.
#[cfg(not(target_arch = "wasm32"))]
mod github;
mod reference;
#[cfg(not(target_arch = "wasm32"))]
mod storage;

#[cfg(not(target_arch = "wasm32"))]
pub use github::GitHubTransport;
pub use reference::{IssueReference, ReferenceError};

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex as SyncMutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::cancellation::Cancellation;

/// GitHub REST API origin. Transports send credentials only to this origin.
pub const GITHUB_API: &str = "https://api.github.com";

/// How long an observation answers lookups without contacting GitHub.
pub const DEFAULT_TTL: Duration = Duration::from_hours(24);

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(15);
/// Wait applied when GitHub signals a rate limit without saying until when.
const DEFAULT_RATE_LIMIT_WAIT: Duration = Duration::from_mins(1);
/// Longest block a rate-limit response can impose.
const MAX_RATE_LIMIT_WAIT: Duration = Duration::from_hours(1);
/// How long a failed lookup answers later lookups of the same reference.
const FAILURE_REUSE: Duration = Duration::from_mins(1);

/// One GitHub REST response, as a host transport received it. Header values
/// are copied verbatim; the service interprets them.
#[derive(Clone, Debug, Default)]
pub struct IssueResponse {
    /// HTTP status code. Transports must not follow redirects.
    pub status: u16,
    /// `ETag` header.
    pub etag: Option<String>,
    /// `Retry-After` header.
    pub retry_after: Option<String>,
    /// `X-RateLimit-Remaining` header.
    pub rate_limit_remaining: Option<String>,
    /// `X-RateLimit-Reset` header, in Unix seconds.
    pub rate_limit_reset: Option<String>,
    /// `Location` header of a redirect.
    pub location: Option<String>,
    /// Response body.
    pub body: Vec<u8>,
}

/// Pending transport request on a native host.
#[cfg(not(target_arch = "wasm32"))]
pub type IssueTransportFuture<'a> =
    Pin<Box<dyn Future<Output = Result<IssueResponse, String>> + Send + 'a>>;
/// Pending transport request on the browser's single-threaded executor.
#[cfg(target_arch = "wasm32")]
pub type IssueTransportFuture<'a> =
    Pin<Box<dyn Future<Output = Result<IssueResponse, String>> + 'a>>;

/// HTTP access to the GitHub REST API, supplied by a composition root.
///
/// The service owns caching, conditional requests, rate-limit handling, and
/// classification; a transport sends exactly one `GET` per call. Implementations
/// must not follow redirects, must send credentials only to [`GITHUB_API`], and
/// must not include credentials in errors.
pub trait IssueTransport: Send + Sync {
    /// `GET` `url`, sending `If-None-Match: etag` when one is given.
    fn get<'a>(&'a self, url: &'a str, etag: Option<&'a str>) -> IssueTransportFuture<'a>;

    /// Whether requests carry credentials. Authenticated and anonymous
    /// observations are cached separately, because a private issue is a 404
    /// without credentials.
    fn authenticated(&self) -> bool {
        false
    }
}

/// What GitHub reported about a reference, or why it could not be checked.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum IssueOutcome {
    /// Open and never closed.
    Open,
    /// Open again after being closed.
    Reopened,
    /// Closed as completed.
    Completed,
    /// Closed as not planned.
    NotPlanned,
    /// Closed as a duplicate of another issue.
    Duplicate,
    /// A pull request that was merged.
    Merged,
    /// A pull request closed without merging.
    ClosedUnmerged,
    /// Closed with no reason, or a reason this version does not recognize.
    ClosedOther {
        /// GitHub's `state_reason`, when present.
        reason: Option<String>,
    },
    /// The issue or its repository was transferred or renamed (HTTP 301).
    Moved {
        /// The new reference. `None` when the redirect leaves the API origin or
        /// the destination does not name an issue.
        to: Option<IssueReference>,
        /// The issue's state at the new location, when it was followed.
        state: Option<Box<IssueOutcome>>,
    },
    /// HTTP 404. GitHub does not distinguish a deleted issue from a private one.
    NotFound,
    /// HTTP 410: the issue was deleted or the repository disabled issues.
    Gone,
    /// GitHub refused the request for rate limiting.
    RateLimited {
        /// When GitHub accepts requests again, if known.
        retry_at: Option<SystemTime>,
    },
    /// No HTTP status was established; the string is a short reason.
    Transport(String),
    /// A status this service does not interpret.
    UnexpectedStatus(u16),
    /// A successful response whose body is not an issue.
    InvalidResponse(String),
    /// The run was cancelled before the lookup finished.
    Cancelled,
}

impl IssueOutcome {
    /// Whether GitHub determined the reference's state. Every other outcome
    /// leaves a TODO not checked; none of them may be treated as passing.
    #[must_use]
    pub fn checked(&self) -> bool {
        matches!(
            self,
            Self::Open
                | Self::Reopened
                | Self::Completed
                | Self::NotPlanned
                | Self::Duplicate
                | Self::Merged
                | Self::ClosedUnmerged
                | Self::ClosedOther { .. }
                | Self::Moved { .. }
        )
    }

    /// Outcomes stable enough to reuse for the cache lifetime. Rate limits,
    /// transport failures, and unexpected responses are retried on the next lookup.
    fn cacheable(&self) -> bool {
        self.checked() || matches!(self, Self::NotFound | Self::Gone)
    }
}

/// Where a lookup's answer came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LookupSource {
    /// A fresh cached observation, or a failure from the last minute; no request
    /// was sent.
    Cache,
    /// GitHub confirmed a stale cached observation with HTTP 304.
    Revalidated,
    /// A new response from GitHub, or a failed attempt to get one.
    Network,
    /// The rate limit had not reset, so no request was sent. Cancelled lookups
    /// also report this source, whether or not a request was in flight.
    NotRequested,
}

/// The answer to one lookup, with its provenance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssueLookup {
    /// State or failure.
    pub outcome: IssueOutcome,
    /// When GitHub last confirmed this outcome. `None` when GitHub gave no answer.
    pub observed: Option<SystemTime>,
    /// Where the answer came from.
    pub source: LookupSource,
}

/// Storage for issue observations.
pub enum IssueCacheStorage {
    /// Send a request for every lookup; no reuse or coalescing.
    Disabled,
    /// Reuse observations only within this service.
    Memory,
    /// Persist observations in the `issue_states_v1` table of this `SQLite` database.
    #[cfg(not(target_arch = "wasm32"))]
    Database(crate::cache_directory::Database),
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
struct Entry {
    outcome: IssueOutcome,
    etag: Option<String>,
    observed: SystemTime,
}

/// Per-reference state shared by concurrent lookups.
#[derive(Default)]
struct SlotState {
    entry: Option<Entry>,
    /// The last failed lookup and when it failed, kept in memory only, so
    /// waiters during an outage do not each wait out a timeout.
    failure: Option<(IssueOutcome, SystemTime)>,
}

type Slot = Arc<tokio::sync::Mutex<SlotState>>;
type Clock = Arc<dyn Fn() -> SystemTime + Send + Sync>;

/// A host's GitHub transport and its observation cache.
///
/// Lookups of the same reference share one request. Requests to GitHub are sent
/// one at a time, and after a rate-limit response no request is sent until the
/// limit resets. Share an instance explicitly to reuse observations across runs.
pub struct IssueStates {
    transport: Arc<dyn IssueTransport>,
    storage: IssueCacheStorage,
    ttl: Duration,
    timeout: Duration,
    clock: Clock,
    slots: SyncMutex<HashMap<String, Slot>>,
    requests: tokio::sync::Mutex<()>,
    blocked_until: SyncMutex<Option<SystemTime>>,
}

impl IssueStates {
    /// Construct a service with the supplied transport and storage, the default
    /// 24-hour lifetime, and the system clock. Performs no I/O.
    #[must_use]
    pub fn new(transport: Arc<dyn IssueTransport>, storage: IssueCacheStorage) -> Self {
        Self {
            transport,
            storage,
            ttl: DEFAULT_TTL,
            timeout: DEFAULT_TIMEOUT,
            clock: Arc::new(crate::runtime_time::system_time_now),
            slots: SyncMutex::default(),
            requests: tokio::sync::Mutex::new(()),
            blocked_until: SyncMutex::default(),
        }
    }

    /// Replace the observation lifetime.
    #[must_use]
    pub fn with_ttl(mut self, ttl: Duration) -> Self {
        self.ttl = ttl;
        self
    }

    /// Replace the per-request timeout.
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Replace the wall clock used for freshness, observation times, and
    /// rate-limit resets, so tests and replays are reproducible.
    #[must_use]
    pub fn with_clock(mut self, clock: impl Fn() -> SystemTime + Send + Sync + 'static) -> Self {
        self.clock = Arc::new(clock);
        self
    }

    /// Look up `reference`, reusing a fresh observation when one exists.
    pub async fn lookup(&self, reference: &IssueReference, cancel: &Cancellation) -> IssueLookup {
        let work = async {
            if matches!(self.storage, IssueCacheStorage::Disabled) || self.ttl.is_zero() {
                return self.request(reference, None).await.1;
            }
            let key = self.cache_key(reference);
            let slot = self.slot(&key);
            // Concurrent lookups of one reference wait here and reuse its result.
            let mut state = slot.lock().await;
            let cached = |entry: &Entry| {
                fresh(entry.observed, (self.clock)(), self.ttl).then(|| IssueLookup {
                    outcome: entry.outcome.clone(),
                    observed: Some(entry.observed),
                    source: LookupSource::Cache,
                })
            };
            if let Some(hit) = state.entry.as_ref().and_then(cached) {
                return hit;
            }
            #[cfg(not(target_arch = "wasm32"))]
            let pending = match &self.storage {
                IssueCacheStorage::Database(database) => database.pending.acquire(&key).await,
                _ => None,
            };
            #[cfg(not(target_arch = "wasm32"))]
            if (state.entry.is_none() || pending.is_some())
                && let Some(entry) = self.read(&key).await
            {
                let hit = cached(&entry);
                state.entry = Some(entry);
                if let Some(hit) = hit {
                    return hit;
                }
            }
            let now = (self.clock)();
            if let Some((outcome, failed)) = state.failure.as_ref()
                && fresh(*failed, now, FAILURE_REUSE)
            {
                return IssueLookup {
                    outcome: outcome.clone(),
                    observed: None,
                    source: LookupSource::Cache,
                };
            }
            let (stored, lookup) = self.request(reference, state.entry.as_ref()).await;
            if let Some(stored) = stored {
                #[cfg(not(target_arch = "wasm32"))]
                self.write(&key, &stored).await;
                state.entry = Some(stored);
                state.failure = None;
            } else if lookup.source == LookupSource::Network {
                state.failure = Some((lookup.outcome.clone(), (self.clock)()));
            }
            lookup
        };
        tokio::select! {
            biased;
            () = cancel.wait() => IssueLookup {
                outcome: IssueOutcome::Cancelled,
                observed: None,
                source: LookupSource::NotRequested,
            },
            lookup = work => lookup,
        }
    }

    fn cache_key(&self, reference: &IssueReference) -> String {
        let scope = if self.transport.authenticated() {
            "token"
        } else {
            "anonymous"
        };
        format!("{scope}:{}", reference.key())
    }

    fn slot(&self, key: &str) -> Slot {
        let mut slots = self
            .slots
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        slots.entry(key.to_owned()).or_default().clone()
    }

    /// Send one request, revalidating `previous` when it carries an `ETag`.
    /// Returns the entry to cache, if any, and the lookup to report.
    async fn request(
        &self,
        reference: &IssueReference,
        previous: Option<&Entry>,
    ) -> (Option<Entry>, IssueLookup) {
        let _turn = self.requests.lock().await;
        let now = (self.clock)();
        if let Some(retry_at) = self.blocked(now) {
            return (
                None,
                IssueLookup {
                    outcome: IssueOutcome::RateLimited {
                        retry_at: Some(retry_at),
                    },
                    observed: None,
                    source: LookupSource::NotRequested,
                },
            );
        }
        let etag = previous.and_then(|entry| entry.etag.as_deref());
        let response = self.send(&reference.api_url(), etag).await;
        let now = (self.clock)();
        let (outcome, etag) = match response {
            Err(reason) => (IssueOutcome::Transport(reason), None),
            Ok(response) if response.status == 304 => {
                if let Some(previous) = previous {
                    let entry = Entry {
                        observed: now,
                        etag: response.etag.or_else(|| previous.etag.clone()),
                        outcome: previous.outcome.clone(),
                    };
                    let lookup = IssueLookup {
                        outcome: entry.outcome.clone(),
                        observed: Some(now),
                        source: LookupSource::Revalidated,
                    };
                    return (Some(entry), lookup);
                }
                (
                    IssueOutcome::InvalidResponse("unexpected HTTP 304".into()),
                    None,
                )
            }
            Ok(response) if response.status == 301 => {
                self.observe_limit(&response, now);
                (self.follow(response.location.as_deref()).await, None)
            }
            Ok(response) => {
                let outcome = self.classify(&response, now);
                (outcome, response.etag)
            }
        };
        let cacheable = outcome.cacheable();
        let lookup = IssueLookup {
            observed: cacheable.then_some(now),
            outcome: outcome.clone(),
            source: LookupSource::Network,
        };
        let entry = cacheable.then_some(Entry {
            outcome,
            etag,
            observed: now,
        });
        (entry, lookup)
    }

    async fn send(&self, url: &str, etag: Option<&str>) -> Result<IssueResponse, String> {
        crate::runtime_time::timeout(self.timeout, self.transport.get(url, etag))
            .await
            .unwrap_or_else(|_| {
                Err(format!(
                    "request timed out after {} seconds",
                    self.timeout.as_secs_f64()
                ))
            })
    }

    /// Resolve a transfer or rename to the issue's new reference and state.
    /// A failed follow reports that failure, so it is retried like any other.
    async fn follow(&self, location: Option<&str>) -> IssueOutcome {
        let Some(location) = location.filter(|url| url.starts_with(&format!("{GITHUB_API}/")))
        else {
            return IssueOutcome::Moved {
                to: None,
                state: None,
            };
        };
        if let Some(retry_at) = self.blocked((self.clock)()) {
            return IssueOutcome::RateLimited {
                retry_at: Some(retry_at),
            };
        }
        let response = match self.send(location, None).await {
            Ok(response) => response,
            Err(reason) => return IssueOutcome::Transport(reason),
        };
        let state = self.classify(&response, (self.clock)());
        if response.status != 200 || !state.checked() {
            return state;
        }
        let to = serde_json::from_slice::<Body>(&response.body)
            .ok()
            .and_then(|body| body.html_url)
            .and_then(|url| IssueReference::parse_url(&url).ok());
        IssueOutcome::Moved {
            to,
            state: Some(Box::new(state)),
        }
    }

    fn classify(&self, response: &IssueResponse, now: SystemTime) -> IssueOutcome {
        let retry_at = self.observe_limit(response, now);
        match (response.status, retry_at) {
            (200, _) => classify_body(&response.body),
            (404, _) => IssueOutcome::NotFound,
            (410, _) => IssueOutcome::Gone,
            // `observe_limit` always sets a reset for 429.
            (429 | 403, Some(retry_at)) => IssueOutcome::RateLimited {
                retry_at: Some(retry_at),
            },
            (status, _) => IssueOutcome::UnexpectedStatus(status),
        }
    }

    /// Stop sending requests when a response exhausts or exceeds the rate
    /// limit, including a successful response that used the last request.
    /// Returns the reset time when one was set.
    fn observe_limit(&self, response: &IssueResponse, now: SystemTime) -> Option<SystemTime> {
        let limited = response.status == 429
            || (response.status == 403 && response.retry_after.is_some())
            || response.rate_limit_remaining.as_deref() == Some("0");
        if !limited {
            return None;
        }
        let retry_at = retry_at(response, now);
        *self
            .blocked_until
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(retry_at);
        Some(retry_at)
    }

    fn blocked(&self, now: SystemTime) -> Option<SystemTime> {
        let mut blocked = self
            .blocked_until
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match *blocked {
            Some(until) if until > now => Some(until),
            _ => {
                *blocked = None;
                None
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    async fn read(&self, key: &str) -> Option<Entry> {
        match &self.storage {
            IssueCacheStorage::Database(database) => {
                storage::read(&database.path, key, (self.clock)()).await
            }
            IssueCacheStorage::Disabled | IssueCacheStorage::Memory => None,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    async fn write(&self, key: &str, entry: &Entry) {
        if let IssueCacheStorage::Database(database) = &self.storage {
            storage::write(database, key, entry.clone()).await;
        }
    }
}

fn fresh(observed: SystemTime, now: SystemTime, ttl: Duration) -> bool {
    now.duration_since(observed).is_ok_and(|age| age < ttl)
}

#[derive(serde::Deserialize)]
struct Body {
    state: Option<String>,
    state_reason: Option<String>,
    pull_request: Option<PullRequest>,
    html_url: Option<String>,
}

#[derive(serde::Deserialize)]
struct PullRequest {
    merged_at: Option<String>,
}

fn classify_body(body: &[u8]) -> IssueOutcome {
    let Ok(body) = serde_json::from_slice::<Body>(body) else {
        return IssueOutcome::InvalidResponse("the response is not a GitHub issue".into());
    };
    match (body.state.as_deref(), body.state_reason.as_deref()) {
        (Some("open"), Some("reopened")) => IssueOutcome::Reopened,
        (Some("open"), _) => IssueOutcome::Open,
        (Some("closed"), _) if body.pull_request.is_some() => {
            if body.pull_request.is_some_and(|pr| pr.merged_at.is_some()) {
                IssueOutcome::Merged
            } else {
                IssueOutcome::ClosedUnmerged
            }
        }
        (Some("closed"), Some("completed")) => IssueOutcome::Completed,
        (Some("closed"), Some("not_planned")) => IssueOutcome::NotPlanned,
        (Some("closed"), Some("duplicate")) => IssueOutcome::Duplicate,
        (Some("closed"), reason) => IssueOutcome::ClosedOther {
            reason: reason.map(str::to_owned),
        },
        _ => IssueOutcome::InvalidResponse("the issue has no recognized state".into()),
    }
}

/// When GitHub accepts requests again, from `Retry-After` (seconds or an HTTP
/// date), then `X-RateLimit-Reset`, then a default. GitHub's limits reset
/// within an hour, so a later or overflowing value is capped there.
fn retry_at(response: &IssueResponse, now: SystemTime) -> SystemTime {
    let latest = now + MAX_RATE_LIMIT_WAIT;
    let retry_after = response.retry_after.as_deref().map(str::trim);
    let seconds_after = retry_after
        .and_then(|value| value.parse::<u64>().ok())
        .map(|seconds| now.checked_add(Duration::from_secs(seconds)));
    let date_after = || {
        retry_after
            .and_then(|value| httpdate::parse_http_date(value).ok())
            .map(Some)
    };
    let reset = || {
        response
            .rate_limit_reset
            .as_deref()
            .and_then(|value| value.trim().parse::<u64>().ok())
            .map(|seconds| UNIX_EPOCH.checked_add(Duration::from_secs(seconds)))
    };
    match seconds_after.or_else(date_after).or_else(reset) {
        None => now + DEFAULT_RATE_LIMIT_WAIT,
        Some(time) => time.unwrap_or(latest).clamp(now, latest),
    }
}

#[cfg(test)]
mod tests;
