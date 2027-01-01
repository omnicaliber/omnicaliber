---
name: omnicaliber-regression
description: Record a regression test for an existing check from a finding, false positive or missed violation. Probe cross-file policies for gaps, reduce the input, add a nearby passing case and check that the pair catches a plausible defect.
---

# Record a regression test for a finding

## Decide what should happen

Find the policy clause, accepted correction or existing test that settles the
case. Write down which detail makes the input legal or illegal.
Avoid copying the current output into expectations. A false
positive belongs in a clean case. A missed violation needs a finding.
If two readings disagree, save a sanitized reproducer with both readings.
Leave the expectation open and record what evidence would settle it.

Trace the affected path through configured linters, type checkers,
tests, hooks and CI. Confirm which rule or test owns the behavior and
whether it ran. Check for an existing pair before adding one. If another
framework owns the check, reduce the input in its harness, add any missing
cases there and challenge the pair as described below. Keep the original
workflow for interactions. Avoid a second checker. If ownership is unclear,
return the evidence and the question that would settle it.

The CLI and plugin steps below apply to OmniCaliber.
Use the project's pinned CLI and original working directory. Record the
version, revision, command, configuration, logical paths, qualified rule,
diagnostic, primary excerpt, related evidence and any errors or skips.
Omit credentials and private text even from logs. Inspect plugins and
configuration first. Use local deterministic checks only. If reproduction
requires a paid call or unavailable data, report that limit.

## Probe a cross-file policy

