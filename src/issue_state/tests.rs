#![allow(clippy::unwrap_used, reason = "test fixtures")]
use super::*;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};

const API: &str = "https://api.github.com/repos/owner/repo/issues/1";

/// Replays scripted responses per URL and records each request.
#[derive(Default)]
struct Script {
    responses: SyncMutex<HashMap<String, VecDeque<Result<IssueResponse, String>>>>,
    calls: SyncMutex<Vec<(String, Option<String>)>>,
    authenticated: bool,
}

impl Script {
    fn with(self, url: &str, response: Result<IssueResponse, String>) -> Self {
        self.responses
            .lock()
            .unwrap()
            .entry(url.to_owned())
            .or_default()
            .push_back(response);
        self
    }
    fn calls(&self) -> Vec<(String, Option<String>)> {
        self.calls.lock().unwrap().clone()
    }
}

impl IssueTransport for Script {
    fn get<'a>(&'a self, url: &'a str, etag: Option<&'a str>) -> IssueTransportFuture<'a> {
        Box::pin(async move {
            self.calls
                .lock()
                .unwrap()
                .push((url.to_owned(), etag.map(str::to_owned)));
            tokio::task::yield_now().await;
            self.responses
                .lock()
                .unwrap()
                .get_mut(url)
                .and_then(VecDeque::pop_front)
                .unwrap_or_else(|| Err(format!("unscripted request to {url}")))
        })
    }

    fn authenticated(&self) -> bool {
        self.authenticated
    }
}

