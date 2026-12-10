---
status: accepted
date: 2026-12-02
visibility: public
---

# 0032: Emit machine-readable findings as built-in JSON and SARIF reporters

## Context

The BRIEF names SARIF as the hinge for the "integrated into existing workflows:
CI, PR-review" tablestake, and the engine already leans toward it: `Severity` is
SARIF-aligned with a `sarif_level()` mapping, and finding management mirrors
SARIF's `kind`/`level` split. But until now the only reporter was text, so the
tablestake was unmet out of the box. The output document is a durable public
contract, as painful to change later as the Plugin Communication Protocol
([ADR 0015](0015-protocol-version-negotiation.md)), so the surface needs a
recorded decision, not an ad-hoc flag. The comparables and their mistakes are
surveyed in
the machine-readable output research.

Three forces shape the choice. SARIF and a plain JSON are what every CI consumer
and the project's own agent surface need. A reporter *plugin* slot already exists
(internal/80) for bespoke formats. And `--format` is already taken: it selects the
*input* format, so the output selector cannot reuse that name.

## Options

- **Ship SARIF/JSON only through the internal/80 reporter-plugin slot.** Keeps the core
  small, but puts a tablestake behind an install step, and (unlike ESLint, which
  could delegate SARIF to a Microsoft-maintained package) speaking SARIF is this
  project's own job.
- **Ship SARIF and JSON as built-in reporters, reserving the plugin slot for
  bespoke formats.** More core surface to version, but the CI/PR-review formats
  work with no extra install, which is the point of the tablestake.
- **Reuse `--format` for output too.** Rejected: `--format` selects input format,
  and overloading it is exactly the collision Ruff had to undo by renaming
  `--format` to `--output-format`.

## Decision

Add built-in `text`/`json`/`sarif` reporters selected by `--output-format`
(default `text`), on the built-in runner. The plugin `reporters` slot stays the
home for bespoke formats. Format selection is a pure view: it changes neither
which rules run, the baseline, nor the exit code, so the CLI exit-code table
holds under every format. Text streams per file; `json` and `sarif` buffer the
run's findings and emit one document at the end (a clean run emits a valid, empty
document).

The mappings are fixed now, because they are the contract:

- Severity → `result.level` via the existing `sarif_level()`
  (`error`/`warning`/`note`).
- A reported finding is SARIF `kind: "fail"`. Dispositions that map to other
  kinds are not emitted yet; the first emitter emits only `fail`.
- Confidence → `result.rank` (0–100) plus a `properties.confidence` bag, because
  SARIF has no confidence field and the raw probability is not calibrated.
- The baseline's version-2 fingerprint is exported as a hex digest
  (`fingerprint_digest`) and carried in SARIF `partialFingerprints`, so GitHub
  alert tracking matches baseline matching.
- Rule IDs are deduplicated into `tool.driver.rules[]` and referenced by
  `ruleIndex`. Each entry carries the `id` only for now; richer rule metadata
  (`name`, descriptions, `helpUri`) is deferred until the per-rule docs /
  `--explain` surface exists to source it.
- A location's `uri` mirrors the input path argument (callers pass repo-relative
  paths for GitHub upload). A source `region` carries exact byte offsets and
  `startLine`; the column is omitted, because a finding's column is a UTF-8 byte
  column while SARIF columns are character-based, so a byte column would
  mislocate any finding after a multi-byte character.
- Findings are emitted in a deterministic order (path, then source position, then
  rule), because workers complete out of input order and the document is a stable
  contract.

The OmniCaliber JSON document carries its own integer `version` (currently
`1`), treated as a versioned public surface: a field rename or type change is
breaking and bumps it. SARIF's own version is fixed at `"2.1.0"`.

## Consequences

- `--output-format` is a public CLI surface and the JSON `version 1` shape is a
  public contract; both are governed like the protocol and rule-API contracts.
- Watch mode streams per-cycle text, so `json`/`sarif` are rejected there with
  exit code 2 rather than emitting a document per cycle.
- Non-text artifacts (image OCR, visual, structured) emit through the same sink;
  a whole-image visual finding carries no region, byte span, or fingerprint.
  SARIF's file-and-region location model for these artifacts is an open question
  tracked in the research note's follow-up table.
- The MCP surface's SARIF deferral (`mcp.md`) is unchanged: this ADR governs the
  CLI output contract only, and the MCP `lint` tool keeps its own structured
  result until it adopts SARIF separately.
- Affected specs: [CLI](../requirements/cli.md#machine-readable-output) and
  [finding management](../requirements/finding-management.md). Implementation:
  [`src/output_format.rs`](../../omnicaliber-cli/src/output_format.rs),
  [`fingerprint_digest`](../../src/finding_management/baseline.rs), and the
  acceptance cases in [`tests/cli.rs`](../../omnicaliber-cli/tests/cli.rs).

## Numbering correction

This record originally landed as 0018, after the ordering-rules record with
the same number. On 2026-12-04 it was renumbered to 0032 to resolve that
collision. The accepted date and decision are unchanged.
