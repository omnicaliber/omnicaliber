---
visibility: public
---

# Explicit finding approvals

A baseline records debt. A reviewer can separately accept a specific finding
for a reason. Record who made the decision and what supports it.
Keep the original check, including
its gate, alongside the [approval gate](../../scripts/approvals/README.md).
The gate shall consume a fresh [saved run](cli.md#saved-run-comparison)
and apply these rules after evaluation.

| Evidence                            | Default                                                                             | Rule named by `--require`                  |
| ----------------------------------- | ----------------------------------------------------------------------------------- | ------------------------------------------ |
| New blocking finding                | Fail                                                                                | Fail                                       |
| Advisory or low confidence alone    | Pass                                                                                | Fail                                       |
| Baseline only                       | Pass as grandfathered                                                               | Fail                                       |
| Active approval only                | Pass as approved                                                                    | Pass                                       |
| Both                                | Pass and report both                                                                | Pass and report both                       |
| Expired or revoked                  | Apply ordinary baseline and severity policy                                         | Fail for a present finding                 |
| Inline directive                    | The engine applies suppression policy. Leave decisions on this artifact unassessed. | Error because the census may omit findings |
| Active approval with proven absence | Fail until reviewed                                                                 | Fail until reviewed                        |

The strict column applies to every named input. Missing coverage or an invalid
source takes precedence over either column. Exit 2 for errors, 1 for a policy
failure and 0 otherwise. A focused check makes no claim about omitted files.

## Authority and history

Prefer a narrow inline directive with a reason where publication and policy
allow it. Use separate review when authors cannot annotate the artifact or
cannot grant themselves exceptions. Follow ORT's separation of scanning and
resolution. Reject approval metadata in a baseline. A refresh replaces the
census, a baseline diff compares debt and a reviewer can revoke a decision
between scans. They need independent write permissions and retention.
Share the engine's scope, lookup and diagnostic evidence. Leave baseline
correspondence to the engine.

The host shall select the CLI, check configuration, project root, scope,
decision source, required rules and trusted clock. Keep these inputs under
review. Use a distinct scope for each repository and policy revision, including
changes to external dependencies the check cannot observe. An edited actor
field proves no identity. Require a protected review history or independently
authorized snapshot before trusting it. Archive the decision bytes, check
report and authenticated review together. Neither a file digest nor Git
authorship alone establishes permission.

Use the [version 1 record](../../scripts/approvals/README.md#record-a-review).
Validate the whole snapshot before applying any record. Reject unknown fields,
duplicate keys or IDs, overlapping active grants for a subject, empty claims,
wrong scope and invalid times. Compare integer Unix seconds at evaluation.
Expiry is exclusive. A revocation takes effect at its recorded time. Reject
future events. Retain inactive grants and issue a new ID for a new review.
Report status separately from usage. The host must protect the
file history and prevent rollback to an older grant.

## Matching and absence

Require one report per named regular file under the working directory. Reject
file sets and the stdin name `-`. Report invalid paths and still check
the valid files. Leave decisions unassessed on input errors. Require complete evidence, a unique subject, the same path, rule,
tool version and evaluation identity. Preserve all findings even when reading
decisions fails. Use JSON for original evidence and text for gate reasons.
A failed check cannot establish absence.

- For `omnicaliber/references-exist`, adapt the
  [link comparison](finding-management.md#when-a-broken-link-disappears).
  Match one direct Markdown link with a missing file by its source span in
  this snapshot and exact decoded destination across snapshots. Require
  matching severity, source project, declared revision and project digest
  including resolved roots. Count all occurrences, including images.
  Reject duplicates, derived views, custom references and other lookup
  outcomes. A fresh missing answer verifies the dependency relevant to this
  exception. Moving the link or changing its label preserves the subject.
  Reusing the same unique destination in that file is within scope.
  Only a complete comparable overlay without the destination proves disuse.
  A different answer for a present destination needs review.
- For local rules without declared auxiliary inputs, require identical
  artifact bytes and SHA-256 of the sorted Python JSON diagnostic excluding
  only baseline acceptance. Include severity, evidence locations, message and
  fingerprint. This trades reuse for safety when extraction changes.
  Without a rule-specific absence proof, leave unmatched records unassessed.
  The same applies to skipped paths, changed scope and ambiguous evidence.

## Why track approvals separately?

### License review

[ORT curations](https://oss-review-toolkit.org/ort/docs/configuration/package-curations)
can correct a dependency's declared license. [ClearlyDefined](https://docs.clearlydefined.io/using-data/)
identifies the component revision. A corrected fact can help every repository
that uses that revision. An [ORT resolution](https://oss-review-toolkit.org/ort/docs/configuration/resolutions)
instead explains why a report can disregard an issue. Follow that separation.
Keep the missing link in the original report even when the reviewer knows
that Django resolves it. Reject matching by message pattern because the
same diagnostic can describe an unrelated destination.

[FOSSA](https://docs.fossa.com/docs/licenses/reviewing-licensing-issues)
lets reviewers ignore one package version or extend an exception across
versions. Adapt the narrow choice. Keep each grant within the reviewed
project and require another decision when rule semantics change. Use a
fresh lookup for the destination because its target can change without a
source edit. The version selector alone cannot tell us whether a reviewer
saw new evidence.

### Visual regression review

[Chromatic](https://docs.chromatic.com/docs/branching-and-baselines/) and
[Applitools](https://help.applitools.com/hc/en-us/articles/360007188691-What-is-a-baseline-and-how-is-a-baseline-created)
can use an accepted image as the next reference. Reject that coupling here.
Approving one link must leave the comparison point for every other finding
alone. [Percy](https://www.browserstack.com/docs/percy/build-results/approval)
can carry an accepted snapshot forward on a branch. [Argos](https://argos-ci.com/blog/ai-generated-algorithm-to-production-rust)
recognizes a recurring change even when it moves. Adapt that idea using
exact destination equality. Similarity could excuse a typo in a route.
Follow [Argos review history](https://argos-ci.com/review) in recording who
reviewed what and when. An editable file needs separate evidence of authority.

### Warning tracking

[Li and Yang](https://arxiv.org/abs/2210.02651) examine false matches
across edits. Follow the [baseline research](finding-management.md#lessons-from-other-baseline-implementations)
on testing equal-count replacements. Reject a best guess between duplicate
links because choosing the wrong one can hide a regression.
[Liargkovas and colleagues](https://arxiv.org/abs/2311.07482) found that
Java developers suppressed warnings for reasons beyond false positives.
A nearby comment can explain the author's intent. A reviewer record adds
attribution and a way to check the decision. Even an exact warning match
cannot establish that an earlier approval remains in force.
