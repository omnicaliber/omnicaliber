---
status: accepted
date: 2026-12-10
visibility: public
---

# 0052: Check discovered cross-file links in a source stage

## Context

internal/487
adds `omnicaliber-sync` directives. A comment directly above a constant names a
declaration in another file, often in another language, and the
`omnicaliber/sync` rule reports when the two values differ:

```rust
// omnicaliber-sync: /web/src/limits.ts#MAX_UPLOAD_BYTES
pub const MAX_UPLOAD_BYTES: u64 = 10_000_000;
```

Three existing contracts don't fit this rule.

- `omnicaliber check` picks one reader per file. A `.rs`, `.ts`, `.py`, or
  `.toml` file has no reader of its own, so the CLI reads it as Markdown. JSON and
  YAML are read as structured records. None of those readers sees code comments,
  and each parses suppression comments in its own syntax.
- Worker inputs bind auxiliary files to roles fixed in policy
  ([ADR 0034](0034-named-worker-inputs.md),
  [ADR 0036](0036-multi-artifact-worker-sources.md)). [ADR 0042](0042-managed-relationship-inputs.md)
  says workers can't request arbitrary paths. A sync target is named in the
  checked file's text, so policy can't list it in advance without repeating
  every directive.
- Project relationships ([ADR 0050](0050-host-assembled-project-relationships.md))
  come from a declared Markdown inventory. They're an asynchronous service, so
  the language server drops rules that use them.

[ADR 0051](0051-shared-source-code-extraction.md) and the
`omnicaliber/declarations@1` capability already give the engine each file's
comments, declarations, and typed literal values for Rust, JavaScript,
TypeScript, TSX, Python, JSON, YAML, and TOML.

## Options

**Route code files through the per-format readers first.** Add a source-code
reader so `check` stops reading code as Markdown, then run sync inside it. That
work is the open Draft in the rules specification. It changes what every
existing rule sees in code files. JSON and YAML would still need a second path,
because their structured reader drops comments.

**A worker rule over declared sources.** A plugin reads `declarations@1` for the
checked file and for targets bound in policy. Every directive would also need a
policy entry, and the worker still couldn't follow a path it found in a comment.

**A project-scope stage.** ADR 0050 rejected this. It would change per-file
execution, reruns, and baselines.

**A source stage with host-resolved targets.** The host runs linked-source rules
on a file's own comments and declarations, apart from the format reader. It reads
the targets that the rule names through a bounded reader, and merges the results
into the file's report.

## Decision

Use a source stage with host-resolved targets.

- A rule with the `linked-source` analysis runs through the `LinkedSource`
  executor stage. The host gives it the checked file's root-relative path,
  source, declarations, and comments, the file's suppressions, and a target
  reader. The stage is synchronous and needs no model, so `check`, the MCP server,
  and the language server all run it.
- The stage runs for each checked file that has a first-party declarations
  provider, whichever reader handles the file's other rules. The host merges its
  results into the same artifact report. Files without a provider are outside
  the stage's scope.
- Suppressions come from the file's own comments, parsed by its language:
  `//` and block comments in code and `#` lines in YAML and TOML. An
  `omnicaliber-disable-next-line omnicaliber/sync` comment above a directive
  suppresses only that directive.
- The rule parses directives and resolves paths. A target starting with `/` is
  relative to the checkout root; other targets are relative to the checked file.
  A path that leaves the root is a finding.
- The host owns reading. The checkout root is the Git work tree that contains
  the working directory for `check`, or the workspace root for the MCP server
  and the language server. Outside Git, the root is that directory itself. The
  reader:
  - reads a target only if its resolved path, after symlinks, stays inside the
    root;
  - reads at most 32 distinct target files for one checked file, each at most
    4 MiB;
  - reads each target once per run, extracts its declarations with the same
    first-party providers, and records its content digest;
  - reports a missing file, an unreadable file, an extension with no provider,
    and the limit as distinct outcomes. A worker adapter's declarations aren't
    used for targets yet.
- A finding cites the directive in the checked file, its own value, and the
  target declaration as a cross-artifact location carrying the target's digest.
- Findings and outcomes always reflect the targets' current contents. `check`
  and `watch` read targets on every run; nothing reuses a previous sync result.
  The language server reads targets from open editor buffers before disk. It
  declares inter-file dependencies and, when the client supports it, asks the
  client to re-pull every open document's diagnostics after any buffer changes,
  so a file is re-checked when its target changes.

This extends the fixed-role inputs of ADRs 0034, 0036, and 0042 only for
built-in rules in this stage. Worker rules still receive only the sources that
policy binds.

## Comparable tools

Each tool below runs as a separate pass over every file's own text. That
precedent is why sync runs beside the format readers instead of inside them.

