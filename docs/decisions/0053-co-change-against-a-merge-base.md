---
status: accepted
date: 2026-12-10
visibility: public
---

# 0053: Compare sync blocks with a merge-base through the host

## Context

internal/487
adds a block form to `omnicaliber-sync`. Begin and end comments mark lines that
must change together with a target file or a labeled region. Unlike a value
link, a block has no literal to compare, so the only deterministic check is
co-change: did the block change while its target didn't?

Co-change needs a second revision. The source stage from
[ADR 0052](0052-linked-source-stage.md) reads only the current files, and the
browser playground, the language server, and the MCP server have no repository
history. Comparable tools read a unified diff: ifttt-lint parses patch text and
broke on mode-only changes and on deleted lines starting with `--`
([ifttt-lint#37](https://github.com/simonepri/ifttt-lint/issues/37)). Several
also leave the base to the caller's diff command, so a squash, a rebase, or a
branch behind its target compares the wrong lines.

## Options

**Parse a diff.** The caller pipes `git diff` into the tool, and the rule maps
hunks to blocks. It needs no new host interface, but it inherits every patch
parsing edge case and can't see the target's labeled region at the base.

**Compare trees through the host.** The host resolves a base commit and serves
each file's contents at that commit, following renames. The rule finds blocks and
labels in both revisions with the same parser and compares their text.

**Infer co-change from history.** Mine commits for files that change together.
That suits discovery, not enforcement of links that authors declare.

## Decision

Compare trees through the host.

- The `LinkedFiles` interface gains three optional methods: the base revision,
  a file's contents at the base (following a rename), and the files deleted since
  the base. Hosts without history keep the defaults, which supply no base.
- `omnicaliber check --base <ref>` resolves the base as the merge-base of `HEAD`
  and `<ref>`. The current side is the work tree. Renames come from
  `git diff -M` between the base and the work tree. Base files are read with
  `git cat-file`.
- The rule pairs a block with the block at the base that links the same resolved
  target, in source order, and compares the lines between the begin and end
  comments. Directive lines never count, so a directive-only edit doesn't fire.
  A block or label that didn't exist at the base is new and doesn't fire.
- A pair that can't be established is incomplete, never a pass: an unresolvable
  base, a different number of blocks linking one target, or a new file where a
  file deleted since the base held the same block or label.
- Without a base, co-change doesn't run. The stage records that deliberate
  omission as an input, apart from failures, so a local run stays clean and
  remains distinguishable from a completed check.

## Consequences

Co-change runs only in `check`, where a Git checkout and a caller-chosen base
exist. The language server, the MCP server, and the playground run existence and
value checks only. CI must fetch enough history for the merge-base. The
[CLI specification](../requirements/cli.md#co-change-base) lists the base for
squash, rebase, merge-commit, and merge-queue workflows.

Git's rename detection sets how far a rename is followed. A file renamed and
rewritten beyond its similarity threshold appears as a deletion and an addition,
and the deleted-file check reports that ambiguity instead of treating the block
as new. That check reads up to 64 deleted files that a first-party provider
reads. When more were deleted, co-change is incomplete.

The base commit and every base file that the rule read are recorded as the
rule's inputs. A different base changes the artifact's inputs, with the
baseline effect already described for linked files.

The [rules specification](../requirements/rules.md#co-change) describes pairing
and outcomes. Evidence: [rule](../../rules-engineering/src/evaluation/sync.rs),
[host reader](../../src/execution/run/linked_files.rs), and
[CLI tests](../../omnicaliber-cli/tests/sync.rs).
