---
status: accepted
date: 2026-12-02
visibility: public
---

# 0012: Rule-testing harness as a host-side valid/invalid case runner

## Context

Plugin authors have no author-facing way to assert that a rule fires where it
should and stays silent where it should not. Only the host-side
[contract tests](../../omnicaliber-cli/tests/plugins.rs) exercise the protocol, and they are
written in Rust against the shipped examples, so a rule author in Python or
JavaScript cannot express "this input yields this finding, that input yields
nothing" without reconstructing the host.

The rule-testing and fixture-harness research
surveys the prior art and reduces every mature harness to four choices: where
expected findings live (inline annotations vs a sidecar case table), how a
finding is identified (message text vs stable id plus location), how autofix is
asserted, and how output is blessed. Two facts make this project's situation
different from every tool surveyed. First, artifacts are prose, Markdown, HTML,
PDF, and CSV, not reliably comment-bearing source, so the inline-annotation
model that fits code does not transfer. Second, rules are polyglot (Python,
JavaScript, Rust, Wasm), so binding the harness to one language's test runner
would recreate the lockstep-migration churn that `textlint-tester` and
stylelint inflicted on their downstreams. This needs a durable record because it
fixes an author-facing contract across every rule language and the Plugin Communication Protocol.

Autofix assertion and the record/replay of non-deterministic paid model
decisions are deliberately out of scope here; model-call handling is
[ADR 0013](0013-decision-record-replay.md), and autofix waits for edits to land.

## Options

Inline annotations in the fixture (Semgrep `# ruleid:`, RuboCop `^^^` carets)
give the highest fidelity, because the real artifact runs through the real
pipeline and "exactly these and no others" falls out for free. But they assume
the artifact can carry comments, which Markdown, PDF, and CSV cannot do
reliably, and the caret form is whitespace- and encoding-sensitive in a project
whose protocol already mixes UTF-8 byte and Unicode code-point indices.

Golden/snapshot files (CodeQL `.expected`, clippy `.stderr`) cost nothing to
author and cover the whole output, but the bless button records bugs as
expectations, and a golden file full of model-generated prose would churn on
every reworded completion.

A sidecar valid/invalid case table (ESLint `RuleTester`, and crucially
`textlint-tester`, which proves the model works for prose) lists passing and
failing cases next to the rule. It keeps expected findings out of the artifact,
works for non-comment-bearing formats, and, run over the existing process-level
`check` seam, stays independent of the rule's language.

## Decision

Build the harness as a host-side driver over a sidecar valid/invalid case table,
reusing the `check` process seam so it is language-agnostic by construction.

A case suite is JSON: a `policy`, the qualified `rule` under test, and `cases`.
Each case names either a `fixture` artifact (resolved against the suite file) or
inline `text` with a `format` suffix, plus the complete set of `expect`ed
findings. An empty `expect` asserts silence. The suite loader **requires at
least one negative (silent) case**, because a suite that only asserts "the rule
fires" ships false positives, which the `ok:`/`valid` cases in other tools
exist to prevent.

A finding is identified by its **stable qualified rule id plus the substring its
span covers** in the original source, never by the message. Messages are
presentation and may contain model-generated prose; asserting on them breaks
suites on copy edits. Matching is an exact multiset: every expectation must
match a distinct finding and no finding may be left over. Findings are
canonicalized (sorted by source line, column, rule id, then excerpt) before
comparison so the concurrent `--jobs` fan-out cannot flake the result or churn
the diagnostics.

The driver is `execution::harness` in the library, exercised from
`tests/harness.rs`, and surfaced as `omnicaliber plugins --test FILE...`. The
same case table runs against a Python, a Rust, and a JavaScript worker
([`examples/plugins`](../../examples/plugins/README.md)) to demonstrate that one
harness covers every rule language.

## Consequences

Authors write cases in JSON, not in any language's test framework, so a rule's
tests survive an SDK's packaging changes. The driver reuses the real adapter
path, so adapter round-trip bugs cannot hide behind a string literal.

Asserting the underlined substring rather than a raw offset sidesteps the
code-point/byte-offset trap in the Plugin Communication Protocol and doubles as a
fingerprint-stability check for [finding management](../requirements/finding-management.md)
baselines and suppressions. It cannot distinguish two findings that cover the
same substring at different offsets; a later version may add an optional
occurrence index if a real rule needs it.

The harness tests a rule in isolation. It does not prove the rule is wired into
policy selection, applicability, or adapter routing; the host-side
[`tests/plugins.rs`](../../omnicaliber-cli/tests/plugins.rs) integration layer remains the
backstop, as the Sonar `CheckVerifier` experience in the research warns. The
negative-case requirement is enforced at load, so a suite cannot silently
degrade into positive-only coverage.

No bless command is offered. If one is ever added it must write a reviewable
diff scoped to a single rule, per clippy's hard-won rule. Autofix assertion
(`.fixed` plus idempotency and validity) waits for edits to exist in the
protocol. (Those edits now exist:
[ADR 0019](0019-fix-application-and-validation.md) adds the protocol `fix` field
and the harness `fixed` case field.) Record/replay of model decisions is
[ADR 0013](0013-decision-record-replay.md);
until a worker can make a host-mediated decision, the cases here assert over pure
rules, which is what the protocol supports today
([ADR 0008](0008-worker-plugins.md)).

The committed contract lives in
[the rules requirements](../requirements/rules.md#rule-testing-harness-for-plugin-authors).
Implementation evidence: [`src/execution/harness.rs`](../../src/execution/harness.rs),
[`src/plugin_cli.rs`](../../omnicaliber-cli/src/plugin_cli.rs), [`tests/harness.rs`](../../tests/harness.rs),
and the suites in [`examples/plugins`](../../examples/plugins/README.md).
