---
status: accepted
date: 2026-12-14
visibility: public
---

# 0064: Check a file set by collecting facts, then comparing them

## Context

Some project rules compare many files. Each GitHub Action should have one version
across all workflows. Each feature flag named in code should have an entry in a
registry. internal/670
asks for worker rules that can do this.

A worker rule can't do it today. It runs once for each checked file and reports only
in that file. Its [`sources`](0036-multi-artifact-worker-sources.md) must be listed
one by one, so a new workflow is missed until someone edits the configuration. A
worker can open other files itself, but then the host doesn't know which files it
read, and can't tell a complete check from a partial one.

That last point matters most. "No entry exists" is true only if the rule read every
file that could hold the entry. A rule that missed a file reports a false finding,
or passes when it should fail.

## Options

**Keep the current inputs.** A script writes one JSON inventory, and a worker rule
or collection rule reads it. Nothing changes in the host. Each project maintains a
second reader of its files, and the inventory can be stale when the rule runs.
[ADR 0050](0050-host-assembled-project-relationships.md) rejected this for decision
records.

**Send every file in one request.** The rule gets an array of files. This is the
simplest protocol. One request is limited to 8 MiB, so it suits ten workflows and
fails on a source tree. Every rule also parses every file again.

**Ask about each file, with everyone's facts.** SwiftLint does this. A finding always
belongs to the file being checked. Between processes, it sends the whole set's facts
once for each file, so the work grows with the square of the set. A rule also can't
compare the set as a whole.

**Collect facts from each file, then compare once.** The rule has two steps. This
adds an operation to the protocol, and authors write two functions instead of one.

## Decision

Collect, then compare. A **file-set rule** is a worker rule that names one or more
sets. The project's configuration says which files are in each one.

```json
{
  "rules": {
    "workflows/one-action-version": {
      "sets": {"workflows": {"files": [".github/workflows/*.{yml,yaml}"]}}
    }
  }
}
```

### Where the set is declared

The manifest names the sets that a rule needs, such as `usages` and `registry`, and
the input that its collect step reads from each. The configuration gives the patterns.
Only the project knows where its files are.

[ADR 0059](0059-project-rule-locality.md) rejected patterns in a rule definition. That
still stands, and this doesn't supersede it. There, a pattern would have been a claim
about what a worker reads, which the host can't check. Here, a pattern selects what the
host supplies. A file-set rule is still `Project`, because its process can still open
any file.

Patterns use the configuration's existing glob syntax and start at its directory.

- Hidden directories match. A set of workflows is useless without `.github`.
- `.gitignore` files apply, from the root of the Git repository down. Without the parents,
  a configuration in `web/` would read a `node_modules` that only the root ignores. Global
  ignore files don't apply, because they differ between machines.
- The configuration's `exclude` doesn't apply. It says which files to check, and a set
  says which files to read. A flag declared in an excluded directory still exists. Each
  set has its own `exclude`. A finding in an excluded file is reported, because the set
  named that file. A path override can turn it off.
- A path with no glob characters is always in the set, even if it's ignored.

### What the worker receives

The host sends one `collect` request for each file in a set. It has the same inputs as
a [document rule](0062-worker-protocol-2.md): the path, with the prose, source, or front
matter that the manifest asks for. The answer is a list of facts. Each has a JSON value
that the rule defines, and may have a span.

The host then sends one `compare` request with the facts of every file, in path order.
It lists every file, including those with no facts and those that failed. The compare
step runs even when no file yielded a fact, because that may be the problem.

Either step can return errors. A rule that meets something it can't decide, such as a flag
name built at run time, has a third answer besides a finding and a pass.

There is one code path, whatever the number of jobs. Joins and predicates are ordinary
code, and the configuration has no query language.

### Completeness

The host decides whether a set is complete. One file that it can't read, or that the
collect step fails on, makes the set incomplete. So does a file that can't supply the
input, such as a PDF for a rule that reads source. A document rule would skip that file,
but here a skip would shrink the set without a trace. A directory that the host can't list
also counts, and so does a symlink to a directory, because the host doesn't walk through it.

The host can't tell that a worker misread a file. A collect step that can't parse a file
must return an error, and not an empty list.

