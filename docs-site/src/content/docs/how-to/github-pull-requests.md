---
documentation-type: how-to
title: Check pull requests in GitHub Actions
description: Run OmniCaliber on each pull request and show the findings as review comments.
---

OmniCaliber supplies an action for GitHub Actions. The action reads a report from
the command-line interface, or CLI. It writes review comments on the lines that a
pull request adds.

You must have permission to add workflows to a GitHub repository. The CLI is also
necessary on your computer. Use CLI version 0.10.0 for the commands in this guide.
[Install the CLI](/how-to/install/) shows how to put the
`omnicaliber` program on your `PATH`. The workflow in this guide downloads the CLI
for GitHub Actions, because the action does not install it.

For checks that use a model provider, you can
[reuse decisions from the default branch](/how-to/github-cache/).

## Add the workflow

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
         - name: Install the CLI
           env:
             VERSION: "0.10.0"
           run: |
             cd "$RUNNER_TEMP"
             name="omnicaliber-$VERSION-x86_64-unknown-linux-gnu"
             url="https://github.com/omnicaliber/omnicaliber/releases/download/v$VERSION"
             curl -fsSLO "$url/$name.tar.gz"
             curl -fsSLO "$url/SHA256SUMS"
             sha256sum --check --ignore-missing SHA256SUMS
             tar -xzf "$name.tar.gz"
             echo "$RUNNER_TEMP/$name" >> "$GITHUB_PATH"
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

2. Set `VERSION` to a version from the
   [releases page](https://github.com/omnicaliber/omnicaliber/releases).

3. Replace `COMMIT` with the full hash of the commit for that release. The releases
   page has a link to the commit.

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

An error finding in a line that did not change also fails the job. To accept the
findings that are in your files at this time, use a baseline:

1. Write the baseline. Use the same paths as the workflow:

   ```sh
   omnicaliber check --write-baseline baseline.json .
   ```

2. Add `--baseline baseline.json` to the `omnicaliber` command in the workflow.

3. Commit `baseline.json` and the workflow file.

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