| Tool                                                                                                                                                                                                                            | We follow                                                                                                                         | We reject, and why                                                                                                                                                                                                                                                                                                                                                                                               |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [simonepri/ifttt-lint](https://github.com/simonepri/ifttt-lint)                                                                                                                                                                 | A structural pass that reports missing targets and labels on every run, with or without a diff. Deleted targets are broken links. | Finding comments with a table keyed by file extension. In [ifttt-lint#58](https://github.com/simonepri/ifttt-lint/issues/58), `/api/*` in a Caddyfile opened a block comment and hid later directives. We use the language grammars. It also parses patch text, which [ifttt-lint#37](https://github.com/simonepri/ifttt-lint/issues/37) showed fails on mode-only changes and deleted lines starting with `--`. |
| [slnc/ifchange](https://github.com/slnc/ifchange)                                                                                                                                                                               | `path#label` targets, labeled regions, and guards that fire only on later changes.                                                | Reading a unified diff from stdin. Co-change will compare two tree snapshots at an explicit base.                                                                                                                                                                                                                                                                                                                |
| [Fuchsia presubmit](https://fuchsia.dev/fuchsia-src/development/source_code/presubmit_checks)                                                                                                                                   | `/` for the checkout root, directives inside HTML comments in Markdown, and malformed directives as errors.                       | Nothing in the structural pass. Its warning that one-way directives let files drift is why the docs recommend annotating both sides of a block.                                                                                                                                                                                                                                                                  |
| [Chromium IfThisThenThat](https://www.chromium.org/chromium-os/developer-library/guides/development/keep-files-in-sync/)                                                                                                        | Its advice to prefer tests or a single source of truth. The rule docs point to code generation.                                   | `LINT.IfChange` syntax, because the `omnicaliber-sync` prefix matches the existing suppression comments and never matches prose. Also `NO_IFTTT=` in a commit message, which bypasses every link in the change; suppressions here cover one directive.                                                                                                                                                           |
| [Trunk](https://github.com/trunk-io/toolbox), [Mergeable `dependent`](https://github.com/mergeability/mergeable)                                                                                                                | Nothing.                                                                                                                          | File-level coupling without labels. In [ebrevdo#39](https://github.com/ebrevdo/ifttt-lint/issues/39), editing one block failed every other block in the file.                                                                                                                                                                                                                                                    |
| [Locheck](https://asana.com/inside-asana/locheck-open-source), [li18nt](https://www.npmjs.com/package/li18nt), [Theme Check](https://shopify.dev/docs/storefronts/themes/tools/theme-check/checks/matching-schema-translations) | Comparing values across files.                                                                                                    | Supporting one file format. Sync compares typed values across languages.                                                                                                                                                                                                                                                                                                                                         |
| [Renovate regex managers](https://docs.renovatebot.com/modules/manager/regex/)                                                                                                                                                  | A comment that a tool reads and acts on.                                                                                          | Nothing; it updates versions and checks no pairs.                                                                                                                                                                                                                                                                                                                                                                |
| [CodeScene change coupling](https://docs.enterprise.codescene.io/versions/4.3.0/guides/technical/change-coupling.html)                                                                                                          | Nothing.                                                                                                                          | Inferring coupling from history. Sync enforces links that authors declare.                                                                                                                                                                                                                                                                                                                                       |

None of these tools compares values. Even the
[ifctc](https://github.com/71/ifctc) README example, a `MIN_VERSION` string
duplicated in Python and Rust, is enforced only by co-change. The value check
needs no diff, so it also runs in the editor.

## Consequences

`check` now runs one rule on code and TOML files with their real comment
syntax, while other rules still read those files as Markdown. The open Draft to
route code files through comment extraction is unchanged. Directory and glob
inputs still expand only to document formats, so code files must be named
explicitly. Expanding them for linked-source rules alone is a follow-up.

A rule in this stage can read up to 32 other files for each checked file, so a
run reads more than the files it was given. Every read stays inside the checkout,
and the report records each target's digest as an input.

A target needs a first-party declarations provider. Extensions that only a worker
adapter supports produce an explicit unsupported outcome. Letting the target
reader call adapters is a follow-up.

The browser playground doesn't run the stage yet. Its multi-file examples are
the next change in the stack.

The [rules specification](../requirements/rules.md#synced-values) describes the
directive and its outcomes, the
[CLI specification](../requirements/cli.md#linked-source-files)
describes the target reader, and the
[language server specification](../requirements/lsp.md) describes re-checking.

## Update: the browser playground runs the stage (internal/487)

The browser engine now runs the source stage. The playground passes the other
loaded files to the engine by name, and those files are the checkout. A
target that isn't loaded is an evaluation error, never `missing-file`. The
same core reader turns each file's text into declarations, and the same
32-file limit applies. Each file keeps the playground's 256 KiB limit. The
[browser playground specification](../requirements/bindings.md#browser-playground)
describes the examples.

## Update: directory inputs include code and TOML (internal/664)

Directory and glob inputs now select code and TOML files, and hidden files such
as GitHub workflows, so `omnicaliber .` checks their directives. Every enabled
rule runs on them, not only linked-source rules as the follow-up above proposed.
A file then gets the same findings whether it is named or discovered. The
[CLI specification](../requirements/cli.md#file-selection-in-comparable-linters)
compares this with other linters.

## Update: `lint_file` runs the stage (internal/700)

Core's `lint_file` now runs the source stage and combines its results with the
file's other results. The decision above gave that work to the host, and each
host did it separately. The unused-suppression check then never learned which
directives the stage had used, so it reported some that were in use
(internal/697).

The stage is still separate from the format readers, and the host still owns the
checkout root, editor buffers, the Git base, and reading. It passes `lint_file`
the checked file's path and a reader. The browser engine doesn't call
`lint_file`, so it calls the stage through a core function that also returns the
remaining rules. The
[finding management specification](../requirements/finding-management.md#directives-and-linked-source-rules)
compares this order with other linters.
