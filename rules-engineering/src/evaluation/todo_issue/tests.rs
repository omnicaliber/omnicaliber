use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime},
};

use omnicaliber_core::{
    cancellation::Cancellation,
    execution::{Services, linked_source::source_facts},
    finding_management::suppressions::Suppressions,
    issue_state::{
        IssueCacheStorage, IssueResponse, IssueStates, IssueTransport, IssueTransportFuture,
    },
};

use super::{Written, check, references};

/// Fixed clock: 2026-12-10T12:00:00Z.
fn now() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_hours(499_140)
}

/// Answers each URL with one canned response and counts requests.
#[derive(Default)]
struct Canned {
    responses: HashMap<String, Result<IssueResponse, String>>,
    requests: Mutex<Vec<String>>,
}

impl Canned {
    fn with(self, path: &str, status: u16, body: &str) -> Self {
        self.respond(
            &format!("https://api.github.com/repos/{path}"),
            IssueResponse {
                status,
                body: body.as_bytes().to_vec(),
                ..IssueResponse::default()
            },
        )
    }

    fn respond(mut self, url: &str, response: IssueResponse) -> Self {
        self.responses.insert(url.to_owned(), Ok(response));
        self
    }

    fn requests(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
}

impl IssueTransport for Canned {
    fn get<'a>(&'a self, url: &'a str, _etag: Option<&'a str>) -> IssueTransportFuture<'a> {
        Box::pin(async move {
            self.requests.lock().unwrap().push(url.to_owned());
            self.responses
                .get(url)
                .cloned()
                .unwrap_or_else(|| Err("connection refused".into()))
        })
    }
}

fn service(transport: Arc<Canned>) -> IssueStates {
    IssueStates::new(transport, IssueCacheStorage::Memory).with_clock(now)
}

async fn run(
    path: &str,
    source: &str,
    issues: Option<&IssueStates>,
) -> omnicaliber_core::rules::CheckResult {
    let facts = source_facts(path, source).unwrap().unwrap();
    let file = omnicaliber_core::execution::linked_source::SourceFile {
        format: omnicaliber_core::formats::Format::from_path(path).unwrap(),
        path,
        source,
        facts: &facts,
    };
    let suppressions = Suppressions::from_comments(source, facts.comments.iter().cloned());
    check(
        &file,
        Services {
            issues,
            ..Services::default()
        },
        &Cancellation::default(),
        &suppressions,
    )
    .await
}

const SOURCE: &str = "\
// TODO(acme/open#1): still waiting
// TODO(acme/done#2): drop the workaround
// FIXME https://github.com/acme/wontfix/issues/3: switch
// HACK(alice, acme/dup#4) and https://github.com/acme/dup/issues/4
// TODO(acme/merged#5)
// TODO(acme/moved#6)
// TODO(acme/missing#7)
// TODO(acme/down#8)
// TODO(bad_owner!/repo#9)
// TODO(acme/done#2): same blocker again
let text = \"TODO(acme/done#2)\";
";

