---
status: accepted
date: 2026-12-02
visibility: public
---

# 0019: Fix application and validation contract

## Context

Rules can describe how to fix a finding, but nothing applies one. The
autofix survey reduces every
mature tool to the same contract: a fix carries a machine-readable safety label,
the safe tier applies by default and the risky tier only on opt-in, edits are
non-overlapping span replacements applied without corrupting one another, and the
evidence that a fix is good is *re-running the analysis*, never the edit itself.
The [ubiquitous language](../../UBIQUITOUS_LANGUAGE.md) already names the pieces
(`Fix`, `Edit`, `Fix safety`, `Fix validation`, `Remediation`), and
[ADR 0012](0012-rule-testing-harness.md) deferred `.fixed` autofix fixtures until
"edits exist in the protocol."

This needs a durable record because it fixes three cross-component contracts at
once: the Plugin Communication Protocol gains a field every rule author and host must
agree on ([ADR 0009](0009-worker-protocol-schema.md),
[ADR 0015](0015-protocol-version-negotiation.md)), the engine gains an
apply-and-revalidate loop over immutable snapshots
([ADR 0002](0002-source-snapshots.md)), and the harness gains a fixed-output
assertion. Getting the safety model or the edit model wrong is expensive to
reverse once rules depend on it; the renames and default reversals Ruff, RuboCop,
and ESLint lived through (surveyed in the note) are the cautionary tale.

## Options

**Safety tiers.** A two-value `safe`/`unsafe` split (RuboCop) is the minimum, but
prose and style-dependent fixes are neither safe nor unsafe-but-applicable: they
must never be auto-applied, only suggested. Ruff's three-value applicability
(`safe`/`unsafe`/`display-only`) and ESLint's fix-versus-suggestion line both
carve out that third class. Two tiers would force style fixes to masquerade as
unsafe, which `--unsafe-fixes` would then wrongly apply.

**Where fixes apply first.** Fix-declaring rules live on the worker surface
(the built-in rules declare none yet), so the engine can land either on the
worker/`plugins` surface where fixes actually exist, or on the built-in `check`
command where it would be inert today. Landing where fixes exist exercises the
whole path end to end.

**Validation oracle.** Trust the edit; diff the before/after AST; or re-run the
rules. The survey is unanimous that only re-analysis catches plausible-but-wrong
fixes, and for a linter the originating rule is a cheap oracle already in hand.

## Decision

**Three safety tiers.** A `Fix` carries `safety` ∈ {`safe`, `unsafe`, `display`}
and an ordered list of `Edit`s, each a replacement over a half-open UTF-8 source
byte span. `safe` applies by default, `unsafe` only under an explicit flag, and
`display` is shown but never auto-applied. Safety is orthogonal to severity and
confidence. The `fix` field on a finding is **optional and additive**, so a rule
that only diagnoses is unchanged and a host that predates the field still parses
the finding. The field is a compatible extension to Plugin Communication Protocol
version 1.

**Edits address source bytes.** Edit offsets are original-source bytes, never
decoded or normalized prose indices. A worker emits edits in the analyzed
representation's coordinates; the host remaps each to a single contiguous source
span before trusting it, and drops the fix (keeping the finding) when an edit
cannot be mapped. A fix is atomic: its own edits must not overlap.

**Apply end-to-start, iterate to a fixed point.** One pass gates fixes to the
requested tier, accepts non-overlapping fixes in source order (lowest offset wins
a conflict, as textlint keeps the nearest), defers the rest, and applies the
accepted edits highest-offset-first so no splice invalidates a not-yet-applied
offset. Applying produces a new snapshot; the engine re-checks it, and the
surviving findings are the validation result: a fix that fails to clear its
finding leaves it reported, and one that introduces a finding surfaces it. The
loop caps at ten passes and stops on a repeated snapshot (ESLint's circular-fix
guard), so conflicting rules cannot loop forever.

**The engine lands on the worker surface.** `omnicaliber plugins --fix` applies
the safe tier in place and rewrites changed files; `--unsafe-fixes` adds the
unsafe tier; `--fix-dry-run` prints a diff and writes nothing. The harness gains
an optional `fixed` case field (ADR 0012): it applies a rule's fixes to a fixed
point and asserts the output equals the expected text, converged, and left no
finding.

## Consequences

A fixed finding does not fail the run: once a fix clears it, it is gone from the
surviving set, so a `--fix` run that resolves every finding exits 0, honoring
[finding-management](../requirements/finding-management.md)'s "fixed findings
shall not fail the run." Writing in place assumes a clean VCS tree so each change
is a reviewable diff; `--fix-dry-run` is the preview for a first run.

Two principles bind autofix to finding management but are only partly realized
here, because the engine lands on the worker surface, which carries neither
baselines nor suppressions: a suppressed finding must never be auto-fixed
(suppression filtering precedes fix selection), and applying a fix changes a
finding's evidence so it no longer matches its baseline fingerprint, which is
correct,
since it is gone, not accepted. They take force when `--fix` reaches the
baseline-bearing `check` command; that extension, built-in rules that declare
fixes, an MCP `fix` capability ([mcp.md](../requirements/mcp.md)), and
model-*generated* fixes gated on the paid path are tracked as follow-ups, not
this record.

The `fix` field is now a rule-author compatibility surface: its shape cannot
change without a protocol revision, which is the point of fixing it in the
versioned schema now rather than after rules depend on it.

Committed contract:
[rules requirements](../requirements/rules.md#applying-fixes-adr-0019) and
[finding management](../requirements/finding-management.md). Implementation
evidence: [`src/execution/fix.rs`](../../src/execution/fix.rs),
[`src/execution/plugins.rs`](../../src/execution/plugins.rs),
[`src/plugin_cli.rs`](../../omnicaliber-cli/src/plugin_cli.rs),
[`src/execution/harness.rs`](../../src/execution/harness.rs), the
[protocol schema](../../schemas/worker-protocol/main.tsp), and the
[`phrases-fix` suite](../../examples/plugins/phrases-fix.cases.json).

## Update: the `check`-surface extension landed (internal/147)

The decision above lands fixes on the worker surface and lists the
baseline-bearing `check` command as a follow-up. That follow-up has since landed:
`--fix`/`--unsafe-fixes`/`--fix-dry-run` now work on the built-in `check`
command, and the two bound-but-unrealized principles it named are now in force:
a suppressed finding is never auto-fixed (suppression filtering already runs
inside rule evaluation, before fix selection) and a fixed finding's changed
evidence no longer matches its stale baseline entry. This note records that the
extension shipped; it does not change the decision. The surviving-findings
re-check is the same validation oracle, and model-generated fixes on the paid
path remain a separate follow-up. Evidence:
[`src/main.rs`](../../omnicaliber-cli/src/main.rs) (`run_fix`, `FileContext::fix_file`) and the
`fix_*` [CLI tests](../../omnicaliber-cli/tests/cli.rs); the promoted contract is
[finding management](../requirements/finding-management.md#autofix-interaction).
