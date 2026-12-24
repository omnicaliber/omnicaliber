---
visibility: public
---

# TODO conditions

TODO rules report a TODO whose condition has been met, so the TODO is ready to
act on. This specification covers the TODO comments the rules read, the rules
that check GitHub issues, dates, and conditions about the world, and the
issue-state service the issue rule uses
([ADR 0054](../decisions/0054-host-owned-issue-state-service.md)). Every rule
is opt-in and never edits code. The issue and date rules report warnings; the
world-claim rule reports info, like fact-checking.

## TODO comments

The rules run in the [source stage](rules.md#stage) and read only the comments
it extracts: code comments in Rust, JavaScript, TypeScript, TSX, and Python,
`#` comments in YAML and TOML, HTML comments in Markdown, and
[MDX comments](markdown.md#mdx). Strings, data
values, and Markdown prose never match.

A TODO starts at a comment line whose text begins with an uppercase `TODO`,
`FIXME`, or `HACK`, optionally after a `-` or `*` bullet, followed by the end of
the line, a colon, whitespace, or a parenthesized tag: `TODO(owner/repo#123):`.
`TODOS` and lowercase `todo` are not markers. The TODO continues through the
comment lines on the lines directly below it, up to a blank comment line, the
next marker, a suppression directive, or a doc comment (`///`, `//!`, `/**`).
A continuation line must be a standalone comment, so a comment that trails
code is never part of a TODO. Findings anchor to the marker line.

A tag holds items separated by commas or whitespace, such as
`TODO(alice, owner/repo#123, 2027-03-01)`. Each rule reads the items shaped
for it and ignores the rest.

## Issue rule

`omnicaliber/todo-issue` reports TODOs whose GitHub issue or pull request
closed or moved. A TODO names one as a tag item that contains `github.com` or
has a `/` before its `#`, such as `owner/repo#123`, or as a GitHub issue or pull
request URL with a number anywhere in its text. Other tag items, such as
`JIRA#12` or `C#`, and URLs such as `.../issues/new` are not references.
Trailing punctuation after a URL is ignored. Same-repository references such as
`TODO(#N)` need the git remote and are not checked. Each distinct reference
in a file is looked up once, with up to four lookups in flight.

| Outcome                                | Finding code          | Finding                                      |
| -------------------------------------- | --------------------- | -------------------------------------------- |
| `Open`, `Reopened`                     | none                  | none                                         |
| `Completed`, `Merged`                  | `resolved`            | the blocker is resolved; the TODO is ready   |
| `NotPlanned`, `ClosedUnmerged`         | `not-planned`         | the blocker won't be fixed; rethink the TODO |
| `Duplicate`                            | `duplicate`           | point the TODO at the issue it duplicates    |
| `ClosedOther`                          | `closed`              | check whether the blocker is resolved        |
| `Moved`                                | `moved`               | update the reference; names the new state    |
| A reference that doesn't parse         | `malformed-reference` | names the malformed part                     |
| Not checked, or no issue-state service | none                  | execution failure; the check is incomplete   |

Messages name the reference and the UTC date GitHub last confirmed its state,
such as `(GitHub, observed 2026-12-10)`. Baseline identity ignores message
wording, so the date doesn't change a finding's identity. A not-checked lookup
names its reason, such as a 404 for an issue that is deleted or private to the
token. `--plan` drops the rule, so planning sends no requests.

## Date rule

`omnicaliber/todo-date` reports a TODO with a `YYYY-MM-DD` tag item on or
before today, as `expired`. An item of that shape that isn't a calendar date,
such as `2027-02-30`, is `malformed-date`. Other items are ignored. Today is the UTC
date when each file is checked; the `today` option pins it for reproducible
runs. The rule needs no service and runs in the language server.

## World-claim rule

`omnicaliber/todo-world-claim` reports a TODO that waits on a public condition
which web evidence says now holds, such as
`TODO: remove the polyfill once Safari supports the Popover API`. It reports
info findings and needs a decision provider with a web-grounded verifier.

The condition is the clause after the first `once`, `as soon as`, or `until`.
Without one, it is the clause after the first `when`, `after`, or `if`, and
without those it is the whole TODO, so
`TODO: after refactoring, remove once Safari supports X` waits on
`Safari supports X`. No marker is needed, so every TODO the other rules don't
own costs one gate request on its first run. TODOs with an issue reference or a date tag item belong to the other
two rules and are skipped. Each condition goes through the
[fact-checking egress gate](fact-checking.md#extraction-and-the-local-egress-gate)
on the configured selection provider, which may run remotely. It answers `open_world_suitable` and `salience` in
one cached request. The `todo_world_claim` options may include
[`salience_context`](fact-checking.md#reader-and-project-context) to describe
which conditions matter to the team. Only the selector receives that text.
It receives the extracted condition without surrounding code.
The gate never asks `prior_contradicted`. A condition is
expected to change, so the gate model's training data is stale by design, and
only the verifier can settle one. A condition below
`suitability_threshold` (default `0.5`) shall stay out of web verification.
A condition below `salience_floor` (default `0.0`) is skipped. Neither
produces a finding. The gate shall reject web-grounded selection providers.

Each cleared, salient condition goes to the provider's web-grounded verifier in
its own request, which asks whether the condition is true today. The verifier
answers `holds` and `not_yet`, which map through `verdict_threshold` (default `0.5`) as
fact-checking's `supported` and `contradicted` do.

| Verdict                                                 | Finding code    | Finding                                        |
| ------------------------------------------------------- | --------------- | ---------------------------------------------- |
| Holds                                                   | `condition-met` | the TODO is ready to do; confidence is `holds` |
| Not yet                                                 | none            | none                                           |
| Insufficient                                            | `insufficient`  | the evidence doesn't settle the condition      |
| Ambiguous                                               | `ambiguous`     | the evidence points both ways                  |
| No sources, a failed or refused request, or no verifier | none            | execution failure; the TODO is not checked     |

The request also carries `recheck_window`, the first day of the current
`recheck_days` window (default 7, at most 90) counted from 1970-01-01. It is
part of the request's cache identity, so the decision cache reuses a verdict
within the window and the next window requests it again. Findings cite the
verifier's sources and say the verdict was fetched on or after the window's
first day. Gate answers carry no date and are reused for the cache's lifetime.
The `today` option pins the date for replays and tests; a pinned date keeps
reusing one window's verdicts. Verifier requests count against the run's budget; a request the budget
refuses leaves its TODO not checked.

The playground runs the gate with the page's AI provider. The browser has no
web-grounded verifier, so each cleared condition is reported as not checked.

## Issue references

`issue_state::IssueReference` names a GitHub issue or pull request. It parses
two forms:

- `owner/repo#123`
- `https://github.com/owner/repo/issues/123` or `.../pull/123`. The scheme and
  `www.` are optional. Later path segments such as `/files`, a query, and a
  fragment are ignored.

Owners must be valid GitHub logins: 1–39 alphanumerics or single inner hyphens.
Repository names are 1–100 alphanumerics, `.`, `-`, or `_`, excluding `.` and
`..`. Numbers are positive decimal integers. A malformed reference reports
which part is invalid. Owner and repository names compare case-insensitively in
equality, hashing, and cache keys.

## Issue-state service

`issue_state::IssueStates` answers `lookup(reference, cancel)` with an
`IssueLookup`. Each lookup has an outcome, the time GitHub last confirmed that
outcome, and its source. The source is one of `Cache`, `Revalidated`,
`Network`, or `NotRequested`.

| GitHub response                          | Outcome            | Checked | Reused |
| ---------------------------------------- | ------------------ | ------- | ------ |
| Open issue                               | `Open`             | yes     | yes    |
| Open with `state_reason: reopened`       | `Reopened`         | yes     | yes    |
| Closed with `state_reason: completed`    | `Completed`        | yes     | yes    |
| Closed with `state_reason: not_planned`  | `NotPlanned`       | yes     | yes    |
| Closed with `state_reason: duplicate`    | `Duplicate`        | yes     | yes    |
| Closed pull request with `merged_at`     | `Merged`           | yes     | yes    |
| Closed pull request without `merged_at`  | `ClosedUnmerged`   | yes     | yes    |
| Closed with no or another `state_reason` | `ClosedOther`      | yes     | yes    |
| 301                                      | `Moved`            | yes     | yes    |
| 404                                      | `NotFound`         | no      | yes    |
| 410                                      | `Gone`             | no      | yes    |
| 429, or 403 with a rate-limit signal     | `RateLimited`      | no      | no     |
| No status, or the request timed out      | `Transport`        | no      | no     |
| Any other status                         | `UnexpectedStatus` | no      | no     |
| 200 whose body is not an issue           | `InvalidResponse`  | no      | no     |
| Run cancelled                            | `Cancelled`        | no      | no     |

An outcome that is not checked leaves the TODO not checked. It never passes. A
404 cannot distinguish a deleted issue from a private one. Only reused outcomes
carry an observation time.

For a 301, the service follows the `Location` header once if it is within
`https://api.github.com`. A 301 also answers every issue in a renamed
repository. When the destination is an issue, `Moved` carries the new reference,
parsed from `html_url`, and the issue's state there. When `Location` leaves the
API origin, `Moved` has neither. When the follow itself fails, the lookup
reports that failure instead, such as `Transport` or `RateLimited`, and it is
not reused.

### Requests

- Lookups of the same reference wait for one request and share its result. A
  failed lookup answers lookups of the same reference for one minute, with
  source `Cache` and no observation time, so waiters during an outage don't
  each wait out a timeout. Failures are never persisted.
- The service sends requests to GitHub one at a time. Each has a 15-second
  timeout, and a timeout is a `Transport` outcome.
- Requests stop until the rate limit resets after a 429, a 403 with
  `Retry-After`, or any response with `X-RateLimit-Remaining: 0`, including a
  successful one. The reset comes from `Retry-After` (seconds or an HTTP date),
  then `X-RateLimit-Reset`, then one minute, and is capped at one hour. Lookups
  that need a request before then return `RateLimited` with source
  `NotRequested`. Only the 429 and 403 responses are themselves `RateLimited`.
- Cancellation returns `Cancelled` with source `NotRequested`, even when a
  request was in flight, and caches nothing.

### Cache

A reused outcome is fresh for 24 hours after GitHub confirmed it, and a fresh
lookup sends no request. Hosts can change the lifetime with `with_ttl`. A stale
entry with an `ETag` is revalidated with `If-None-Match`. A 304 response keeps
the outcome and sets its observation time to the response time, which starts a
new lifetime. Any other response replaces the entry, and a failure that is not
reused leaves the stale entry for the next lookup to revalidate.

Storage is chosen at construction with `IssueCacheStorage`:

- `Disabled` sends a request for every lookup and does not coalesce them. A
  zero lifetime behaves the same way.
- `Memory` reuses outcomes within the service.
- `Database(location)` also persists outcomes in the `issue_states_v1` table of a
  `SQLite` database. It is native only.

Persistence follows the URL retrieval rules. Reads never create the database.
Unreadable or corrupt entries cause a request, and a failed write leaves the
lookup usable. Entries observed in the future are ignored. Writes prune entries
older than a year and keep at most 100,000. The table stores the lowercased
reference, the outcome, the `ETag`, and the observation time. It stores no
response bodies.

Cache keys include whether the transport is authenticated. A private issue is a
404 without credentials, so an anonymous 404 never answers an authenticated
lookup, and an authenticated state never answers an anonymous one.

`with_clock` replaces the wall clock used for freshness, observation times,
and rate-limit resets, so tests and replays are reproducible.

### Transport

Hosts supply an `IssueTransport`. It sends one `GET` with an optional
`If-None-Match` and returns the status, the `ETag`, `Retry-After`,
`X-RateLimit-Remaining`, `X-RateLimit-Reset`, and `Location` headers, and the
body. It must not follow redirects, must send credentials only to
`https://api.github.com`, and must keep credentials out of errors. Its
`authenticated` method reports whether requests carry credentials; it defaults
to `false`. Native and browser futures differ only in `Send`.

The native `GitHubTransport` uses `reqwest` with redirects disabled. It sends
the GitHub JSON media type and API version `2022-11-28`, refuses URLs outside
the API origin, and fails a response body larger than 1 MiB.
`GitHubTransport::from_env` authenticates with `GITHUB_TOKEN` when it is set and
non-empty. Its errors name a category, never the URL or headers.

### Host composition

`execution::Services::issues` carries an optional `&IssueStates`. It is `None`
by default, including in `Services::new`. Separate services have separate
memory caches and rate-limit state; services that share a database path share
persisted outcomes. Behavioral coverage is in `src/issue_state/tests.rs`.

The CLI's check, watch, and MCP server runs build one service per process with
`GitHubTransport::from_env`. It stores observations in the decision database
under the cache directory, and `--no-cache` disables storage. The language
server runs only deterministic rules, so it never builds one. Plugin hosts don't
run the source stage and carry no service. The browser playground keeps one
service for the page session ([bindings](bindings.md#browser-playground)). Its
transport refuses URLs outside `https://api.github.com` and bodies over 1 MiB,
as the native transport does. A browser hides a redirect's status and
`Location`, so the page reports every redirect as a 301 without a destination.

Evidence: [TODO comments](../../rules-engineering/src/evaluation/todo.rs),
[issue rule](../../rules-engineering/src/evaluation/todo_issue.rs) and its
[tests](../../rules-engineering/src/evaluation/todo_issue/tests.rs),
[date rule](../../rules-engineering/src/evaluation/todo_date.rs),
[world-claim rule](../../rules-engineering/src/evaluation/todo_world_claim.rs) and
its [tests](../../tests/todo_world_claim.rs),
[CLI composition](../../omnicaliber-cli/src/main.rs), and
[browser tests](../../bindings/browser/tests/todo.rs).

## Someday

- **Same-repository references.** Check `TODO(#N)` by resolving the repository
  from the file's GitHub remote. Resolve it per file, not from the working
  directory, and leave the TODO not checked when there is no GitHub remote.
- **Release conditions.** A closed issue doesn't mean the fix has shipped. A TODO
  could wait for a package-registry version or Git tag that contains the fix. A failed lookup leaves the TODO not checked, as an
  issue lookup does.
- **Browser-support conditions from structured data.** Answer conditions such
  as "once Safari supports the Popover API" from web-features or
  browser-compat-data before sending them to the web-grounded verifier, which
  costs a budgeted request.
  Fall back to the verifier when the data has no answer, and record the data's
  source and version in the finding.
- **Other trackers.** Extend reference parsing and the issue-state service to
  GitLab, Jira, and other trackers. Keep the same outcomes: an unanswered lookup
  is not checked, and `not planned` stays separate from `completed`.
- **CLI integration test for the issue rule.** The native transport always calls
  GitHub, so no CLI test covers `omnicaliber/todo-issue`. A test transport the CLI
  can select would allow one.
