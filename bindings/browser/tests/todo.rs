//! TODO rules in the browser host: issue lookups await the page's transport,
//! and date expiry runs synchronously.
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use omnicaliber_browser::{RunOptions, lint_json, lint_local_json, lint_remote_json};
use omnicaliber_core::{
    cancellation::Cancellation,
    decisions::{
        OpenRouter, OpenRouterConfig,
        transport::{DecisionTransport, TransportFuture},
    },
    issue_state::{
        IssueCacheStorage, IssueResponse, IssueStates, IssueTransport, IssueTransportFuture,
    },
};

/// Closes every issue as completed, except `acme/down`, which has no network.
struct Page;

impl IssueTransport for Page {
    fn get<'a>(&'a self, url: &'a str, _etag: Option<&'a str>) -> IssueTransportFuture<'a> {
        Box::pin(async move {
            if url.contains("/acme/down/") {
                return Err("network error".into());
            }
            Ok(IssueResponse {
                status: 200,
                body: br#"{"state":"closed","state_reason":"completed"}"#.to_vec(),
                ..IssueResponse::default()
            })
        })
    }
}

/// These rules ask no model, so a request is a failure.
struct NoRequests;

impl DecisionTransport for NoRequests {
    fn post(&self, _body: serde_json::Value) -> TransportFuture<'_> {
        Box::pin(async { Err("unexpected model request".into()) })
    }
}

const RULES: &str = r#"{"rules":{"omnicaliber/front-matter-truncated-value":{"enabled":false},"omnicaliber/no-em-dash":{"enabled":false},"omnicaliber/suppression-reason":{"enabled":false},"omnicaliber/unused-suppression":{"enabled":false},"omnicaliber/todo-issue":{},"omnicaliber/todo-date":{"options":{"today":"2026-12-10"}}}}"#;
const SOURCE: &str = "# Notes\n\n<!-- TODO(acme/done#1): ready -->\n<!-- TODO(acme/down#2): offline -->\n<!-- TODO(2026-01-01): expired -->\n";

fn options(path: &str) -> RunOptions {
    RunOptions {
        path: Some(path.into()),
        ..RunOptions::default()
    }
}

fn checks(result: &serde_json::Value) -> Vec<(&str, &str)> {
    result["findings"]
        .as_array()
        .map_or_else(Vec::new, |findings| {
            findings
                .iter()
                .filter_map(|finding| {
                    Some((
                        finding["rule_id"].as_str()?,
                        finding["finding_code"].as_str()?,
                    ))
                })
                .collect()
        })
}

#[tokio::test]
async fn issue_lookups_await_the_page_transport() -> Result<(), String> {
    let issues = IssueStates::new(Arc::new(Page), IssueCacheStorage::Memory);
    let config = serde_json::from_str(RULES).map_err(|error| error.to_string())?;
    let result = lint_local_json(
        SOURCE,
        config,
        &options("notes.md"),
        Some(&issues),
        &Cancellation::default(),
    )
    .await?;
    assert_eq!(
        checks(&result),
        [
            ("omnicaliber/todo-issue", "resolved"),
            ("omnicaliber/todo-date", "expired")
        ],
        "{result}"
    );
    let text = result.to_string();
    assert!(
        text.contains("acme/down#2 was not checked: the request failed: network error"),
        "{result}"
    );
    assert_eq!(
        result["coverage"],
        serde_json::json!([
            {"rule_id": "omnicaliber/todo-date", "status": "completed"},
            {"rule_id": "omnicaliber/todo-issue", "status": "incomplete"},
        ]),
        "{result}"
    );

    // The same TypeScript comments, through the code path.
    let config = serde_json::from_str(RULES).map_err(|error| error.to_string())?;
    let result = lint_local_json(
        "// TODO(acme/done#1): ready\nconst x = \"TODO(acme/done#3)\";\n",
        config,
        &options("src/a.ts"),
        Some(&issues),
        &Cancellation::default(),
    )
    .await?;
    assert_eq!(
        checks(&result),
        [("omnicaliber/todo-issue", "resolved")],
        "{result}"
    );
    Ok(())
}

