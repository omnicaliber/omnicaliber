---
status: accepted
date: 2026-12-05
visibility: public
---

# 0038: Share host model services with semantic workers

## Context

[Issue #270](https://example.org/contribution) needs a
semantic custom rule to consume the same provider capacity and spending allowance
as built-in checks. The first rule compares a sales promise with approved product
capabilities. It reports contradictions and leaves unsupported or ambiguous
promises incomplete. Offline fixtures establish execution behavior; they do not
establish model accuracy.

[ADR 0037](0037-shared-run-results-and-baselines.md) supplies shared results and
baseline handling. This decision supersedes its exclusion of model-backed
built-ins from mixed runs and the absence of host provider callbacks in
[ADR 0008](0008-worker-plugins.md). Trusted process execution remains unchanged.

## Options

A provider client inside each worker would duplicate concurrency, credentials,
and budget policy. A separate HTTP gateway would require another lifecycle and
identity boundary for a local check. Returning a batch of model requests before
evaluation would prevent rules from validating inputs and making later requests
based on earlier answers without more invocation rounds.

A conversation over the existing process pipes allows ordinary rule code to
request a judgment while the host retains provider ownership. It requires
framing and bounded pipe handling, which belong with the subprocess code.

## Decision

Named-input rules declare `omnicaliber/decisions@1` in `services`. During their
check invocation, stdin and stdout carry JSON lines: an initial check request,
zero or more sequential `decide@1` callbacks and replies, then the usual final
response. Input planning never receives this service. Other worker operations
retain their one-request execution. Capability negotiation remains in protocol 1;
the new conversation applies only to exports that declare the service.

Callbacks supply text evidence and named yes/no questions. The host supplies
model selection, credentials, logical request identity, qualified rule identity,
and captured input attribution. A callback cannot select an account or override
its source snapshots. The response includes validated probabilities and the model
identity. The narrow question contract meets the first rule's needs without
introducing tools, retrieval, or arbitrary provider request bodies.

One metered `OpenRouter` instance serves built-in checks and workers. Service
setup rejects clients with an attached verifier, whose independent account and
execution limits cannot satisfy this service contract. Its clones
share concurrency, cooldown, cache, and account. Every attempt reserves estimated
cost before dispatch. The existing account reconciles available usage and keeps
estimates for unknown charges. Source attribution stays outside cache identity,
so reused work carries each dependent check's context without another charge.

The worker deadline covers pipe I/O, callback queueing, retries, and final exit.
Cancellation or expiry drops the conversation and terminates the direct child.
Dispatched reservations remain in the account. A response received before the
check discards its answer remains reconciled. Callback errors are also retained
by the host, so a worker cannot turn a failed decision into a completed check by
ignoring the error reply.

## Consequences

Model dispatch requires an execution account with explicit price assumptions.
The limit remains best effort: an estimate is not a hard billing cap. Planning
reports selected coverage without executing workers or initializing a provider;
it cannot estimate model requests that depend on executing custom code.
Deterministic selections require no paid-call configuration.

A conversation permits one outstanding callback and at most 1,024 callbacks.
Worker output and stderr each have an 8 MiB limit. Callback requests allow at most
64 nonblank questions. More parallelism comes from the host's bounded artifact
execution, with every request still using the same provider limits.

Accounting covers host-managed calls only. Workers retain ambient environment
and network access and can make unaccounted calls themselves. This service does
not sandbox workers or prevent malicious evidence instructions from influencing
a model. The example treats evidence as data in its questions; model quality and
resistance to injected instructions need separate evaluation.

Evidence: [model service](../../src/execution/model_calls.rs),
[process conversation](../../src/adapter_process.rs),
[offline tests](../../tests/worker_models.rs), and
[worker contract](../requirements/rules.md#host-managed-decisions).
