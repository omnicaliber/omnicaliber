---
status: accepted
date: 2026-12-12
visibility: public
---

# 0059: Declare when a rule's result depends on other files

## Context

Each rule declares a locality, the file contents that can change its result.
The only values were `Occurrence` and `Document`. `Document` says that no file
but the checked one matters, yet five rules that declared it use other files:
`omnicaliber/sync`, `omnicaliber/sync-consistency`,
`omnicaliber/references-exist`, `omnicaliber/stale-adr-reference`, and
`omnicaliber/image-alt-jev`. The last one checks a website capture's JSON file and
judges the image files beside it.

A sixth depends on other files without reading them.
`omnicaliber/unused-suppression` reports a directive that hid nothing. When a
linked file changes, `omnicaliber/sync` can stop reporting a finding, and the
directive that hid it becomes unused.

No wrong result is known. The incremental runner used locality only to count
rules, and it reruns `Document` rules in full. A later cache or scheduler that
trusted `Document` would return a stale result.
internal/587
asks for the boundary before that work starts.

## Comparable tools

Checked on 2026-12-12 against each tool's documentation and, where the source is
public, its default branch.

| Tool                                                                                                                                                                                    | How a rule says it needs other files                                                                                                          | What the declaration does                                                                                                                                                                                                             |
| --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Semgrep](https://docs.semgrep.dev/semgrep-code/semgrep-pro-engine-intro)                                                                                                               | `interfile: true` in the rule's `options`. Cross-file analysis is a separate proprietary engine; Community Edition checks one file at a time. | Cross-file analysis runs on full scans, not on pull request scans. A scan that runs out of memory or time falls back to single-file analysis.                                                                                         |
| [Android Lint](https://android.googlesource.com/platform/tools/base/+/refs/heads/mirror-goog-studio-main/lint/libs/lint-api/src/main/java/com/android/tools/lint/detector/api/Scope.kt) | A `Scope` set on each issue, such as `JAVA_FILE` for one file or `ALL_JAVA_FILES` for all of them.                                            | Issues with a single-file scope can be checked incrementally while a file is edited.                                                                                                                                                  |
| [Biome](https://biomejs.dev/linter/domains/)                                                                                                                                            | Membership in the `project` or `types` rule domain.                                                                                           | Enabling such a rule makes the [scanner](https://biomejs.dev/internals/architecture/) index the whole project.                                                                                                                        |
| [Oxlint](https://oxc.rs/docs/guide/usage/linter/multi-file-analysis)                                                                                                                    | Nothing on the rule. The `import` plugin turns on the module graph.                                                                           | The [language server](https://github.com/oxc-project/oxc/blob/main/apps/oxlint/src/lsp/server_linter.rs) uses the same plugin check.                                                                                                  |
| [typescript-eslint](https://github.com/typescript-eslint/typescript-eslint/blob/main/packages/eslint-plugin/rules.d.ts)                                                                 | `requiresTypeChecking`, "only used for documentation purposes".                                                                               | Nothing. Its [FAQ](https://typescript-eslint.io/troubleshooting/faqs/eslint) advises against ESLint's `--cache`, which [doesn't track dependencies between files](https://eslint.org/docs/latest/use/command-line-interface#--cache). |
| [golangci-lint](https://github.com/golangci/golangci-lint/blob/main/pkg/goanalysis/linter.go)                                                                                           | A load mode on each linter, up to `LoadModeWholeProgram`.                                                                                     | It decides what to load. The [issue cache](https://github.com/golangci/golangci-lint/blob/main/pkg/goanalysis/runners_cache.go) ignores it and keys every package by the hash of all its dependencies.                                |
| [RuboCop](https://github.com/rubocop/rubocop/blob/master/lib/rubocop/cop/base.rb)                                                                                                       | A cop can override `external_dependency_checksum`. The default is `nil`.                                                                      | The checksum is part of the result cache key.                                                                                                                                                                                         |

### Tools that name a subset of files

A rule that depends on other files rarely depends on all of them. Build tools
and two linters narrow the set. Checked on 2026-12-12.

| Tool                                                                                                                | How the subset is named                                                                                                                                                                    | Effect                                                                                              |
| ------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------- |
| [Nx](https://nx.dev/docs/reference/inputs)                                                                          | Glob patterns in a task's `inputs`, reusable as named inputs.                                                                                                                              | Only those files enter the task's cache key.                                                        |
| [Turborepo](https://turborepo.com/docs/reference/configuration)                                                     | Glob patterns in a task's `inputs`.                                                                                                                                                        | They form the cache key. With `watchUsingTaskInputs`, a change outside them doesn't rerun the task. |
| [Bazel](https://bazel.build/concepts/dependencies)                                                                  | Labels or `glob()` in a BUILD file.                                                                                                                                                        | Declared dependencies must include every actual one, and extra ones cost rebuilds.                  |
| [Pants](https://www.pantsbuild.org/stable/docs/using-pants/key-concepts/targets-and-build-files)                    | Inferred from imports, with explicit `dependencies` for the rest. A [custom linter](https://www.pantsbuild.org/stable/reference/targets/code_quality_tool) lists `execution_dependencies`. | The tool runs in a sandbox that holds those files.                                                  |
| [Roslyn](https://github.com/dotnet/roslyn/blob/main/docs/analyzers/Using%20Additional%20Files.md)                   | The project file lists `AdditionalFiles`. A [generator](https://github.com/dotnet/roslyn/blob/main/docs/features/incremental-generators.md) filters them by path.                          | Analyzers read only the files that the project lists.                                               |
| [rubocop-rails](https://github.com/rubocop/rubocop-rails/blob/master/lib/rubocop/cop/mixin/active_record_helper.rb) | Code that hashes the one file it needs, `db/schema.rb`.                                                                                                                                    | The hash is part of the result cache key.                                                           |

OmniCaliber already narrows the files, in three ways. A sync directive names its
target, so the rule reads only linked files, at most 32 for each checked file.
The `project` configuration names the roots that the reference rules can see.
Worker configuration names `sources`.

### Mistakes to avoid

The build tools document how dependency declarations go wrong. Each of these
would also affect a cache of rule results.

| Mistake                                          | What happens                                                                                                                                                                                                                      | What we do                                                                                                                                                          |
| ------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Reading a file without declaring it              | [Nx](https://nx.dev/docs/features/ci-features/sandboxing) serves a stale result, and the cause is hard to trace. [Bazel](https://bazel.build/docs/sandboxing) believes the build is up to date. Both added sandboxes to catch it. | Registration rejects a narrow declaration, and a stage that declares no other files can't reach them. Worker reads can't be checked, so worker rules are `Project`. |
| Writing the pattern too narrowly                 | Nx warns that a tight glob over another task's outputs [causes false cache hits](https://nx.dev/docs/reference/inputs) when those outputs change.                                                                                 | No patterns in rule definitions. A cache should use the files that a run recorded.                                                                                  |
| Writing the pattern too broadly                  | Nx notes that `{workspaceRoot}/**` changes a task's inputs whenever any ignored file changes. Bazel warns that [redundant dependencies slow builds](https://bazel.build/concepts/dependencies).                                   | Declare `Project` only when a rule needs it. The source-comment rules stay `Document`.                                                                              |
| Tracking file contents but not which files exist | Bazel tracks [directory listings](https://bazel.build/reference/skyframe) separately from contents, because a new file can match an unchanged glob.                                                                               | A cache must also record files that were looked for and not found.                                                                                                  |
| Letting a file change during the run             | Bazel [can upload invalid results](https://bazel.build/remote/caching) to its remote cache.                                                                                                                                       | The source stage reads each target once per run and records the digest of what it read.                                                                             |
| Replacing the defaults by declaring something    | Setting `inputs` in [Turborepo](https://turborepo.com/docs/reference/configuration) drops its default handling of `.gitignore` unless the list includes `$TURBO_DEFAULT$`.                                                        | Locality only widens. A `Project` rule still depends on the checked file.                                                                                           |
| Caching inputs that aren't files                 | Pants warns that a [cached download](https://www.pantsbuild.org/stable/docs/writing-plugins/the-rules-api/file-system) never checks the server again.                                                                             | Locality makes no claim about URLs, models, or the clock. A cache must handle them separately.                                                                      |

## Options

**A `Project` locality that the rule declares.** It's a small change, but a
wrong declaration stays invisible until something caches by it. That is how the
six rules above got the wrong value.

**Derive locality from the execution stage.** A rule's stage fixes what the host
gives it, so nobody could declare it wrongly. The stage can't tell `Occurrence`
from `Document`, and a rule can have a dependency that its stage doesn't show.

**A `Project` locality that the stage checks.** The rule declares its locality,
and registration rejects one that is too narrow for the stage.

**Name each rule's files instead, with glob patterns or a list.** Nx's `inputs`
are the closest model. A cache needs this to decide what to invalidate. A
pattern in the rule definition doesn't fit the current rules, because a sync
directive can link any file in the checkout and the reference roots differ
between projects. A pattern also has to cover every file that the rule reads, or
results go stale. Reports already record the linked files that each source rule
read, which is exact but known only after the run. No cache uses either yet.

## Decision

Add `Project` and check it against the stage.

- `Locality` has three values. `Occurrence` depends on a match and its
  surrounding text, `Document` on the checked file, and `Project` on other files
  too. There is no default, so every definition states one.
- Every execution stage states whether it gives its rules other files'
  contents, or results that depend on them. The linked-source stages, the
  project-relationships stage, the website-capture stage, and the suppression
  finalizer do.
- Registration and configuration reject a rule in such a stage unless it
  declares `Project`. A rule may always declare a wider locality than its stage
  requires.
- A stage that doesn't read other files can't reach them. The source-comment
  rules `omnicaliber/todo-date`, `omnicaliber/todo-issue`, and
  `omnicaliber/todo-world-claim` move to new source-file stages that receive no
  linked-file reader, so they stay `Document`. The asynchronous Markdown stage
  no longer receives project relationships.
- Worker rules are always `Project`. A worker is a trusted local process that
  can open any file, and the host can't see what it reads. A manifest field that
  narrows this would be an unchecked claim.
- The incremental runner rejects rules that need a project or linked files, as
  it did before, and reruns any other `Project` rule in full. It reuses only
  `Occurrence` judgments.
- The catalog, `describe`, `--explain`, the MCP server, and the rule reference
  show locality.

From Semgrep and Android Lint we take a declaration on each rule, made before
the run. From golangci-lint we take the conservative treatment of anything
undeclared. From ESLint and typescript-eslint we take the failure to avoid: a
flag that only documents, beside a cache that ignores it.

We reject these parts:

- Semgrep's separate engine, and its fallback to single-file analysis. A rule
  that can't see the files it needs must report an error, not a narrower result
  that looks complete.
- Android Lint's scopes for each file type. `Analysis` already names the input
  format.
- Biome's and Oxlint's grouping by domain or plugin. Neither marks the
  dependency on the rule itself, and grouping is a selection concern.
- RuboCop's `nil` default, which silently means "no other files".

## Consequences

A rule that starts reading other files must change its stage, and it then fails
to register until it declares `Project`.

Locality covers files only. A model, a URL, an issue tracker, or today's date
can change a `Document` rule's result, and the rule's options, the base revision,
and the configured extractors can too. A cache must key on those separately, so
locality alone never permits reuse.

`Project` says that another file can matter. It doesn't say which one, and it
doesn't make a run read the whole project. A cache that reuses `Project` results
needs the files behind each one, and must rerun those rules until it has them.
The likely source is what each run already knows: linked files by content
digest, the inventory for the reference rules, and the configured `sources` for
workers that declare their inputs. It must also record files that were looked
for and not found, because creating one can change the result.

`omnicaliber/unused-suppression` is `Project` even when no other selected rule
is. A future scheduler could narrow it to the widest locality in the selection.

The check trusts Rust rule authors not to open files from inside an evaluator.
The [rules specification](../requirements/rules.md#rule-locality-and-incremental-execution)
describes the behavior. This extends
[ADR 0047](0047-self-contained-rule-definitions.md), and it doesn't change how
[ADR 0050](0050-host-assembled-project-relationships.md) or
[ADR 0052](0052-linked-source-stage.md) supply other files.
