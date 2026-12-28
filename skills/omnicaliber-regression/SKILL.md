---
name: omnicaliber-regression
description: Record a regression test for an existing check from a finding, false positive or missed violation. Reduce the input, add a nearby passing case and check that the pair catches a plausible defect.
---

# Record a regression test for a finding

## Decide what should happen

Find the policy clause, accepted correction or existing test that settles the
case. Write down which detail makes the input legal or illegal.
Avoid copying the current output into expectations. A false
positive belongs in a clean case. A missed violation needs a finding.
If two readings disagree, save a sanitized reproducer and ask which outcome
the maintainer intends. Leave the expectation open.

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
rules first. Each project case supplies a name, path and text. In its
`expect` array, use entries such as
`{"rule": "omnicaliber/no-em-dash", "lines": [2]}` for a title on line 2
and `"lines": []` for a clean title. List every one-based primary line.
For comparisons, check whether `test --help` lists `--fresh-trials`.
That version also accepts [isolated project fixtures](examples.md#keep-the-server-and-readme-together).
Keep the primary `path` and move its text into `files` with each peer.
Preserve the clause in the case name and the configured paths in the inputs.
Write the expected evidence from the accepted review before running the pair.
A single-file case still reads other files from disk.
If the project test also loses the behavior,
retain the full reproducer and report the gap.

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

Bring back only the reviewed tests and required fixtures. Preserve user
edits. Report the command and results, including any failures that expose
a known bug, checks you couldn't run and defects that survived or went
untested. Keep the policy expectation even when the suite stays red.

## Calibrate only on request

Stop after authoring and offline checks unless the maintainer authorizes
model calls and a spending limit. For model policies, use `test --list` to
check structure offline. It cannot confirm the labels or coverage.

For an approved experiment, inspect every enabled rule and the provider,
verify prices and set `budget_usd` within the allowance. A separate command
starts a new budget. Prefer one run over the labeled suite. For example,
`omnicaliber test glossary.json --budget prices.json --fresh-trials 3`.
Use one candidate per case. Set `score_threshold` on its expectation to
the rule's actual cutoff. Compare false alarms and misses against judged
samples, and report skips, failures, abstentions and spend alongside them.
A cached repeat supplies no new evidence of consistency. Leave disputed
labels out of calibration until the maintainer decides.