fn transport() -> Canned {
    Canned::default()
        .with("acme/open/issues/1", 200, r#"{"state":"open","html_url":"https://github.com/acme/open/issues/1"}"#)
        .with("acme/done/issues/2", 200, r#"{"state":"closed","state_reason":"completed"}"#)
        .with("acme/wontfix/issues/3", 200, r#"{"state":"closed","state_reason":"not_planned"}"#)
        .with("acme/dup/issues/4", 200, r#"{"state":"closed","state_reason":"duplicate"}"#)
        .with("acme/merged/issues/5", 200, r#"{"state":"closed","pull_request":{"merged_at":"2026-01-01T00:00:00Z"}}"#)
        .respond(
            "https://api.github.com/repos/acme/moved/issues/6",
            IssueResponse {
                status: 301,
                location: Some("https://api.github.com/repositories/42/issues/60".into()),
                ..IssueResponse::default()
            },
        )
        .respond(
            "https://api.github.com/repositories/42/issues/60",
            IssueResponse {
                status: 200,
                body: br#"{"state":"closed","state_reason":"completed","html_url":"https://github.com/newco/moved/issues/60"}"#.to_vec(),
                ..IssueResponse::default()
            },
        )
        .with("acme/missing/issues/7", 404, "")
}

/// Each finding as its check, anchored text, and message.
fn findings<'a>(
    source: &'a str,
    report: &'a omnicaliber_core::rules::CheckResult,
) -> Vec<(&'a str, &'a str, &'a str)> {
    report
        .findings
        .iter()
        .map(|finding| {
            (
                finding.finding_code.as_deref().unwrap(),
                &source[finding.span.clone()],
                finding.message.as_str(),
            )
        })
        .collect()
}

fn errors(report: &omnicaliber_core::rules::CheckResult) -> Vec<&str> {
    report
        .errors
        .iter()
        .map(|error| error.message.as_str())
        .collect()
}

#[tokio::test]
async fn reports_each_outcome_and_keeps_unanswered_lookups_unchecked() {
    let transport = Arc::new(transport());
    let issues = service(transport.clone());
    let report = run("a.rs", SOURCE, Some(&issues)).await;
    let resolved = "acme/done#2 was closed as completed (GitHub, observed 2026-12-10); the blocker is resolved, so this TODO is ready to do.";
    assert_eq!(
        findings(SOURCE, &report),
        [
            (
                "resolved",
                "TODO(acme/done#2): drop the workaround",
                resolved
            ),
            (
                "not-planned",
                "FIXME https://github.com/acme/wontfix/issues/3: switch",
                "acme/wontfix#3 was closed as not planned (GitHub, observed 2026-12-10); the blocker won't be fixed, so rethink this TODO."
            ),
            (
                "duplicate",
                "HACK(alice, acme/dup#4) and https://github.com/acme/dup/issues/4",
                "acme/dup#4 was closed as a duplicate (GitHub, observed 2026-12-10); point this TODO at the issue it duplicates."
            ),
            (
                "resolved",
                "TODO(acme/merged#5)",
                "acme/merged#5 was merged (GitHub, observed 2026-12-10); the blocker is resolved, so this TODO is ready to do."
            ),
            (
                "moved",
                "TODO(acme/moved#6)",
                "acme/moved#6 moved to newco/moved#60, where it was closed as completed (GitHub, observed 2026-12-10); update this TODO's reference."
            ),
            (
                "malformed-reference",
                "TODO(bad_owner!/repo#9)",
                "This TODO's issue reference is malformed: `bad_owner!` is not a valid GitHub owner."
            ),
            (
                "resolved",
                "TODO(acme/done#2): same blocker again",
                resolved
            ),
        ]
    );
    assert_eq!(
        errors(&report),
        [
            "omnicaliber/todo-issue: acme/down#8 was not checked: the request failed: connection refused",
            "omnicaliber/todo-issue: acme/missing#7 was not checked: GitHub returned 404, so the issue is deleted or private to this token",
        ]
    );
    // One request per distinct reference plus the redirect; the string literal is never read.
    assert_eq!(transport.requests(), 9);

    // Within the cache lifetime a second run sends only the failed lookup again.
    let again = run("a.rs", SOURCE, Some(&issues)).await;
    assert_eq!(findings(SOURCE, &again), findings(SOURCE, &report));
    assert_eq!(transport.requests(), 9);
}

#[tokio::test]
async fn markdown_comments_suppressions_and_a_missing_service() {
    let source = "<!-- TODO(acme/done#2): ready -->\n\n<!-- omnicaliber-disable-next-line omnicaliber/todo-issue -->\n<!-- TODO(acme/wontfix#3) -->\n\nTODO(acme/dup#4) in prose\n";
    let transport = Arc::new(transport());
    let report = run("notes.md", source, Some(&service(transport.clone()))).await;
    assert_eq!(
        findings(source, &report)
            .into_iter()
            .map(|(check, text, _)| (check, text))
            .collect::<Vec<_>>(),
        [("resolved", "TODO(acme/done#2): ready")]
    );
    assert!(report.errors.is_empty());
    assert_eq!(transport.requests(), 1);

    let report = run("notes.md", source, None).await;
    assert!(report.findings.is_empty());
    assert_eq!(
        errors(&report),
        ["omnicaliber/todo-issue requires an issue-state service; 1 reference(s) were not checked"]
    );
    // A file without references needs no service.
    assert!(
        run("a.py", "# TODO: someday\n", None)
            .await
            .errors
            .is_empty()
    );
}

#[test]
fn only_reference_shaped_tag_items_and_numbered_urls_are_references() {
    let found = |tag: Option<&str>, text: &str| -> Vec<String> {
        references(tag, text)
            .into_iter()
            .map(|written| match written {
                Written::Valid(reference) => reference.to_string(),
                Written::Malformed(message) => format!("malformed: {message}"),
            })
            .collect()
    };
    assert_eq!(
        found(Some("C#, F#, JIRA#123, issue#5, #12, alice"), ""),
        [""; 0]
    );
    assert_eq!(found(Some("alice, acme/api#7"), ""), ["acme/api#7"]);
    assert_eq!(found(Some("acme/api#x"), "").len(), 1);
    assert_eq!(
        found(
            None,
            "file a bug at https://github.com/foo/bar/issues/new or /issues/new/choose, see https://github.com/foo/bar/issues and notgithub.com/a/b/issues/1"
        ),
        [""; 0]
    );
    assert_eq!(
        found(
            None,
            "**https://github.com/a/b/issues/1** and (github.com/a/b/pull/2#discussion_r1)."
        ),
        ["a/b#1", "a/b#2"]
    );
}