Start with the policy owner's evidence. Map each relationship and required
direction, including who may omit what. Choose edits that separate the policy
from plausible weaker checks. Spend the available cases across that map and
mark gaps. Record each prediction before the first run, including the primary
path and line or the reason for an exception or unknown. See the
[shared colors](examples.md#check-colors-by-name).

Run the unchanged inputs first. Restore that copy after each single edit,
including failed runs. Confirm the intended entries reached the comparison.
An eligible violation that passes a completed check is a miss. Record
selection gaps separately. Preserve incomplete runs and any valid findings
together. A clean exception needs evidence of permission.

For project tests, distinguish the checked path from a finding's primary
path. Use `findings` for a peer even if the lines coincide. For a file-set
worker, use `"clean_comparison": true` without a path for silence across
the comparison. A clean member needs evidence the worker examined that
path. A total alone cannot establish this. If the pinned harness lacks the
assertion, retain the full run and flag the gap.

## Find the trigger

Reproduce the original run in a disposable copy that includes relevant local
edits. Keep the original untouched. For example, if the original command
checks a guide, compare these runs with the same configuration and inputs.

```sh
omnicaliber --version
omnicaliber describe guide.md
omnicaliber check --rule-coverage guide.md
omnicaliber check --rule-coverage --rule omnicaliber/preferred-terms guide.md
```

Compare the evidence and coverage. Vary one factor per run. Try a path
outside an override, a different parser or field selection, one neighboring
file or one option. Restore each change before the next trial.

Each plugin suite case selects one rule. If a title is checked only when another
rule loads front matter, an isolated test loses the interaction. Keep the
full command, configuration, inputs and contrasting results together.
Explain what isolation lost. Check `omnicaliber --help` for the `test` command.
If listed, use `omnicaliber test SUITE` for this pair. If absent, keep
the original command and inputs with the project pin. Review all configured
rules first. Each single-file project case supplies a name, path and text. In its
`expect` array, use entries such as
`{"rule": "omnicaliber/no-em-dash", "lines": [2]}` for a title on line 2
and `"lines": []` for a clean title. List every one-based primary line.
For [isolated project fixtures](examples.md#keep-the-server-and-readme-together),
put all inputs in `files` and list the paths to evaluate in `check`.
When checking multiple paths, name the checked `path` in each expectation.
Preserve the clause in the case name and the configured paths in the inputs.
Write the expected evidence from the accepted review before running the pair.
A single-file case still reads other files from disk.
If the project test also loses the behavior,
retain the full reproducer and report the gap.

## Trace a model decision

Give the case a stable name such as `scanner/definition`. Carry that name
across edits with the sanitized files, revision, rule, path, target excerpt
and enough surrounding text to locate it uniquely. Record the policy clause,
expected outcome and supporting passages separately from the observed
result. Recompute byte ranges after each edit.

Before changing a prompt, find the first place the evidence diverges.

1. Compare the source with extracted prose and sentence boundaries.
2. Check that path settings, filters and suppressions selected the target.
3. Inspect the context for the deciding passage. Check whether an edit
   changed the request and whether the host reused an answer.
4. Match saved answers to the artifact and extracted range. Trace the
   score through the cutoff, aggregation, source mapping and baseline to
   the visible report. Keep successful answers alongside failures.

Pass this record to `omnicaliber-calibrate` to test a setting. If the rule
needs code changes, give the same record to its author. In the OmniCaliber
repository use `policy-to-rule`. Return the corrected case and its nearest
exception to the regression suite.

## Reduce the input

Define what must stay true. For a broken fragment, the destination must
exist and lack the named anchor. Deleting it changes `missing-fragment` to
`missing` even if the same link stays underlined. Reject that reduction.

Remove groups of unrelated files, then sections, syntax nodes and finally
tokens. Rerun after each change. Keep a deletion only if the same rule
makes the same mistake for the same reason. Offsets can move. For a miss,
verify that the rule still checked the offending input. Restore a rejected
group and try smaller parts. A parse error, skip, incomplete check or
unrelated finding cannot stand in for the original result. Stop when a
reader can see the distinction.

## Add the pair to a plugin suite

Follow the nearest suite's naming and layout. See the
[worked examples](examples.md) for complete commands and cases.

- Reuse its configuration. Resolve `config` and `fixture` from the suite
  directory and `path` from the configuration directory. Supply `text` or
  `fixture` with the path that selects the intended policy.
- For a file-set rule, use `files` to supply all members. Name the primary
  `path` in each expectation. Workers that open files directly still see
  disk. List any checkout files, SDKs or other dependencies the test needs.
- Change the smallest meaningful detail for the near miss. Assert every
  expected `finding` by qualified rule and include a stable `code` when
  available. Choose exactly one location. For a span, use a distinctive
  `substring` from the primary evidence. The harness checks containment,
  so remove duplicate occurrences when possible. For a finding about the
  file itself, use `"whole_file": true`.
- Keep annotations outside the input because the rule might read them
  as prose. Use `"expect": []` for silence.
  Check that the intended member participated, especially in a set.
- Replace private names and values with synthetic ones. Repeat both runs
  on the sanitized inputs and run the whole affected suite
  with `omnicaliber plugin test-suite SUITE`, substituting its path.

## Challenge the pair

In a separate copy, replay a known faulty revision or change one plausible
rule condition or configuration option. Keep the tests fixed. Inspect the
failure for the predicted difference, then rerun with the correct behavior.
A broken worker proves nothing. Editing only a fixture probes the boundary
without testing a defective implementation.

Restore the copy after each trial. If a defect survives, look for a legal
input where the two checks disagree. Record that witness or explain why
they agree throughout the eligible scope. Leave equivalence open if you
cannot tell. Report expected and observed evidence by case and path.

Bring back only the reviewed tests and required fixtures. Preserve user
edits. Report the command and results, including any failures that expose
a known bug, checks you couldn't run and defects that survived or went
untested. Keep the policy expectation even when the suite stays red.

## Calibrate only on request

Stop after authoring and offline checks unless the maintainer authorizes
model calls and a spending limit. For model policies, use `test --list` to
check structure offline. It cannot confirm the labels or coverage.

Use saved trials first. Follow `omnicaliber-calibrate` for paired
comparisons and a shared budget. In its directory, run
`python3 scripts/compare.py diff --help`. Carry the stable case and target
into `plan.json`, map each revision to its suite case and preserve the
original round count. Inspect the changed pairs before reducing a fixture. For a single candidate, set
`score_threshold` on its expectation to the rule's actual cutoff.
Keep disputed cases out of scoring and list them with their evidence.
