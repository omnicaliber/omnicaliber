# GitHub PR findings

This composite Action publishes an existing `omnicaliber` SARIF report.
PR reviews use reviewdog; annotations use GitHub workflow commands directly. By default it creates PR review comments on added lines. Every
finding also appears in the job summary, including findings outside the diff
and findings without a text line. The action returns the original lint exit
code after publishing; report and publishing errors return 2.

It requires Python 3.10 or later, Bash, and a checkout at the repository root.
GitHub-hosted Ubuntu runners provide these. PR review mode installs reviewdog
v0.21.3; annotation mode requires no publishing executable or token. Install the `omnicaliber` CLI separately at your chosen revision.

## Workflow

The following steps assume `omnicaliber` is already installed. Replace
`<adapter-commit-sha>` with the full commit SHA of the adapter revision to use.
The inputs and findings must come from the same checkout. Run the linter from
the repository root and pass repository-relative paths, without a `./` prefix.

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
    if: github.event.pull_request.head.repo.full_name == github.repository
    runs-on: ubuntu-24.04
    permissions:
      contents: read
      pull-requests: write
    steps:
      - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1
        with:
          ref: ${{ github.event.pull_request.head.sha }}
          persist-credentials: false
      # Install your pinned omnicaliber CLI here.
      - name: Lint
        id: lint
        shell: bash
        run: |
          status=0
          omnicaliber --output-format sarif docs > findings.sarif || status=$?
          echo "exit-code=$status" >> "$GITHUB_OUTPUT"
      - name: Publish findings and preserve lint status
        uses: omnicaliber/omnicaliber/github@<adapter-commit-sha>
        with:
          report: findings.sarif
          lint-exit-code: ${{ steps.lint.outputs.exit-code }}
```

Keep the capture step and adapter together: the capture step defers failure so
the adapter can publish completed findings. Exit 1 still fails on blocking
findings, and exit 2 still fails on incomplete analysis. Do not use
`continue-on-error` on the adapter unless you deliberately want an informational
job. Stderr stays in the lint step's log. For artifact retention, add an
`actions/upload-artifact` step with `if: always()` after the adapter and archive
`findings.sarif`. The adapter leaves that file unchanged.

The adapter uses the built-in runner's SARIF format. Stdin labels, absolute
paths, URLs, Windows paths, and paths containing `.` or `..` components are
rejected. Run on repository files with normalized relative paths. Literal URI
characters in filenames are escaped before passing them to reviewdog. Findings
whose filenames contain percent signs, commas, or line breaks use the native
annotation writer even in PR review mode, without diff filtering. The summary
counts these findings. This avoids a filename-escaping bug in reviewdog
v0.21.3's permission-error fallback.

## Forks and annotations

For fork PRs, omit `pull-requests: write`, remove the same-repository job
condition, and set `reporter: github-annotations`. This writes runner annotations
without using the PR review API and reports all findings without a diff filter.
It also works for push workflows. The default `github-pr-review` reporter needs
a pull request event and a token with `pull-requests: write` to create comments;
reviewdog may fall back to annotations if GitHub denies that permission.

Use `pull_request` for untrusted changes. Do not switch to `pull_request_target`
and execute the PR's code with a privileged token. Remote-model rules require
their own credentials, which fork PRs generally cannot access.

## Inputs

| Input            | Required | Default               | Meaning                                     |
| ---------------- | -------- | --------------------- | ------------------------------------------- |
| `report`         | Yes      | None                  | File containing the emitted SARIF document. |
| `lint-exit-code` | Yes      | None                  | Original lint status: 0, 1, or 2.           |
| `reporter`       | No       | `github-pr-review`    | PR review comments or `github-annotations`. |
| `github-token`   | No       | `${{ github.token }}` | Token used by reviewdog.                    |

Reviewdog owns diff filtering, comment batching, and duplicate handling. The
adapter does not claim that every finding became an inline comment. Summary
entries show all reportable findings, not all checks attempted; a status of 2
means analysis was incomplete. Large summaries explicitly count omitted findings to stay below GitHub's size
limit; retain the SARIF artifact for the complete report.

See the comparison research and the
[behavioral contract](../docs/requirements/cli.md#github-publishing-adapter).
