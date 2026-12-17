# GitHub PR findings

This composite Action publishes an existing `omnicaliber` SARIF report.
PR reviews use reviewdog; annotations use GitHub workflow commands directly. By default it creates PR review comments on added lines. Every
finding also appears in the job summary, including findings outside the diff
and findings without a text line. The action returns the original lint exit
code after publishing; report and publishing errors return 2.

It requires Python 3.10 or later, Bash, and a checkout at the repository root.
GitHub-hosted Ubuntu runners provide these. PR review mode installs reviewdog
v0.21.3; annotation mode requires no publishing executable or token. Install the `omnicaliber` CLI separately at your chosen revision.

## Compare two runs

Install a pinned `omnicaliber` on the runner's PATH. Replace the adapter
placeholder with a trusted commit SHA. This read-only workflow checks each PR
revision from its own root so paths match. It saves head SARIF and the
unfiltered head report in one invocation. SARIF alone omits clean checks,
accepted findings and evaluation identities.

```yaml
name: Prose review
on: [pull_request]
permissions:
  contents: read
concurrency:
  group: prose-review-${{ github.event.pull_request.number }}
  cancel-in-progress: true
jobs:
  review:
    runs-on: ubuntu-24.04
    steps:
      - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1
        with:
          ref: ${{ github.event.pull_request.head.sha }}
          persist-credentials: false
      - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1
        with:
          ref: ${{ github.event.pull_request.base.sha }}
          path: base-checkout
          persist-credentials: false
      # Install the pinned CLI here.
      - name: Capture both evaluations
        id: lint
        shell: bash
        run: |
          (cd base-checkout && omnicaliber check --save-run "$RUNNER_TEMP/base.json" docs) || echo "Check base diagnostics"
          status=0
          omnicaliber check --save-run "$RUNNER_TEMP/head.json" --output-format sarif docs > "$RUNNER_TEMP/head.sarif" || status=$?
          echo "exit-code=$status" >> "$GITHUB_OUTPUT"
      - uses: omnicaliber/omnicaliber/github@<adapter-commit-sha>
        with:
          reporter: github-annotations
          base-run: ${{ runner.temp }}/base.json
          head-run: ${{ runner.temp }}/head.json
          report: ${{ runner.temp }}/head.sarif
          lint-exit-code: ${{ steps.lint.outputs.exit-code }}
```

If you cache reports, key each by repository, commit SHA, CLI build, policy
and input selection. Check that provenance against trusted event data before
publishing. The adapter can't authenticate the reports or infer stale SHAs.
Regenerate stale or incompatible inputs. On a first run omit `base-run` and
pass `head-run` to show unknown changes. An explicit missing file or incompatible
schema fails comparison with exit 2. A partial report can still show findings.
Keep the head exit status even if the saved gate says clean. Archive all three
files with restricted access since they can include source text.

### One PR comment

Set `summary-comment: 'true'` in a separate trusted publishing job on the PR
event, with `pull-requests: write`, the default Actions bot token and `gh` on
PATH. Use the same Action inputs with artifacts downloaded from that run.
Run only pinned tools on a fresh runner. Never check out the head, load its
configuration, execute artifact contents or interpolate report text into shell
commands in that job. Treat even the claimed lint status as untrusted and keep
the read-only check as the required gate. Follow
[GitHub's guidance on privileged workflows](https://docs.github.com/en/actions/reference/security/securely-using-pull_request_target).
Serialize publishers per PR as above. The adapter searches all comment pages
and updates its marked bot comment. A denied write returns 2.

An example summary follows. Each section shows up to 15 groups. Read the
complete comparison with `omnicaliber run-diff base.json head.json --output-format json`.

> ## OmniCaliber comparison
>
> Base → head · **1 new, 0 resolved, 0 changed, 8 unchanged, 1 uncertain**
>
> old command succeeded, complete, gate findings
>
> new command succeeded, complete, gate findings
>
> ### Coverage
>
> ```text
> rule_removed docs/guide.md omnicaliber/no-em-dash []
> ```
>
> ### Findings
>
> ```text
> uncertain docs/guide.md:14 omnicaliber/no-em-dash [error] Avoid em dashes in prose.
> new docs/index.md:6 omnicaliber/heading-increment [error] Heading skips a level.
> ```

The adapter uses the built-in runner's SARIF format. Stdin labels, absolute
paths, URLs, Windows paths, and paths containing `.` or `..` components are
rejected. Run on repository files with normalized relative paths. Literal URI
characters in filenames are escaped before passing them to reviewdog. Findings
whose filenames contain percent signs, commas, or line breaks use the native
annotation writer even in PR review mode, without diff filtering. The summary
counts these findings. This avoids a filename-escaping bug in reviewdog
v0.21.3's permission-error fallback.

## Forks and annotations

For fork PRs, omit `pull-requests: write` and set `reporter: github-annotations`. This writes runner annotations
without using the PR review API and reports all findings without a diff filter.
It also works for push workflows. The default `github-pr-review` reporter needs
a pull request event and a token with `pull-requests: write` to create comments;
reviewdog may fall back to annotations if GitHub denies that permission.

Use `pull_request` for untrusted changes. Do not switch to `pull_request_target`
and execute the PR's code with a privileged token. Remote-model rules require
their own credentials, which fork PRs generally cannot access.

## Inputs

| Input             | Required | Default               | Meaning                                     |
| ----------------- | -------- | --------------------- | ------------------------------------------- |
| `report`          | Yes      | None                  | File containing the emitted SARIF document. |
| `lint-exit-code`  | Yes      | None                  | Original lint status: 0, 1, or 2.           |
| `reporter`        | No       | `github-pr-review`    | PR review comments or `github-annotations`. |
| `github-token`    | No       | `${{ github.token }}` | Token for reviews and summary comments.     |
| `base-run`        | No       | None                  | Earlier saved evaluation.                   |
| `head-run`        | No       | None                  | Saved evaluation from the SARIF run.        |
| `summary-comment` | No       | `false`               | Update a PR comparison comment.             |

Reviewdog owns diff filtering, comment batching, and duplicate handling. The
adapter does not claim that every finding became an inline comment. Summary
entries show all reportable findings, not all checks attempted; a status of 2
means analysis was incomplete. Large summaries explicitly count omitted findings to stay below GitHub's size
limit; retain the SARIF artifact for the complete report.

See the comparison research and the
[behavioral contract](../docs/requirements/cli.md#github-publishing-adapter).