type Reply = Result<IssueResponse, String>;
/// Responses scripted per URL, and the outcome they should produce.
type Case = (Vec<(&'static str, Reply)>, IssueOutcome);

#[allow(clippy::unnecessary_wraps, reason = "scripted transport replies")]
fn issue(body: &str) -> Reply {
    Ok(IssueResponse {
        status: 200,
        etag: Some("\"v1\"".into()),
        body: body.as_bytes().to_vec(),
        ..IssueResponse::default()
    })
}

#[allow(clippy::unnecessary_wraps, reason = "scripted transport replies")]
fn status(status: u16) -> Reply {
    Ok(IssueResponse {
        status,
        ..IssueResponse::default()
    })
}

/// A settable clock in whole seconds after the Unix epoch.
#[derive(Clone)]
struct Clock(Arc<AtomicU64>);
impl Clock {
    fn at(seconds: u64) -> Self {
        Self(Arc::new(AtomicU64::new(seconds)))
    }
    fn advance(&self, seconds: u64) {
        self.0.fetch_add(seconds, Ordering::SeqCst);
    }
    fn now(&self) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(self.0.load(Ordering::SeqCst))
    }
}

fn service(script: &Arc<Script>, storage: IssueCacheStorage, clock: &Clock) -> IssueStates {
    let clock = clock.clone();
    IssueStates::new(script.clone(), storage).with_clock(move || clock.now())
}

fn reference(text: &str) -> IssueReference {
    IssueReference::parse_shorthand(text).unwrap()
}

#[tokio::test]
#[allow(clippy::too_many_lines, reason = "one table of response cases")]
async fn each_response_maps_to_a_distinct_outcome() {
    let moved_to = "https://api.github.com/repositories/9/issues/7";
    let cases: Vec<Case> = vec![
        (
            vec![(API, issue(r#"{"state":"open","state_reason":null}"#))],
            IssueOutcome::Open,
        ),
        (
            vec![(API, issue(r#"{"state":"open","state_reason":"reopened"}"#))],
            IssueOutcome::Reopened,
        ),
        (
            vec![(
                API,
                issue(r#"{"state":"closed","state_reason":"completed"}"#),
            )],
            IssueOutcome::Completed,
        ),
        (
            vec![(
                API,
                issue(r#"{"state":"closed","state_reason":"not_planned"}"#),
            )],
            IssueOutcome::NotPlanned,
        ),
        (
            vec![(
                API,
                issue(r#"{"state":"closed","state_reason":"duplicate"}"#),
            )],
            IssueOutcome::Duplicate,
        ),
        (
            vec![(
                API,
                issue(r#"{"state":"closed","pull_request":{"merged_at":"2026-01-01T00:00:00Z"}}"#),
            )],
            IssueOutcome::Merged,
        ),
        (
            vec![(
                API,
                issue(r#"{"state":"closed","pull_request":{"merged_at":null}}"#),
            )],
            IssueOutcome::ClosedUnmerged,
        ),
        (
            vec![(API, issue(r#"{"state":"closed","state_reason":null}"#))],
            IssueOutcome::ClosedOther { reason: None },
        ),
        (
            vec![
                (
                    API,
                    Ok(IssueResponse {
                        status: 301,
                        location: Some(moved_to.into()),
                        ..IssueResponse::default()
                    }),
                ),
                (
                    moved_to,
                    issue(
                        r#"{"state":"open","html_url":"https://github.com/new-owner/new-repo/issues/7"}"#,
                    ),
                ),
            ],
            IssueOutcome::Moved {
                to: Some(reference("new-owner/new-repo#7")),
                state: Some(Box::new(IssueOutcome::Open)),
            },
        ),
        (
            vec![(
                API,
                Ok(IssueResponse {
                    status: 301,
                    location: Some("https://example.com/elsewhere".into()),
                    ..IssueResponse::default()
                }),
            )],
            IssueOutcome::Moved {
                to: None,
                state: None,
            },
        ),
        (vec![(API, status(404))], IssueOutcome::NotFound),
        (vec![(API, status(410))], IssueOutcome::Gone),
        (
            vec![(
                API,
                Ok(IssueResponse {
                    status: 429,
                    retry_after: Some("120".into()),
                    ..IssueResponse::default()
                }),
            )],
            IssueOutcome::RateLimited {
                retry_at: Some(UNIX_EPOCH + Duration::from_secs(1_120)),
            },
        ),
        (
            vec![(
                API,
                Ok(IssueResponse {
                    status: 403,
                    rate_limit_remaining: Some("0".into()),
                    rate_limit_reset: Some("3000".into()),
                    ..IssueResponse::default()
                }),
            )],
            IssueOutcome::RateLimited {
                retry_at: Some(UNIX_EPOCH + Duration::from_mins(50)),
            },
        ),
        (
            vec![(API, status(403))],
            IssueOutcome::UnexpectedStatus(403),
        ),
        (
            vec![(API, status(502))],
            IssueOutcome::UnexpectedStatus(502),
        ),
        (
            vec![(API, Err("could not connect to GitHub".into()))],
            IssueOutcome::Transport("could not connect to GitHub".into()),
        ),
        (
            vec![(API, issue("<html>"))],
            IssueOutcome::InvalidResponse("the response is not a GitHub issue".into()),
        ),
    ];
    let mut seen = Vec::new();
    for (responses, expected) in cases {
        let script = responses
            .into_iter()
            .fold(Script::default(), |script, (url, response)| {
                script.with(url, response)
            });
        let script = Arc::new(script);
        let clock = Clock::at(1_000);
        let lookup = service(&script, IssueCacheStorage::Memory, &clock)
            .lookup(&reference("owner/repo#1"), &Cancellation::default())
            .await;
        assert_eq!(lookup.outcome, expected);
        assert_eq!(lookup.source, LookupSource::Network);
        // Only GitHub's answers carry an observation time; failures carry none.
        assert_eq!(
            lookup.observed.is_some(),
            expected.cacheable(),
            "{expected:?}"
        );
        assert!(!seen.contains(&expected), "{expected:?} is not distinct");
        seen.push(expected);
    }
    let unchecked = seen.iter().filter(|outcome| !outcome.checked()).count();
    assert_eq!(
        unchecked, 8,
        "404, 410, two rate limits, two statuses, transport, body"
    );
}

#[tokio::test]
async fn fresh_observations_make_no_requests_across_services_sharing_a_database() {
    let directory = tempfile::tempdir().unwrap();
    let path = crate::cache_directory::Database::for_workspace(
        directory.path(),
        std::path::Path::new(crate::cache_directory::DEFAULT),
    );
    let clock = Clock::at(1_000);
    let script = Arc::new(
        Script::default()
            .with(
                API,
                issue(r#"{"state":"closed","state_reason":"completed"}"#),
            )
            .with(
                "https://api.github.com/repos/owner/repo/issues/2",
                status(404),
            ),
    );
    let first = service(&script, IssueCacheStorage::Database(path.clone()), &clock);
    let cancel = Cancellation::default();
    for text in ["owner/repo#1", "owner/repo#2"] {
        assert_eq!(
            first.lookup(&reference(text), &cancel).await.source,
            LookupSource::Network
        );
    }
    clock.advance(DEFAULT_TTL.as_secs() - 1);
    assert!(
        directory
            .path()
            .join(".omnicaliber-cache/.gitignore")
            .is_file()
    );
    let second = service(&script, IssueCacheStorage::Database(path), &clock);
    let completed = second.lookup(&reference("Owner/Repo#1"), &cancel).await;
    assert_eq!(completed.outcome, IssueOutcome::Completed);
    assert_eq!(completed.source, LookupSource::Cache);
    assert_eq!(
        completed.observed,
        Some(UNIX_EPOCH + Duration::from_secs(1_000))
    );
    let missing = second.lookup(&reference("owner/repo#2"), &cancel).await;
    assert_eq!(missing.outcome, IssueOutcome::NotFound);
    assert_eq!(missing.source, LookupSource::Cache);
    assert_eq!(script.calls().len(), 2);
}

#[tokio::test]
async fn a_304_revalidates_and_refreshes_the_observation_time() {
    let clock = Clock::at(1_000);
    let script = Arc::new(
        Script::default()
            .with(API, issue(r#"{"state":"open"}"#))
            .with(API, status(304)),
    );
    let issues = service(&script, IssueCacheStorage::Memory, &clock);
    let cancel = Cancellation::default();
    let reference = reference("owner/repo#1");
    issues.lookup(&reference, &cancel).await;
    clock.advance(DEFAULT_TTL.as_secs());
    let revalidated = issues.lookup(&reference, &cancel).await;
    assert_eq!(revalidated.outcome, IssueOutcome::Open);
    assert_eq!(revalidated.source, LookupSource::Revalidated);
    let refreshed = UNIX_EPOCH + Duration::from_secs(1_000 + DEFAULT_TTL.as_secs());
    assert_eq!(revalidated.observed, Some(refreshed));
    assert_eq!(
        script.calls(),
        vec![(API.into(), None), (API.into(), Some("\"v1\"".into()))]
    );
    // The refreshed time starts a new lifetime.
    clock.advance(DEFAULT_TTL.as_secs() - 1);
    let cached = issues.lookup(&reference, &cancel).await;
    assert_eq!(cached.source, LookupSource::Cache);
    assert_eq!(cached.observed, Some(refreshed));
    assert_eq!(script.calls().len(), 2);
}

#[tokio::test]
async fn a_rate_limit_stops_requests_until_it_resets() {
    let clock = Clock::at(1_000);
    let second = "https://api.github.com/repos/owner/repo/issues/2";
    let script = Arc::new(
        Script::default()
            .with(
                API,
                Ok(IssueResponse {
                    status: 429,
                    retry_after: Some("60".into()),
                    ..IssueResponse::default()
                }),
            )
            .with(second, issue(r#"{"state":"open"}"#)),
    );
    let issues = service(&script, IssueCacheStorage::Memory, &clock);
    let cancel = Cancellation::default();
    issues.lookup(&reference("owner/repo#1"), &cancel).await;
    let blocked = issues.lookup(&reference("owner/repo#2"), &cancel).await;
    assert_eq!(
        blocked.outcome,
        IssueOutcome::RateLimited {
            retry_at: Some(UNIX_EPOCH + Duration::from_secs(1_060))
        }
    );
    assert_eq!(blocked.source, LookupSource::NotRequested);
    assert_eq!(script.calls().len(), 1);
    clock.advance(60);
    let resumed = issues.lookup(&reference("owner/repo#2"), &cancel).await;
    assert_eq!(resumed.outcome, IssueOutcome::Open);
    assert_eq!(script.calls().len(), 2);
}

#[tokio::test]
async fn failures_are_shared_briefly_and_concurrent_lookups_share_a_request() {
    let clock = Clock::at(1_000);
    let script = Arc::new(
        Script::default()
            .with(API, Err("could not connect to GitHub".into()))
            .with(API, issue(r#"{"state":"open"}"#)),
    );
    let issues = service(&script, IssueCacheStorage::Memory, &clock);
    let cancel = Cancellation::default();
    let reference = reference("owner/repo#1");
    let (failed, waiter) = tokio::join!(
        issues.lookup(&reference, &cancel),
        issues.lookup(&reference, &cancel)
    );
    assert!(!failed.outcome.checked());
    assert_eq!(failed.source, LookupSource::Network);
    // A waiter shares the failure instead of waiting out its own request.
    assert_eq!(waiter.outcome, failed.outcome);
    assert_eq!(waiter.source, LookupSource::Cache);
    assert_eq!(waiter.observed, None);
    assert_eq!(script.calls().len(), 1);
    // The failure is never persisted and expires after a minute.
    clock.advance(60);
    let (first, second) = tokio::join!(
        issues.lookup(&reference, &cancel),
        issues.lookup(&reference, &cancel)
    );
    assert_eq!(first.outcome, IssueOutcome::Open);
    assert_eq!(second.outcome, IssueOutcome::Open);
    assert_eq!(second.source, LookupSource::Cache);
    assert_eq!(script.calls().len(), 2);
}

#[tokio::test]
async fn disabled_storage_requests_every_time_and_cancellation_is_not_checked() {
    let clock = Clock::at(1_000);
    let script = Arc::new(
        Script::default()
            .with(API, issue(r#"{"state":"open"}"#))
            .with(API, issue(r#"{"state":"open"}"#)),
    );
    let issues = service(&script, IssueCacheStorage::Disabled, &clock);
    let cancel = Cancellation::default();
    let reference = reference("owner/repo#1");
    for _ in 0..2 {
        let lookup = issues.lookup(&reference, &cancel).await;
        assert_eq!(lookup.source, LookupSource::Network);
        assert_eq!(lookup.observed, Some(clock.now()));
    }
    assert_eq!(script.calls(), vec![(API.into(), None), (API.into(), None)]);
    cancel.cancel();
    let cancelled = issues.lookup(&reference, &cancel).await;
    assert_eq!(cancelled.outcome, IssueOutcome::Cancelled);
    assert!(!cancelled.outcome.checked());
    assert_eq!(script.calls().len(), 2);
}

#[allow(clippy::unnecessary_wraps, reason = "scripted transport replies")]
fn moved() -> Reply {
    Ok(IssueResponse {
        status: 301,
        location: Some(MOVED_TO.into()),
        ..IssueResponse::default()
    })
}

const MOVED_TO: &str = "https://api.github.com/repositories/9/issues/7";

#[tokio::test]
async fn a_failed_follow_is_retried_and_a_rate_limited_follow_blocks() {
    let clock = Clock::at(1_000);
    let script = Arc::new(
        Script::default()
            .with(API, moved())
            .with(MOVED_TO, Err("request timed out".into()))
            .with(API, moved())
            .with(
                MOVED_TO,
                Ok(IssueResponse {
                    status: 403,
                    retry_after: Some("30".into()),
                    ..IssueResponse::default()
                }),
            )
            .with(API, moved())
            .with(
                MOVED_TO,
                issue(
                    r#"{"state":"closed","state_reason":"completed","html_url":"https://github.com/new/repo/issues/7"}"#,
                ),
            ),
    );
    let issues = service(&script, IssueCacheStorage::Memory, &clock);
    let cancel = Cancellation::default();
    let reference = reference("owner/repo#1");
    let timed_out = issues.lookup(&reference, &cancel).await;
    assert_eq!(
        timed_out.outcome,
        IssueOutcome::Transport("request timed out".into())
    );
    assert_eq!(timed_out.observed, None);
    clock.advance(60);
    let limited = issues.lookup(&reference, &cancel).await;
    let retry_at = UNIX_EPOCH + Duration::from_secs(1_090);
    assert_eq!(
        limited.outcome,
        IssueOutcome::RateLimited {
            retry_at: Some(retry_at)
        }
    );
    clock.advance(60);
    let followed = issues.lookup(&reference, &cancel).await;
    assert_eq!(
        followed.outcome,
        IssueOutcome::Moved {
            to: Some(IssueReference::parse_shorthand("new/repo#7").unwrap()),
            state: Some(Box::new(IssueOutcome::Completed)),
        }
    );
    assert_eq!(followed.observed, Some(clock.now()));
    assert_eq!(script.calls().len(), 6);
}

#[tokio::test]
async fn the_last_allowed_request_blocks_the_next_one() {
    let clock = Clock::at(1_000);
    let script = Arc::new(Script::default().with(
        API,
        Ok(IssueResponse {
            status: 200,
            rate_limit_remaining: Some("0".into()),
            rate_limit_reset: Some("1300".into()),
            body: br#"{"state":"open"}"#.to_vec(),
            ..IssueResponse::default()
        }),
    ));
    let issues = service(&script, IssueCacheStorage::Memory, &clock);
    let cancel = Cancellation::default();
    let open = issues.lookup(&reference("owner/repo#1"), &cancel).await;
    assert_eq!(open.outcome, IssueOutcome::Open);
    let blocked = issues.lookup(&reference("owner/repo#2"), &cancel).await;
    assert_eq!(
        blocked.outcome,
        IssueOutcome::RateLimited {
            retry_at: Some(UNIX_EPOCH + Duration::from_secs(1_300))
        }
    );
    assert_eq!(blocked.source, LookupSource::NotRequested);
    assert_eq!(script.calls().len(), 1);
}

#[test]
fn reset_times_are_capped_and_never_overflow() {
    let now = UNIX_EPOCH + Duration::from_secs(1_000);
    let latest = now + MAX_RATE_LIMIT_WAIT;
    let response = |retry_after: Option<&str>, reset: Option<&str>| IssueResponse {
        status: 429,
        retry_after: retry_after.map(str::to_owned),
        rate_limit_reset: reset.map(str::to_owned),
        ..IssueResponse::default()
    };
    for (retry_after, reset, expected) in [
        (Some("18446744073709551615"), None, latest),
        (None, Some("18446744073709551615"), latest),
        (Some("7200"), None, latest),
        (Some("10"), Some("5000"), now + Duration::from_secs(10)),
        (
            Some("Thu, 01 Jan 1970 00:20:00 GMT"),
            None,
            UNIX_EPOCH + Duration::from_mins(20),
        ),
        (None, Some("10"), now),
        (Some("soon"), None, now + DEFAULT_RATE_LIMIT_WAIT),
        (None, None, now + DEFAULT_RATE_LIMIT_WAIT),
    ] {
        assert_eq!(
            retry_at(&response(retry_after, reset), now),
            expected,
            "{retry_after:?} {reset:?}"
        );
    }
}

#[tokio::test]
async fn authenticated_and_anonymous_observations_are_cached_separately() {
    let directory = tempfile::tempdir().unwrap();
    let path = crate::cache_directory::Database::from(directory.path().join("decisions.sqlite3"));
    let clock = Clock::at(1_000);
    let anonymous = Arc::new(Script::default().with(API, status(404)));
    let authenticated = Arc::new(Script {
        authenticated: true,
        ..Script::default().with(API, issue(r#"{"state":"open"}"#))
    });
    let cancel = Cancellation::default();
    let reference = reference("owner/repo#1");
    let missing = service(
        &anonymous,
        IssueCacheStorage::Database(path.clone()),
        &clock,
    )
    .lookup(&reference, &cancel)
    .await;
    assert_eq!(missing.outcome, IssueOutcome::NotFound);
    let open = service(&authenticated, IssueCacheStorage::Database(path), &clock)
        .lookup(&reference, &cancel)
        .await;
    assert_eq!(open.outcome, IssueOutcome::Open);
    assert_eq!(open.source, LookupSource::Network);
}