#[test]
fn the_synchronous_entry_point_runs_dates_and_reports_issue_lookups_as_unsupported()
-> Result<(), String> {
    let result = lint_json(SOURCE, RULES, &options("notes.md"))?;
    assert_eq!(
        checks(&result),
        [("omnicaliber/todo-date", "expired")],
        "{result}"
    );
    assert!(
        result
            .to_string()
            .contains("deterministic linked-source rules"),
        "{result}"
    );
    Ok(())
}

#[tokio::test]
async fn a_bare_directive_that_hides_an_expired_todo_is_in_use() -> Result<(), String> {
    const CONFIG: &str = r#"{"rules":{"omnicaliber/no-em-dash":{},"omnicaliber/suppression-reason":{"enabled":false},"omnicaliber/unused-suppression":{},"omnicaliber/todo-date":{"options":{"today":"2026-12-10"}}}}"#;
    let provider = OpenRouter::with_transport(
        OpenRouterConfig::default(),
        Arc::new(NoRequests),
        "bare-directive",
    )?;
    let hides = "<!-- omnicaliber-disable-next-line -->\n<!-- TODO(2020-01-01): expired -->\n";
    let code = "# <!-- omnicaliber-disable-next-line -->\nx = 1\n";
    let unused = "omnicaliber/unused-suppression";
    for (options, source, expected) in [
        (options("notes.md"), hides, None),
        // Linked-source rules don't read this form in code, or a file without a path.
        (options("notes.py"), code, Some(unused)),
        (RunOptions::default(), hides, Some(unused)),
    ] {
        let config = serde_json::from_str(CONFIG).map_err(|error| error.to_string())?;
        let cancel = Cancellation::default();
        for result in [
            lint_json(source, CONFIG, &options)?,
            lint_local_json(source, config, &options, None, &cancel).await?,
            lint_remote_json(source, CONFIG, &provider, &cancel, &options).await?,
        ] {
            let found: Vec<_> = result["findings"]
                .as_array()
                .ok_or("no findings")?
                .iter()
                .filter_map(|finding| finding["rule_id"].as_str())
                .collect();
            assert_eq!(found, Vec::from_iter(expected), "{result}");
        }
    }
    Ok(())
}

/// Counts requests, and closes every issue as completed.
#[derive(Default)]
struct Counted(AtomicUsize);

impl IssueTransport for Counted {
    fn get<'a>(&'a self, url: &'a str, etag: Option<&'a str>) -> IssueTransportFuture<'a> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Page.get(url, etag)
    }
}

#[tokio::test]
async fn a_suppressed_todo_looks_up_no_issue_and_uses_its_directive() -> Result<(), String> {
    let transport = Arc::new(Counted::default());
    let issues = IssueStates::new(transport.clone(), IssueCacheStorage::Memory);
    let config = r#"{"rules":{"omnicaliber/suppression-reason":{"enabled":false},"omnicaliber/todo-issue":{},"omnicaliber/unused-suppression":{}}}"#;
    let todo = "<!-- TODO(acme/done#1): ready -->\n";
    for (directive, expected, requests) in [
        ("<!-- omnicaliber-disable-next-line -->\n", vec![], 0),
        (
            "<!-- omnicaliber-disable-next-line omnicaliber/todo-issue -->\n",
            vec![],
            0,
        ),
        ("", vec![("omnicaliber/todo-issue", "resolved")], 1),
    ] {
        let result = lint_local_json(
            &format!("{directive}{todo}"),
            serde_json::from_str(config).map_err(|error| error.to_string())?,
            &options("notes.md"),
            Some(&issues),
            &Cancellation::default(),
        )
        .await?;
        assert_eq!(checks(&result), expected, "{directive}: {result}");
        assert_eq!(result["errors"], serde_json::json!([]), "{result}");
        assert_eq!(transport.0.load(Ordering::SeqCst), requests, "{directive}");
    }

    // A TODO that names no issue gives the directive nothing to hide.
    let source =
        "<!-- omnicaliber-disable-next-line omnicaliber/todo-issue -->\n<!-- TODO: tidy -->\n";
    let result = lint_local_json(
        source,
        serde_json::from_str(config).map_err(|error| error.to_string())?,
        &options("notes.md"),
        Some(&issues),
        &Cancellation::default(),
    )
    .await?;
    assert_eq!(
        result["findings"].as_array().map(Vec::len),
        Some(1),
        "{result}"
    );
    assert_eq!(
        result["findings"][0]["rule_id"], "omnicaliber/unused-suppression",
        "{result}"
    );
    Ok(())
}