An incomplete set doesn't make every finding wrong. "This flag has no entry" isn't safe if
the registry is malformed, but it is safe if only another source file is. So each finding
names the sets that must be complete for it to hold. The default is every set that the rule uses.
The host withholds a finding whose sets are incomplete and says how many it withheld. Either
way, the rule is incomplete and the run exits 2.

A pattern that matches no file is an error, even when the set's other patterns match. A
typo would otherwise pass forever. There is no option to allow it.

### Partial runs

The set never depends on the command's arguments. If any input is in one of the rule's
sets, the rule runs over all of them. A pre-commit hook that passes one workflow checks
every workflow.

If no input is in a set, the host skips the rule and reports the skip, as it does for
[a rule that can't check a file](0057-hosts-skip-inapplicable-rules.md). Naming the rule
with `--rule` makes that an error.

Every finding is reported, including those in files that the caller didn't pass. An edit
to one workflow can make another one wrong. Hiding that finding would look like a pass.

### Findings

Each finding has one primary location, in a file of the set. It's the span of a fact, or
a whole file. Other locations are related evidence. The file with the primary location
owns the finding, so its suppressions, path overrides, and baseline apply.

A finding can't belong to the set itself. "No workflow runs the tests" has no file to
point at. The rule should put the file that states the requirement in another set, and
report there.

A baseline matches the primary location, and not the related evidence. Otherwise a new
workflow would change that evidence and bring back accepted findings in old ones. A
whole-file finding is still identified by its message too, as it is today. Without that,
accepting one unused entry in a registry would accept them all.

A path override may change severity, or turn off the findings in some files. Their facts
still count.

### Hosts

The command line and the MCP server behave the same. A watch expands the patterns again on
each cycle. The language server leaves these rules out and says so once, as it does for
other rules that it can't run while the user types. A run that fixes files checks these
rules once, on the fixed text, and they propose no fixes.

### Freshness

The report records the patterns, the matched paths, and the digest or error of each file. A
cache that reuses a result has to compare the list of paths too, because a new file can
match an unchanged pattern. Nothing is cached between runs yet.

The [rules specification](../requirements/rules.md#rules-over-file-sets) has the full
contract.

## Comparable tools and research

Checked on 2026-12-14 against documentation, source code at the linked version, or the
paper. We ran none of the tools.

No tool that we found reports a rule over many files as "not evaluated" when a run covers
only part of the project. They read everything anyway, skip the rule without saying so, or
run it on partial facts.

### Linters and code analysis

| Comp                                                                                                                                                                       | Practice                                                                                                                                                                                                                               | Follow or reject                    | Why                                                                                                                                                            |
| -------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [PHPStan collectors](https://phpstan.org/developing-extensions/collectors), 2.4.0                                                                                          | Workers collect plain values from each file. A rule then reads them all.                                                                                                                                                               | Follow                              | It's the closest match to our processes. Plain values can cross a process boundary.                                                                            |
| PHPStan                                                                                                                                                                    | [`isOnlyFilesAnalysis()`](https://github.com/phpstan/phpstan-src/blob/646b49d039d4c4c3decad78b8f14da01dbe67140/src/Node/CollectedDataNode.php) lets a rule ask whether the run is partial. Its unused-trait rule then reports nothing. | Reject                              | The host should decide, and a skipped rule must be visible. It also [can't detect a run on one subdirectory](https://github.com/phpstan/phpstan/issues/14506). |
| PHPStan                                                                                                                                                                    | If no file yields data, [the rules don't run](https://github.com/phpstan/phpstan-src/blob/646b49d039d4c4c3decad78b8f14da01dbe67140/src/Analyser/AnalyserResultFinalizer.php).                                                          | Reject                              | A rule that requires at least one declaration could never report.                                                                                              |
| PHPStan                                                                                                                                                                    | An ignore comment isn't reported as stale when its rule may have skipped the error.                                                                                                                                                    | Follow                              | A partial check can't show that a suppression is unused.                                                                                                       |
| [RuboCop project index](https://github.com/rubocop/rubocop/pull/15481), 1.93.0                                                                                             | The index covers the project, whatever files the run names.                                                                                                                                                                            | Follow                              | Before this change, a run on one file missed offenses, and its check for stale suppressions changed its answer.                                                |
| RuboCop                                                                                                                                                                    | The index leaves out files that the configuration excludes.                                                                                                                                                                            | Reject                              | An excluded file can hold the missing entry.                                                                                                                   |
| RuboCop                                                                                                                                                                    | A cop reports only in the file being inspected.                                                                                                                                                                                        | Reject                              | The edit and the finding can be in different files.                                                                                                            |
| RuboCop                                                                                                                                                                    | If the index can't be built, it [warns and continues without it](https://github.com/rubocop/rubocop/blob/23584ab19744a1327e4890a8013fae7e37cd5ff2/lib/rubocop/project_index_loader.rb).                                                | Reject                              | A rule that didn't run would look like a pass.                                                                                                                 |
| [Pylint](https://github.com/pylint-dev/pylint/blob/70b41b7a88ca64fd6d82b2617f469e19865c8fab/pylint/lint/parallel.py), 4.2.0                                                | The reduce step runs only with several jobs. A checker needs another path for one job.                                                                                                                                                 | Reject                              | Two paths can give two answers. Ours has one.                                                                                                                  |
| Pylint                                                                                                                                                                     | A message with no node goes to [the last module checked](https://github.com/pylint-dev/pylint/issues/2368).                                                                                                                            | Reject                              | The finding appears in an unrelated file. Ours must name its file.                                                                                             |
| [SwiftLint `CollectingRule`](https://github.com/realm/SwiftLint/blob/6aba03e3d8302b33f106e0f922210f35ca4b52cf/Source/SwiftLintCore/Protocols/CollectingRule.swift), 0.65.1 | After collecting, it validates each file against all the facts.                                                                                                                                                                        | Adapt                               | The file that owns a finding is always clear, so we keep that. We compare once, for the reason under [Options](#options).                                      |
| SwiftLint                                                                                                                                                                  | `analyze` can [find 0 files and report success](https://github.com/realm/SwiftLint/issues/6877).                                                                                                                                       | Reject                              | This is the failure that the empty-set error prevents.                                                                                                         |
| [Regal aggregate rules](https://github.com/open-policy-agent/regal/blob/6189089eff8c384af8a0e821f2ef9bad594970e9/docs/custom-rules/index.md), 0.43.0                       | The report step runs even when a rule collected nothing.                                                                                                                                                                               | Follow                              | See PHPStan.                                                                                                                                                   |
| Regal                                                                                                                                                                      | The report step runs [only if the run has more than one file](https://github.com/open-policy-agent/regal/blob/6189089eff8c384af8a0e821f2ef9bad594970e9/pkg/linter/linter.go#L453).                                                     | Reject                              | We found no message when it's skipped, and two files out of 200 would pass the test.                                                                           |
| Regal                                                                                                                                                                      | Files that the configuration ignores [aren't collected](https://github.com/open-policy-agent/regal/issues/344).                                                                                                                        | Reject                              | An ignored file can hold the missing entry.                                                                                                                    |
| [Knip](https://knip.dev/guides/configuring-project-files), 6.56.1                                                                                                          | `ignore` hides findings in a file but still reads it.                                                                                                                                                                                  | Adapt                               | `exclude` doesn't stop a set from reading a file. It doesn't hide findings there either, because the set named the file. A path override hides them.           |
| [Conftest `--combine`](https://www.conftest.dev/options/), 0.71.1                                                                                                          | One flag sends every file to every policy.                                                                                                                                                                                             | Reject                              | Scope belongs to each rule, and one request doesn't scale.                                                                                                     |
| Conftest                                                                                                                                                                   | Findings belong to "Combined".                                                                                                                                                                                                         | Reject                              | No suppression or baseline could apply.                                                                                                                        |
| [Android Lint](https://googlesamples.github.io/android-custom-lint-rules/api-guide.html)                                                                                   | Its test library runs each check in whole and partial mode, and expects the same result.                                                                                                                                               | Adapt                               | Our tests shall vary the file order and number of jobs, and pass one file instead of the directory.                                                            |
| [Go analysis facts](https://github.com/golang/tools/blob/ec8b6616d10668273a33b0ebd2a529832a179b65/go/analysis/doc.go)                                                      | Facts flow from a package to those that import it.                                                                                                                                                                                     | Reject                              | Workflows don't import each other.                                                                                                                             |
| [OpenRewrite `ScanningRecipe`](https://docs.openrewrite.org/concepts-and-explanations/recipes), 8.133.0                                                                    | A scan phase fills an accumulator before anything changes.                                                                                                                                                                             | Follow                              | Same two steps.                                                                                                                                                |
| OpenRewrite                                                                                                                                                                | A scan that a timeout cut short [blocks the later phases](https://github.com/openrewrite/rewrite/pull/8983).                                                                                                                           | Adapt                               | We cover every failure, not only timeouts. We keep findings that don't depend on the missing file.                                                             |
| [Semgrep](https://docs.semgrep.dev/deployment/customize-ci-jobs.md), 1.189.0                                                                                               | Pull request scans leave out cross-file analysis. Large scans fall back to single files.                                                                                                                                               | Reject                              | [ADR 0059](0059-project-rule-locality.md) already rejected a narrower result that looks complete.                                                              |
| [Semgrep join mode](https://github.com/semgrep/semgrep/blob/develop/cli/src/semgrep/join_rule.py)                                                                          | If one side of a join matches nothing, the rule reports nothing and logs a debug message.                                                                                                                                              | Reject                              | An empty registry means that every flag is unregistered.                                                                                                       |
| [SonarQube for Java](https://docs.sonarsource.com/sonarqube-server/2026.6/analyzing-source-code/languages/java.md), 2026.6                                                 | Its own multi-file rules always run, even when most files are unchanged.                                                                                                                                                               | Follow                              | One changed file selects the whole set.                                                                                                                        |
| SonarQube                                                                                                                                                                  | [Custom rules can't span files](https://community.sonarsource.com/t/support-for-cross-file-multi-file-analysis-in-sonarqube-custom-rules-java/146032).                                                                                 | Reject                              | Project rules are the reason for this feature.                                                                                                                 |
| [GitHub code scanning](https://docs.github.com/en/code-security/concepts/code-scanning/code-scanning-alerts)                                                               | A pull request shows an alert only if all its lines are in the diff.                                                                                                                                                                   | Reject                              | It hides a finding that an edit caused in another file. Our GitHub adapter lists those in the job summary.                                                     |
| [CodeQL](https://docs.github.com/en/code-security/how-tos/find-and-fix-code-vulnerabilities/scan-from-the-command-line/incremental-analysis)                               | When the diff is incomplete, run the full analysis.                                                                                                                                                                                    | Follow                              | Missing information leads to more checking, not less.                                                                                                          |
| [Checkov](https://github.com/bridgecrewio/checkov/blob/cff67cf32c09a4d481a096b2b8e0d3ac8ef04f50/.pre-commit-hooks.yaml), 3.4.15                                            | One hook checks the whole directory. Another passes only the changed files to the graph checks.                                                                                                                                        | Follow the first, reject the second | We found no warning that the graph is partial.                                                                                                                 |
| [dependency-cruiser](https://github.com/sverweij/dependency-cruiser/blob/2f8e02254ea961cbca47c75759738604d0e09438/doc/rules-reference.md), 18.9.1                          | Its documentation warns that a run on one module typically finds no orphans.                                                                                                                                                           | Reject                              | The arguments shouldn't change the answer, so there's nothing to warn about.                                                                                   |
| [CodeRabbit](https://docs.coderabbit.ai/pr-reviews/pre-merge-checks.md)                                                                                                    | "Inconclusive" is its own result and doesn't clear an earlier failure.                                                                                                                                                                 | Follow                              | An incomplete rule is neither a pass nor a finding.                                                                                                            |
| [manypkg](https://github.com/Thinkmill/manypkg/blob/327e4ac7673134f4d49b8414679849daa2e2eaef/packages/cli/src/checks/EXTERNAL_MISMATCH.ts), 0.25.1                         | Each package that differs from the most common version gets a finding.                                                                                                                                                                 | Follow, in the example rule         | The finding is where the fix goes.                                                                                                                             |

### Build tools and hooks

| Comp                                                                                  | Practice                                                                                            | Follow or reject | Why                                                                               |
| ------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------- | ---------------- | --------------------------------------------------------------------------------- |
| [Bazel `glob()`](https://github.com/bazelbuild/bazel/issues/8195), 8.0                | An empty match fails, for each pattern. The old default hid typos.                                  | Follow           | Changing the default later took Bazel years, so we start strict.                  |
| Bazel                                                                                 | `allow_empty = True` turns that off.                                                                | Reject for now   | Nobody has asked for an optional set.                                             |
| [Pants](https://www.pantsbuild.org/2.32/reference/global-options), 2.32               | An unmatched pattern in a BUILD file is a warning.                                                  | Reject           | A warning doesn't stop a check that covers nothing.                               |
| [Gradle](https://docs.gradle.org/current/userguide/incremental_build.html), 9.9       | A task with no input files is labelled `NO-SOURCE`, and the build succeeds.                         | Reject           | Its guide shows the label hiding a broken dependency.                             |
| [pre-commit](https://pre-commit.com/#new-hooks), 4.7.0                                | `files` decides whether a hook runs. With `pass_filenames: false`, the tool then checks everything. | Follow           | Membership selects the rule, and the rule reads the whole set.                    |
| pre-commit                                                                            | A hook with no matching files prints `Skipped` and succeeds.                                        | Follow           | A skip that the user can see isn't a pass.                                        |
| [Nx](https://nx.dev/docs/reference/inputs)                                            | A path can name a file that doesn't exist yet. The cache key changes when it appears.               | Adapt            | The report records the list of paths. A path that doesn't exist is an error here. |
| [Shake](https://ndmitchell.com/downloads/paper-shake_before_building-10_sep_2012.pdf) | A directory listing is a dependency, separate from the contents.                                    | Follow           | A new file can change the result.                                                 |
| [OpsLevel](https://docs.opslevel.com/docs/repo-grep-checks.md)                        | `**` skips hidden directories.                                                                      | Reject           | `**/*.yml` would miss `.github`.                                                  |

### Research

| Comp                                                                                                                                  | Practice                                                                                            | Follow or reject | Why                                                                                                  |
| ------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------- | ---------------- | ---------------------------------------------------------------------------------------------------- |
| [xlinkit](https://www.xml.coverpages.org/xlinkitwp200102.pdf), 2001                                                                   | The person who runs the check chooses the documents, separately from the rules.                     | Follow           | The configuration declares the set.                                                                  |
| xlinkit                                                                                                                               | Suggests leaving unchanged documents out of the set to save time.                                   | Reject           | Without the unchanged registry, every flag looks unregistered.                                       |
| [Reiter](https://www.cs.ubc.ca/sites/default/files/tr/1977/TR-77-16.pdf), 1977                                                        | Whatever can't be proved is assumed false.                                                          | Adapt            | That's an absence claim. It's safe only for a set that the host knows is complete.                   |
| [Soufflé](https://souffle-lang.github.io/rules) and other Datalog engines, such as Doop's                                             | A rule can negate a relation only after that relation is finished.                                  | Follow           | Compare starts after every collect answer. A file-set rule can't read another one's findings.        |
| [Bruns and Godefroid](https://patricegodefroid.github.io/public_psfiles/cav99.pdf), 1999                                              | A partial model gives true, false, or unknown. A definite answer also holds for the complete model. | Follow           | This is the basis for keeping some findings from an incomplete set.                                  |
| [Easterbrook and Nuseibeh](https://www.sussex.ac.uk/informatics/cogslib/reports/csrp/csrp438.pdf), 1996                               | An empty list of inconsistencies doesn't show consistency. The rules may not have run.              | Follow           | Skipped and incomplete rules are reported.                                                           |
| [Build Systems à la Carte](https://ndmitchell.com/downloads/paper-build_systems_a_la_carte_theory_and_practice-21_apr_2020.pdf), 2020 | A missing file is a tracked value.                                                                  | Follow           | The report records files that failed as well as files that were read.                                |
| [Groher, Reder, and Egyed](https://rd.springer.com/content/pdf/10.1007/978-3-642-12029-9_15.pdf), 2010                                | Watch what a rule reads, and rerun it only when that changes.                                       | Reject for now   | Their measurements cover only local constraints. "One version everywhere" reads the whole set.       |
| Shake                                                                                                                                 | Tracing a process can't show that it tested whether a file exists.                                  | Follow           | We can't infer completeness from a worker's reads, so the host supplies the files.                   |
| [ConfValley](https://web.eecs.umich.edu/~ryanph/paper/confvalley-eurosys15.pdf), 2015                                                 | A check skips an item when a value that it needs is missing.                                        | Reject           | We found no report of the skip.                                                                      |
| [MeCheck](https://arxiv.org/pdf/2502.14463v2), 2025                                                                                   | 35 of 152 reports were false. All came from an incomplete list of outside names.                    | Adapt            | A complete set isn't a complete world. The rule's code must handle names that are defined elsewhere. |
| [Infer at Facebook](https://6826.csail.mit.edu/2020/papers/facebook-infer-cacm.pdf), 2019                                             | Match old and new findings without line numbers.                                                    | Follow           | Our baselines already do.                                                                            |

One choice has no precedent that we found: letting each finding name the sets that it needs
to be complete.

Doop and Soufflé appear only for how Datalog treats absence. PCheck, ConfErr, EnCore, Rex,
and the other tools that we surveyed decided nothing here.

## Trying it on two rules

**One version for each action.** The set is `workflows`. Collect returns the action, its
version, and the span of each `uses:` line. Compare groups them by action, finds the most
common version, and reports each line that differs. The first path breaks a tie. One
conflicting file gives one finding. It needs the complete set. Two lines disagree whatever
the other files say, but an unread file can change which version is the most common, and so
which line is wrong.

**Each flag has an entry.** The sets are `usages` and `registry`. A flag with no entry is
reported where the code uses it, and needs only `registry` to be complete. An entry that
nothing uses is reported in the registry, and needs only `usages`. An earlier draft had
one yes-or-no field for this, which would have withheld the first finding whenever any
source file failed. This rule is why a finding names its sets.

Collect can't read a flag name that the program builds at run time. It should return a
fact that says so, and the rule decides whether an unused entry can still be reported.

## Consequences

ADR 0050 rejected a project-wide rule stage, because it would change per-file execution,
watch cycles, and baselines, and would have to route findings to files. This decision
accepts that cost for worker rules and limits it. A rule names its files, the primary
location routes each finding, and the rest of the run is still per file. Built-in rules
don't get this stage, and `omnicaliber/stale-adr-reference` keeps its own.

A run can now report findings in files that the user didn't name. The run report needs a
place for checks that belong to no single file.

A small commit can start a large read. In the measurements for
[ADR 0062](0062-worker-protocol-2.md#measurements), one Python rule added about 0.6 seconds
for 2,010 files. A set of workflows costs almost nothing.

A hook doesn't pass deleted files. If a commit only deletes a file from a set, no input is
in the set and the rule is skipped. Run the whole project in CI.

pre-commit splits a very long list of files into several commands. Each one runs the rule,
so a finding can appear more than once. Our hook also offers only the file types that the
command line lints, so a project whose set has other files must change the hook's `files`.

A worker can still open files that aren't in its sets. The host can't see that, so a rule
that does it can be wrong in ways that the report doesn't show.

### Decisions to revisit

| Decision                                                      | Revisit when                                                                                |
| ------------------------------------------------------------- | ------------------------------------------------------------------------------------------- |
| Collect gets only document inputs. A rule parses YAML itself. | A second rule needs the same parser, or the records that the host already extracts.         |
| The whole set is collected on each run.                       | Collecting takes most of a hook's time. Cache each file's facts by digest, as PHPStan does. |
| The language server leaves these rules out.                   | Facts are cached, so an edit collects only one file.                                        |
| An unmatched pattern always fails.                            | A configuration is shared by projects that don't all have the files.                        |
| No model calls and no fixes.                                  | A rule needs one. Both need limits for work that covers many files.                         |
| Only worker rules can use sets.                               | A built-in rule would otherwise read files by itself.                                       |
