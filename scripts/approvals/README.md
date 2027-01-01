# Review exceptions outside the artifact

Choose the record that answers the reviewer's question.

| Question                                          | Record             | Example                                                                           |
| ------------------------------------------------- | ------------------ | --------------------------------------------------------------------------------- |
| Which findings existed when we adopted this rule? | Baseline           | Block new errors and reduce the backlog after each correction.                    |
| Why is this line an exception?                    | Inline suppression | Keep a quotation intact and put the reason next to it.                            |
| Who authorized this override?                     | Explicit approval  | Record who reviewed a Django route, when and why, with a reference to the review. |

Prefer a comment next to the affected code whenever the policy and file
permit it. The reader sees the reason without searching another file.
Use a separate decision when you need an approval history. Images and
videos may have no place for comments. A note on a GitHub issue or blog
post can reach readers unless every publisher filters it.

## Try the examples

Use Python 3.14 or later and a trusted CLI on PATH. From the source
repository, copy the [example files](../../examples/docs/approvals/)
to a temporary directory. Run the checks from that directory.

```sh
gate="$PWD/scripts/approvals/gate.py"
work=$(mktemp -d)
cp examples/docs/approvals/* "$work/"
cd "$work"
mv a.md.in a.md
omnicaliber check --config config.json quote.md
```

The comment in `quote.md` explains why the quotation keeps its em dash.
Delete only the comment and repeat the check. Expect exit 1.

## Ratchet existing debt

Record the existing missing link in a disposable file. Replace it with
another missing link and check against the same baseline.

```sh
cp a.md backlog.md
omnicaliber check --config config.json --write-baseline old.json backlog.md
omnicaliber check --config config.json --baseline old.json backlog.md
echo 'Our [privacy policy](privacy.md).' >backlog.md
omnicaliber check --config config.json --baseline old.json backlog.md
```

The first comparison passes. The second exits 1 even though each file
version has one finding. The baseline can excuse only the old occurrence.
After you correct a finding, compare the next baseline with the old one
and remove the resolved debt. Neither snapshot says who approved an override.

## Check Django links

The link in `a.md` uses a template. The file inventory cannot see the
Django route. Start with the empty decision file.

```sh
python "$gate" --config config.json --scope guide --decisions reviews.json \
  --require omnicaliber/references-exist --json a.md >report.json
```

Expect exit 1. Read `findings[0].finding`, inspect its fragments and
confirm the route with Django tests. Check that `findings[0].subject`
names the exact path and destination. A null subject cannot receive an
exception. Repeat the review separately for each route.

## Record a review

Copy the reviewed subject object into a decision in `reviews.json`.
Replace the entire example subject below with the one in your report.
The example shortens the digests for readability. Use actual review
details and Unix times in seconds. Keep the original report with the
review. The optional `expires` sets the first invalid second.

```json
{
  "version": 1,
  "scope": "guide",
  "decisions": [
    {
      "id": "terms-1",
      "subject": {
        "path": "a.md",
        "rule": "omnicaliber/references-exist",
        "identity": "rule-definition-v2:05920ae8",
        "tool": "0.24.0",
        "project": "guide",
        "revision": "working-tree",
        "configuration": "project-inputs-v1:6c68556b",
        "destination": "{{BASE_URL}}/terms/",
        "severity": "error"
      },
      "approval": {
        "actor": "alex",
        "reason": "Django route tests cover the terms page",
        "provenance": "review/42",
        "at": 1798761600
      },
      "expires": 1893456000
    }
  ]
}
```

For an exact local finding, keep `path`, `rule`, `identity` and `tool`.
The remaining fields are `snapshot` for the artifact and `diagnostic`
for the finding. Copy both digests from the report. Each decision needs
a unique ID. Use one active decision per subject. Unknown fields and
duplicate JSON keys invalidate the file.

To withdraw approval, add a `revocation` object beside `approval` with its
own actor, reason, provenance and time (`at`). Retain the record. Require
a new ID for another grant. Protect the file with mandatory review and
pin the reviewed revision in CI. For example, check that Alex approved
the same subject in review 42. A file author could type anyone's name.
Never let the change under test choose its own decision file, executable
or policy.
For independent administration, point `--decisions` at a read-only copy
outside the checkout. Keep the same working directory and scope.
In this exercise, copy the reviewed file to a temporary directory.

```sh
python "$gate" --config config.json --scope guide --decisions reviews.json \
  --require omnicaliber/references-exist a.md
policy=$(mktemp -d)
cp reviews.json "$policy/reviews.json"
echo 'Read our [terms]({{BASE_URL}}/terms/).' >a.md
omnicaliber check --config config.json --write-baseline candidate.json a.md
python "$gate" --config config.json --scope guide --decisions "$policy/reviews.json" \
  --baseline candidate.json --require omnicaliber/references-exist a.md
```

The first check uses the project file. The last uses its independent copy.
The last check should report both `approved` and `baseline=True`.
Compare the candidate with the previous baseline using `omnicaliber baseline-diff`
before replacing it. Keep output paths separate from reviews. Remove the
approval in a disposable copy to verify exit 1 even with the baseline.
Replace the link with a valid external URL to see the unused grant block
the gate. An omitted path stays unassessed.

## Keep link approvals in Git

A link subject includes a digest of the project declaration and its
resolved roots. Two checkouts can have different digests even at the same
commit. Capture the subject where the gate will run.

1. Give the CI job a fixed checkout path, such as `/workspace/guide` in a
   container. Use the same mount paths for all project roots on each run.
   Pin the CLI version, project declaration and repository-specific scope.
2. Run the JSON check above in that job. Save the report as a private build
   artifact. Compare its subject and evidence with the proposed exception.
3. Copy the subject from that report into `reviews.json`. Commit the file
   and require a separate reviewer for changes to it. Record the review
   reference and verify the approver against the protected review history.
4. For subsequent checks, read `reviews.json` from the trusted revision.
   Run the gate at the same path with `--require`. Verify that the report
   shows the expected approval ID and `matched` usage.

To reproduce the result locally, mount the checkout at the same path
inside the same container image. If a root changes, review a fresh report
before issuing another grant. Do not edit a digest to force a match.

## Run the gate

Pass individual relative file names. Repeat `--require RULE` for rules that
must complete on every input and need approval for every finding. Split
runs when only some inputs need a rule. Strict runs reject inline directives
because they can hide evidence. Without that flag, baseline and advisory
findings still pass. Use separate invocations for media because the CLI
rejects media baselines. Local checks with complete evidence can use an
exact snapshot and diagnostic, including OCR locations. Any byte change
requires a new review. For links, moving the checkout changes the project
digest. See the [matching limits](../../docs/requirements/finding-approvals.md#matching-and-absence).

The gate runs a fresh check with a five-minute timeout. It disables the
cache and environment file. Use trusted configuration and account for
provider charges before enabling paid rules. Exit 2 means an error.
Exit 1 means a blocking finding or an unused active exception. Exit 0
covers only the checked inputs. Archive the JSON report securely because
it includes evidence, reviewer details and the underlying run.

From the OmniCaliber checkout, build the debug CLI and run the tests.

```sh
cargo build -p omnicaliber-cli --bin omnicaliber
uv run --only-group dev python -m unittest discover -s scripts/approvals
```
