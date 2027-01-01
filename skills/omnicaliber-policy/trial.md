# Trial and rollout

Review [the rule map](example/rules.md) and worker before execution. Copy
[example](example/guide.md)'s directory to an empty workspace. Run the commands
there with the matching OmniCaliber CLI and Python 3.10 or later on a Unix shell.
The worker uses only the standard library. These commands overwrite trial files.

## Reproduce the correction

```sh
python3 test_policy.py
mkdir billing support warehouse
echo 'Close the ticket.' >billing/a.md
echo 'Open a ticket.' >support/a.md
echo 'Café BIN-123-7.' >warehouse/a.md
omnicaliber describe billing/a.md support/a.md
omnicaliber check --output-format json billing support warehouse >report.json
```

The final command exits 1. I reviewed both errors. Billing flagged `ticket`
at column 11. Warehouse flagged `BIN-123-7` at column 7. Support passed.
The run had zero failures and zero unchecked files. The tests
also check that `ticketing` passes and that the accented character before
the bin label does not shift the reported byte span.

```sh
echo 'Close the invoice.' >billing/a.md
echo 'Café BIN-123-6.' >warehouse/a.md
omnicaliber check billing support warehouse
```

The corrected files passed (exit 0). For this small corpus, fix both before
enabling the error gate. The owner must confirm the context boundaries and
the physical label.

## Decide from the project trial

Run the same configuration without a baseline on the intended paths. Compare
the expected inventory with reported artifacts, completed rules, skipped
content and failures. Record raw counts, reviewed sample size, confirmed
violations, false positives, failures and unchecked inputs separately.
Sample each path and cause, including clean files for misses. Narrow noisy
rules and add regression cases before repeating the trial.

| Evidence       | Decision                                                         | Example                                                                                                                 |
| -------------- | ---------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------- |
| Zero confirmed | Verify completion and rerun the failing fixture before blocking. | All labels pass and the deliberately wrong digit still fails. Enable the error gate.                                    |
| A few          | Fix affordable cases now. Record true exceptions narrowly.       | Correct the two examples above. Keep Support outside the billing override.                                              |
| Many           | Check scope first. Review existing debt before accepting it.     | A template copied old wording into hundreds of pages. Fix the template and gate new errors while owners repair batches. |

Severity and confidence can outweigh volume. Stop for a single confirmed
dangerous instruction. Keep uncertain style judgments advisory even when
cheap to edit. Warnings alone exit 0, new errors exit 1 and input or
configuration errors exit 2. Investigate incomplete runs before rollout.

For a required verbatim quotation, if the project permits suppression, put
this comment immediately above the quoted Markdown line.

```markdown
<!-- omnicaliber-disable-next-line omnicaliber/preferred-terms: Preserve the signed invoice text. -->
Close the ticket.
```

## Check a baseline with an equal-count swap

Use this ratchet for existing debt. Prefer a narrow inline suppression with
a reason for an intentional exception when policy permits it. If a reviewer
must authorize the exception, request a separate decision. See the
[JSON approval workflow](../../scripts/approvals/README.md) for a Git example. Keep review notes
outside images, videos and posts where comments would reach readers.
Identify the artifact, rule, exact evidence and expiry. For a templated
link, ask which destination the route tests cover. A baseline entry alone
cannot answer that question.

Use disposable copies for this exercise. In a project, run the gate from the
same root on the same scope in CI. Review every unsuppressed finding first.
A write accepts all of them, including unrelated rules and warnings. Avoid
baselines for incomplete runs, unstable evidence or violations that must all
block. Baseline files can contain source text. Review disclosure before sharing.

```sh
echo 'Close the ticket.' >billing/a.md
omnicaliber check --write-baseline old.json billing support
omnicaliber check --baseline old.json billing support
echo 'Close the invoice. Archive the ticket.' >billing/a.md
omnicaliber check --baseline old.json billing support
```

The first gate passed. The second exited 1 for the new wording, even though
one violation remained. Inspect a candidate without replacing the accepted file.

```sh
omnicaliber check --write-baseline swap.json billing support
omnicaliber baseline-diff old.json swap.json
```

I saw one addition and one removal. Reject that candidate. Changed context
can also prevent a match. Review the source for each removal and confirm
the file still ran.

```sh
echo 'Close the invoice.' >billing/a.md
omnicaliber check --baseline old.json billing support
omnicaliber check --write-baseline next.json billing support
omnicaliber baseline-diff old.json next.json
```

The gate passed. The diff showed zero additions and one removal. After
review, replace the tracked baseline with the candidate and rerun the gate.
Leave any independent approval record untouched. Compare its revision before
and after refresh. Verify in a disposable copy that withdrawing an exception
still blocks a rule that requires review, even with the new baseline.
Repeat for each batch. When no debt remains, remove the baseline and run
the ordinary check.
