---
name: omnicaliber-policy
description: Turn a review correction, style guide clause or domain convention into a tested policy using the project's existing tools. Use for cross-file relationships, rule selection, regression tests, a corpus trial and a rollout decision.
---

# Turn feedback into a tested policy

## Recover the decision

Find the authoritative clause or link the review comment. Record who owns it,
what breaks, which artifacts and regions count, the correction and exceptions.
Look for a second occurrence or an explicit standing requirement. Keep a
one-time edit local. If two readings flag different inputs, ask for a case
that separates them. Does "use invoice" also apply to a support ticket?

## Map a cross-file policy

Before running a check, list each relationship the clause requires. For each,
name the authoritative path, the eligible entries on both sides, what identifies
a match and which direction must hold. Does every documented route need a
handler? Must every handler appear in the guide? Cite the owner's exceptions.
Keep missing evidence and disputed scope separate from allowed differences.

Choose edits that separate the policy from plausible weaker checks. Spend
the available cases across that map and mark gaps. For example, if a method
and path identify a route together, change the method while keeping the path.
Record the original, one edit, expected finding and primary location or reason
for silence, and the clause supporting it. Include a legal close call. Decide
what a lost dependency should prevent you from concluding. Keep these
predictions separate from run results. Revisit an expectation only with new
policy evidence.

## Choose who should enforce it

Before editing, inspect the project's actual linter and type checker
settings, tests, hooks and CI on the affected paths. Verify exclusions,
versions and whether findings block changes. If the existing check covers
the planned cases, cite the evidence and keep it. For requested tests,
continue with the owning harness.
Compare tuning it, extending its framework, using OmniCaliber, adding a
test or keeping human review. Weigh the harm of a miss against accuracy,
available semantic facts, rollout effort and ongoing cost. Explain the
choice. Keep uncertain coverage visible.

For another tool, make only authorized changes in its configuration or
suite. Verify the bad and good cases and trial the affected paths with
its own runner. Report results and remaining risks. For manual review,
identify the owner and decision. Stop here for either outcome.

For an OmniCaliber check, give the clause a stable heading. Define each term in its bounded context.
Include a bad example, a preferred one and what reviewers still decide.
Link each enforceable part to its qualified rule ID, configuration and tests.
Link the rule notes or diagnostic back to the clause. See the
[example guide](example/guide.md). When a clause changes, update all its
mappings, examples and tests together and repeat the trial.

## Inspect the installed CLI

Review configuration and executable plugins before running them. Use the
project's pinned CLI and working directory. Replace these paths with real
inputs on both sides of the boundary.

```sh
omnicaliber --version
omnicaliber rule list
omnicaliber describe billing/a.md support/a.md
omnicaliber rule explain omnicaliber/preferred-terms
```

Check the effective options, severity and exclusions. Reuse an existing check
when its evidence supports the claim. Change a path override for a local
difference. Preserve other settings and inspect both paths again.

| Policy                       | Check to investigate                                                           | Limit                                                                                        |
| ---------------------------- | ------------------------------------------------------------------------------ | -------------------------------------------------------------------------------------------- |
| Terms and known misspellings | `omnicaliber/preferred-terms` with explicit mappings                           | Prose only. Test case, morphology and code. No general dictionary.                           |
| Outline or required metadata | `omnicaliber/heading-increment` or `omnicaliber/front-matter-schema`           | A level jump differs from a missing section. Test absent front matter separately.            |
| Local references             | `omnicaliber/references-exist`                                                 | Require the relevant project inventory and anchor coverage before declaring a target absent. |
| Shared constants             | `omnicaliber/sync`                                                             | Requires marked links and readable targets.                                                  |
| Project algorithm            | [Local worker](example/bin_check.py) with a [manifest](example/warehouse.json) | Use the smallest input that preserves evidence. Account for process cost and permissions.    |
| Agreement in meaning         | `omnicaliber/sync-consistency` for linked blocks                               | Requires a model. Keep unsupported judgments in review.                                      |

Check each option with the pinned CLI and its command help. The public
guide can describe a newer release. If an example says **Unreleased**,
verify support locally before using it. Keep the project pin unchanged.
Before sending content to a model, confirm permission, provider, call limit
and spend cap. Label violations and legitimate cases first. Compare results
with held-out labels, including candidates a filter skipped. Report false
positives, misses, abstentions and cost. Keep disputed or unreliable decisions
with a reviewer.

## Give the model examples

For each judgment, put a positive example (flag it) and a negative example
(let it pass) in the prompt. Pick two cases that differ in the fact that
decides the answer. Label each outcome and explain why.

For example, a rule that flags late prerequisites could use this pair.

- **Flag** "Start the import. Create the database before you run the import."
  The import cannot start without the database.
- **Pass** "Start the import. To view progress, open the dashboard."
  The dashboard is optional and the import can run without it.

Give the model enough context to decide the real case. Here it needs the
earlier setup steps to see whether the reader already created the database.
Separate the examples from the input under review. Keep held-out evaluation
cases and their labels out of the prompt.

## Prove the boundary

1. Write the [regression cases](example/test_policy.py) first. If the
   existing check passes the cases, keep it unchanged. If it misses a
   violation or flags an exception, reproduce that mismatch before making
   the smallest correction. A configuration error proves nothing.
2. Assert the qualified ID, file and source span. For a missing element, assert
   whole-file evidence when the rule reports it. Check the correction, near
   miss, limit on both sides, legitimate exception and unrelated input.
   Verify completion where expected and exclusion where intended.
3. For relationships, remove and corrupt a dependency. Check that failures
   or unknown results remain visible alongside valid findings. Never infer
   absence from an incomplete inventory.
4. Keep the cases fixed and weaken one condition in a disposable copy.
   Confirm the predicted assertion fails. Restore and rerun. See
   `omnicaliber-regression` for the full procedure.
5. Follow the [trial and rollout procedure](trial.md) on actual project files.
   Return the policy links, patch, test and trial commands, observed results,
   proposed gate and decisions left to the owner. Separate proposals from
   actions taken. Respect requests for design only.
