---
status: accepted
date: 2026-12-02
visibility: public
---

# 0013: Record and replay model decisions for rule tests

## Context

The rule-testing harness ([ADR 0012](0012-rule-testing-harness.md)) compares a
rule's findings against declared cases. Most rules are pure, but a rule may
issue a non-deterministic, paid model decision. Testing that against the live
provider is the headline pitfall in the
rule-testing research: it is
flaky (prose and confidence vary run to run), slow, offline-broken, and billed
every run. Record/replay is the one capability no surveyed code linter needed,
because their rules are pure and local; it is the distinguishing requirement
here, so it earns a durable record.

One fact shapes the whole decision. A Plugin Communication Protocol version 1 worker is
pure: the host
injects no provider and runs no paid-call accounting for it
([ADR 0008](0008-worker-plugins.md)), and the Python and JavaScript SDKs expose
local rules only. The only place a model decision happens today is the built-in
Rust path, the `OpenRouter` client in [`src/decisions.rs`](../../src/decisions.rs),
which already keys an exact persistent cache on the full request
([ADR 0006](0006-persistent-decisions.md)) and can target a local test endpoint
through `with_endpoint`. So "mock the worker's call" has nothing to intercept
yet; the seam that exists is the client, and the design must also survive the
day a worker can make a host-mediated decision.

## Options

Calling the live provider in tests is rejected for the reasons above.

A golden file of the model's full output has the bless-blind failure mode
golden harnesses always have, and here the output is model prose that churns on
every reworded completion, so a stored copy records whatever the model last said
rather than what the rule should conclude.

A host provider callback added now (a protocol change so the host mediates every
worker decision and records centrally) is the clean long-term home and is where
this is headed, but it is a large protocol change to land before any rule test
can replay, and nothing authored can use it today.

A VCR-style cassette at the client seam records each decision response keyed on
the exact request and replays it offline. Reusing the `decision-cache-v1` key
means a recording is independent of where the call is mediated, so the same
cassette replays through the client today and through a host callback later.

## Decision

Add a file-backed cassette ([`src/decision_cassette.rs`](../../src/decision_cassette.rs))
attached to the decision client with `with_cassette`. It keys every entry with
the shared `decision-cache-v1` material (credential scope, endpoint, model
namespace, and request body), identical to the persistent cache, so a decision
recorded by the host replays byte for byte.

Replay is the default and serves answers offline; a request the cassette never
recorded is an error, never a silent live call, so an absent or stale cassette
fails loudly. Recording is a deliberate, separate mode that fetches a miss once
and appends it to the tape in a stable, diffable order. Keying on the full
request means an intentional prompt or model change misses every stale entry and
forces a visible re-record rather than quietly reusing an answer to a different
question. Planning still bypasses the cassette, as it bypasses the cache.

Today the cassette applies to the built-in model-backed rules, the only decision
path that exists. It is deliberately design-ahead for authored rules: when the
Plugin Communication Protocol grows a host-mediated decision callback, a worker's
decisions
flow through the same client seam and replay from the same tape with no change
to the cassette format.

## Consequences

Model-backed rule tests become deterministic, offline, and free to re-run, which
is what lets the [ADR 0012](0012-rule-testing-harness.md) harness cover a rule
that makes a paid judgment rather than only pure rules.

A cassette is scoped to a credential digest, inheriting the cache's partition
([ADR 0006](0006-persistent-decisions.md)): a recording made with one key does
not replay under another. Tests therefore pin a fixed test key. This is the same
tradeoff the cache already makes and keeps a real key out of a committed tape.

Record/replay has a known flip side the research calls out: a recorded response
can outlive the behavior it captured, so a green suite can hide live provider
drift. Full-request keying and a deliberate re-record command make an intended
change visible, but detecting unintended drift still requires periodically
re-recording against the live provider. A cassette that never re-records is a
golden file that never gets reviewed.

The cassette tests a decision's replay, not that the live provider still agrees,
and the harness tests a rule in isolation, not that it is wired into the product
([ADR 0012](0012-rule-testing-harness.md) keeps the host-side integration tests
as the backstop). Autofix assertion is still out of scope until the protocol
supports edits. Implementation evidence:
[`src/decision_cassette.rs`](../../src/decision_cassette.rs),
[`src/decisions.rs`](../../src/decisions.rs), and the record/replay tests in
[`tests/decisions.rs`](../../tests/decisions.rs).
