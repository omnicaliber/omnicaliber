//! TODO rules in the browser host: issue lookups await the page's transport,
//! and date expiry runs synchronously.
use std::sync::Arc;

use omnicaliber_browser::{RunOptions, lint_json, lint_local_json};
use omnicaliber_core::{
    cancellation::Cancellation,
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

const RULES: &str = r#"{"rules":{"omnicaliber/todo-issue":{},"omnicaliber/todo-date":{"options":{"today":"2026-12-10"}}}}"#;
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
