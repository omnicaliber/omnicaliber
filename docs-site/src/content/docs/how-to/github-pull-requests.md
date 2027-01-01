---
documentation-type: how-to
title: Check pull requests in GitHub Actions
description: Run OmniCaliber on each pull request and show the findings as review comments.
---

Choose one workflow to run the OmniCaliber command-line interface (CLI) on each pull request.
For [review comments](#add-the-workflow), give the check job `pull-requests: write` permission.
For [a check without comments](#check-files-without-review-comments), read permission is sufficient.
You must have permission to add workflows to the repository.

Both workflows use the `github/setup` action available from `v0.13.0`.
Wait for publication before you use the version in a new tag.
For your tag, use the [release notes](https://github.com/omnicaliber/omnicaliber/releases)
to set `version` in both workflows.

## Check files without review comments

Put this workflow in `.github/workflows/omnicaliber.yml` to run the check with read permission only.

```yaml
name: OmniCaliber
on: [pull_request]
permissions:
  contents: read
jobs:
  check:
    runs-on: ubuntu-24.04
    steps:
      - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1
        with:
          persist-credentials: false
      - uses: omnicaliber/omnicaliber/github/setup@COMMIT
        with:
          version: "0.25.0"
      - run: omnicaliber check .
```

Replace `COMMIT` with the full commit hash for the setup action.
Set `version` to the exact CLI version from the
[releases page](https://github.com/omnicaliber/omnicaliber/releases).
Omit the initial `v`. You can change the CLI version without changing the action.

The setup action uses Bash and Python 3 on the runner.
It compares the archive checksum with the value in `SHA256SUMS` before it installs the CLI.
The next step can run `omnicaliber` from `PATH`.

To reuse model decisions, add [`github/setup-cache`](/how-to/github-cache/) before the check.
Give the job `actions: read` and `checks: read` permissions.
Use a trusted workflow to publish decisions on pushes to the default branch.

## Add the workflow

The reporting action reads the CLI report and adds comments to new lines.
This workflow skips [pull requests from forks](#check-pull-requests-from-forks).
[Install the CLI](/how-to/install/) on your computer to test the check locally.

1. Make `.github/workflows/omnicaliber.yml` in your repository. Put this text in
   the file:

   ```yaml
   name: OmniCaliber
   on: [pull_request]

   permissions:
     contents: read

   concurrency:
     group: omnicaliber-${{ github.event.pull_request.number }}
     cancel-in-progress: true

   jobs:
     check:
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
         - uses: omnicaliber/omnicaliber/github/setup@COMMIT
           with:
             version: "0.25.0"
         - name: Check the files
           id: check
           run: |
             status=0
             omnicaliber check --output-format sarif . > findings.sarif || status=$?
             echo "exit-code=$status" >> "$GITHUB_OUTPUT"
         - name: Show the findings
           uses: omnicaliber/omnicaliber/github@COMMIT
           with:
             report: findings.sarif
             lint-exit-code: ${{ steps.check.outputs.exit-code }}
   ```

2. Set `version` to the exact CLI version from the release notes. Omit the initial `v`.

3. Replace each `COMMIT` with the full commit hash for that action.

4. To check only some files, replace the `.` in the `omnicaliber` command with
   their paths. Write each path from the root directory, for example `docs`. Do not
   start a path with `./` or `/`.

5. Find the files that the CLI cannot read. Run this command in the root directory
   of your repository:

   ```sh
   omnicaliber check .
   ```

   If the CLI cannot read a file that a rule checks, it exits with code 2 and the
   job fails. Fix the file or add its path to the `exclude` array in your
   configuration file.

6. Commit the workflow file.

7. Open a pull request.

The workflow uses the configuration file in the root directory. Without one, the CLI
uses only its default rules.
[Select rules for a file](/how-to/configure-rules/) shows
how to make a configuration file.

The `Check the files` step always passes, because it keeps the exit code for the
action. The last step then shows the findings and fails if necessary.

## Read the result

The last step gives the same result as the CLI:

| Exit code | Result of the job | Meaning                                                              |
| --------- | ----------------- | -------------------------------------------------------------------- |
| 0         | Passes            | There are no error findings. There can be warning and info findings. |
| 1         | Fails             | There is an error finding.                                           |
| 2         | Fails             | A check failed, or the action did not show the findings.             |

For exit code 2, read the log of the `Check the files` step first. It shows the
checks that failed, although GitHub shows that the step passed.

The review comments are only on lines that the pull request adds. The job summary
gives the findings in all the files that the CLI checked. If the summary becomes
too large, it gives the number of findings that it does not show.

## Require a rule to run

Use `omnicaliber check --rule omnicaliber/heading-increment docs/` to check headings.
The command exits 2 if the rule cannot check any input.
Another rule can check the same files without checking headings.

For a repository audit or a minimum worker count, see
[Require coverage in CI](/reference/command-line/#require-coverage-in-ci).
Keep the audit in a separate step that checks the whole project.
A commit can contain only files that the rule skips.

## Block new findings while you correct existing files

An error finding on an unchanged line also fails the job.
Use a baseline to record the existing findings.
This lets you block new errors while you correct the old ones.

1. Write the baseline. Use the same paths as the workflow:

   ```sh
   omnicaliber check --write-baseline baseline.json .
   ```

2. Add `--baseline baseline.json` to the `omnicaliber` command in the workflow.

3. Commit `baseline.json` and the workflow file.

After each set of corrections, [compare the baselines](/reference/command-line/#check-a-baseline-after-an-upgrade).
Remove the entries for the errors that you corrected.
This procedure is a ratchet. If an error returns, the job fails again.
A baseline entry gives no evidence that a reviewer approved an exception.

## Record an intentional exception

If possible, put a [suppression comment](/reference/configuration/#suppression-comments) next to the affected code.
A maintainer can read the reason and the code together.
For example, keep the original punctuation in a quotation.

Use a separate approval when you must identify the reviewer.
You can also use this method for an image or a blog post that cannot contain a comment.
In the [source repository](https://github.com/omnicaliber/omnicaliber), see `scripts/approvals/README.md` and `examples/docs/approvals/`.

1. Check the finding and its evidence.
2. Record the reviewer, reason, time and review reference in `reviews.json`.
3. Verify the name against the review history before you accept the file.
4. Use a trusted copy of the file for the check.

The approval script runs a separate check.
With `--require`, a baseline entry alone cannot let the finding pass.
A baseline update leaves the review record unchanged.

## Require a complete file search

A directory search can fail after the CLI finds some files.
The CLI reports findings for those files and exits with code 2.
Correct the search error before you make a baseline.

If your job must fail for every skipped symbolic link, add `--error-on skipped-symlink` to the check command.
To check a linked file, give its path directly to the CLI.

## Check pull requests from forks

The workflow ignores pull requests from forks, because GitHub does not let them
write review comments. GitHub shows that the skipped job passed, but the CLI did not
check the files. To check these pull requests too, use annotations:

1. Remove the `if` line.
2. Remove the `pull-requests: write` line.
3. Add `reporter: github-annotations` below `lint-exit-code`.

The action then shows the findings as annotations on the workflow run. The
annotations include findings in lines that did not change. There is a limit to the
number of annotations that GitHub shows. Read the job summary for the other findings.

Do not change `pull_request` to `pull_request_target`. With
`pull_request_target`, code from a fork can get access to your secrets.

The [action documentation](https://github.com/omnicaliber/omnicaliber/blob/main/github/README.md)
in the source repository gives all the inputs and their limits.
