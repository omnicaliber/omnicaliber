---
documentation-type: explanation
title: Design choices and prior art
description: How OmniCaliber chooses among established approaches to linting and static analysis.
---

Every linter chooses how to represent inputs, execute rules, and report results.
These choices affect which checks are possible and how much they cost to maintain.

OmniCaliber is experimental. Its interfaces can change between revisions.
It applies linting concepts to documents and other artifacts beyond source code.
Established code linters remain useful for their specialized checks.

[Key concepts](/explanation/key-concepts/) shows how
rules use views, overlays, and workers to check a project.

## Dimensions of the design

The comparisons below concern specific design choices. Some tools directly
informed OmniCaliber. Others illustrate alternatives.

### Implementation language

We choose Rust for expected performance benefits, memory safety, and compiler-enforced static types.
Parsing and repeated analysis can benefit from native execution and control over memory allocation.
Rust provides that control without requiring a garbage collector.

Rust's ownership and type checks prevent classes of memory errors and data races in safe Rust code.
This reduces the defects that tests and reviewers must catch compared with manually managed memory in C or C++.
It does not prevent incorrect rule logic or guarantee correct results.
See [Rust's performance and reliability rationale](https://rust-lang.org/#why-rust).

Rust's static types also help maintain contracts for evidence and check results.
Enums distinguish result states, and exhaustive matching requires callers to
handle every variant. The compiler checks these contracts during normal builds.
Python annotations depend on a separate type checker and permit dynamically
typed code. We prefer mandatory compiler checks for the shared core.

[Ruff](https://docs.astral.sh/ruff/) demonstrates this language choice for a Python linter.
OmniCaliber shares parsing, source mappings, and analysis through a Rust core with language bindings.
Separate implementations in each host language would duplicate behavior.

Native builds and binding maintenance add packaging work.
Expected performance benefits still require measurements on our workloads, especially when extraction or remote model calls dominate execution time.

### Rule authoring

OmniCaliber rules use general-purpose code, as
[ESLint custom rules](https://eslint.org/docs/latest/extend/custom-rules) do.
Configuration selects rules, inputs, and parameters.

A specialized language, such as
[Semgrep patterns](https://docs.semgrep.dev/writing-rules/overview), can make common
checks shorter to write. We accept more rule code so authors can use ordinary
control flow and libraries. That code requires tests and review, even when an
agent writes it.

### Temporal logic in reading order

"Install the program" and "Check the installation" can both appear in a guide
in the wrong order. A search for the two headings would miss the problem.

The `omnicaliber/documentation` rule checks the order of sections in tutorials
and how-to guides when you enable `structure` and assign section headings to
`roles`. Prerequisites must come before actions. Results must follow the actions.
The rule uses the first qualifying content for each role. Two roles can share a section.

The same idea applies to a single word. For example, a reader can encounter
`FFT` before `fast Fourier transform (FFT)`. To check your Markdown files, put
this in `omnicaliber.json` and run `omnicaliber check guide.md`:

```json
{
  "rules": {
    "omnicaliber/acronym-expansion": {
      "severity": "error",
      "options": { "known": ["API", "CLI"] }
    }
  }
}
```

The [acronym rule](/reference/rules/#omnicaliberacronym-expansion)
checks each acronym separately. It reports a use before the first expansion
and a second expansion. The `known` list permits bare uses. It still checks for
repeated expansions. [Vale's conditional check](https://docs.vale.sh/checks/conditional)
also supports matching uses to definitions.

#### Write an ordering check

A rule classifies events in reading order. The Rust `ordering::Check` API
calls this sequence a trace. A subject identifies events that belong together,
such as a definition and uses of one term. Without a subject, events match
other events without a subject.

| Pattern           | Example                                   |
| ----------------- | ----------------------------------------- |
| Precedence        | Setup comes before teardown.              |
| Response          | A citation follows each claim.            |
| Existence         | The document contains a summary.          |
| Absence           | No draft marker remains after approval.   |
| Bounded existence | Each term has at most one definition.     |
| Within window     | At most three events occur in any second. |

A check can cover the whole trace, start at a boundary event, or stop before it.
Precedence and response can also limit the gap in bytes, milliseconds, or frames.
Run `cargo run --example ordering-metric` in the repository to see a transcript
check with a 30-second limit.

Python and TypeScript workers can use the native SDK to evaluate several checks
on one trace. This example reports a teardown that has no earlier setup:

```python
from omnicaliber import evaluate_ordering

events = [{"proposition": "teardown"}, {"proposition": "setup"}]
checks = [
    {
        "scope": "global",
        "pattern": {"kind": "precedence", "cause": "setup", "effect": "teardown"},
    }
]
(report,) = evaluate_ordering(events=events, complete=True, checks=checks)
# report == {"violations": [0], "inconclusive": []}
```

In TypeScript, import `evaluateOrdering` from the native package and call
`evaluateOrdering({ events, complete: true, checks })`. The standalone worker
package alone cannot run these helpers.

Keep the source location of each event. Use the returned indices to create
findings at those locations. A missing required occurrence has no index
(`None` in Python or `null` in TypeScript).

Set `complete` only when you have the whole scope. Report inconclusive
results separately. For example, a missing
timestamp can prevent a decision even when the text is complete.

### Extension execution

OmniCaliber runs worker plugins in separate processes, allowing workers to use
different language runtimes. ESLint loads custom rules within its host process.
Separate workers add serialization costs and retain operating-system permissions.
OmniCaliber sends many files to each process. Thus a run starts the language
runtime only a few times. Built-in rules and SDK rules have their own execution paths.

For a [sandboxed plugin](/how-to/sandboxed-plugin/), the CLI checks the downloaded WebAssembly files against the approved lock.
The digest of a WebAssembly file cannot identify native code that a compiler made from it.
Thus the host compiles the component in memory and uses it for all files in one run.
When the host process stops, it discards the native code.

Wasmtime compiles functions in parallel. This uses more CPU capacity at startup.
We [tested a Python plugin](https://github.com/omnicaliber/omnicaliber/blob/main/wasm-sandbox/README.md#fresh-cli-processes)
on a ten-core Apple M1 Max. The median time for five repeat checks decreased from 5.76 seconds to 0.93 seconds.
Each check started a new CLI process with the release files already in the cache.
Computers with fewer available cores can get a smaller improvement.

### Asynchronous work

Remote model calls require asynchronous execution, deadlines, cancellation, and
spending controls. OmniCaliber supplies these through host-managed decisions
and permits asynchronous work in workers.

[Pants rules](https://www.pantsbuild.org/2.33/docs/writing-plugins/the-rules-api/concepts)
inform this division of responsibility: authors write ordinary code while the
engine manages execution. Callers must handle partial results and charges when
remote work fails or stops.

### Relationships in content

OmniCaliber supplies named inputs and bounded relationship data. Rule code
performs comparisons and traversal.
[CodeQL](https://codeql.github.com/docs/codeql-overview/about-codeql/) separates
extracted facts from policy queries, a distinction we also use.

We have not adopted a general query language or database evaluator for the
current document checks. Rules work within the supplied scope and must report
incomplete results when it is insufficient.

### Computation dependencies

[Bazel Skyframe](https://bazel.build/reference/skyframe) explains why unregistered
reads can invalidate reuse. OmniCaliber retains requested inputs, source
identities, settings, and failures. Relationship checks rerun in full because
a change to a related input can change the result. This costs more than selective
incremental evaluation.

### Evidence

OmniCaliber anchors findings to immutable snapshots and keeps original evidence
distinct from derived text. A PDF finding, for example, may need a page region
as well as an extracted text range. Flattening the artifact into text would lose
that location. Retaining mappings and original data adds memory and adapter work.

### Result meaning

An empty findings list can mean that a check passed, failed, or never ran.
OmniCaliber reports findings, execution failures, and incomplete coverage
separately. Severity and confidence also have separate meanings, since a model
can be uncertain about a serious problem. Callers must handle these states.

## Content relationships and computation dependencies

A content relationship describes the material under review, such as a verification record that covers a requirement.
A computation dependency records an input that can change a check result.

Consider a rule that compares a code comment with the associated function.
An edit to the function can change the result even when the comment stays unchanged.
The check therefore depends on both inputs.
It does not need a general content graph to compare them.

A requirement-coverage check has another dependency: the inventory of possible verification records.
Finding one valid record can establish coverage for a requirement.
Finding none establishes absence only when the target is known and the inventory is complete.
A missing inventory must remain an incomplete check.

## Mistakes and failure modes we design around

The cited reports document defects and limitations that informed our design.
We did not independently reproduce the external defects. The safeguards below
reduce specific risks, but similar bugs remain possible in OmniCaliber.

### Configuration mechanisms that interact unpredictably

ESLint's maintainers described how configuration inheritance, `extends`, multiple
formats, and custom dependency resolution accumulated difficult interactions.
Each addition had a reason, but their combination became costly to change.
See the [configuration retrospective](https://eslint.org/blog/2022/08/new-config-system-part-1/).

OmniCaliber specifies precedence for ordered path overrides and validates their
options before checking inputs, including overrides that match no input.
Plugins use explicit manifest paths and rule selection.
Users can inspect the selected configuration, but must supply more explicit setup.

### Custom rules that are too difficult to adopt

Meta reports that the original Fixit lacked local rules and hierarchical
configuration needed by its monorepo. Adoption remained limited despite demand.
Fixit 2 added those capabilities. See the
[Fixit 2 retrospective](https://engineering.fb.com/2023/08/07/developer-tools/fixit-2-linter-meta/).

OmniCaliber can load project-owned workers through local manifests, so a custom
rule does not require a published package or a core release.
Authors still own the worker's dependencies, tests, and execution environment.

### Cached results that ignore related inputs

[ESLint issue 21219](https://github.com/eslint/eslint/issues/21219) reports stale
results when a dependency changes but the checked file does not.
The example changes an exported function from synchronous to asynchronous.
The unchanged caller passes with caching but fails without it.

OmniCaliber retains named input dependencies and performs full relationship
reruns. It does not persist relationship verdicts for reuse.
Full reruns cost more than selective reuse.
Undeclared worker reads remain outside the host's dependency tracking.

### Partial context treated as a complete document

[Axe issue 728](https://github.com/dequelabs/axe-core/issues/728) documents heading
errors when a check includes the header and footer but omits the main section.
An omitted level-2 heading makes the remaining level-1 and level-3 headings appear
to contain an invalid jump. Partial scope can also hide real violations.

OmniCaliber's shared heading capability requires the complete native heading
sequence. Partial heading coverage is an extraction error.
Heading suppressions apply after evaluation, and findings retain both heading
locations so readers can inspect the comparison.

### Missing graph edges turned into false findings

[Checkov issue 7727](https://github.com/bridgecrewio/checkov/issues/7727) reports a
false positive when a counted Terraform resource loses its relationship edge.
A rule can be correct while the graph that supplies its evidence is wrong.

OmniCaliber's managed inventory rejects duplicate node IDs and retains invalid
links as failed target outcomes. Affected targets cannot support absence claims.
Graph tests cover invalid links, partial scopes, and resource limits.
Providers must still supply correct relationships and accurate completeness
information. Valid endpoints alone cannot prove that a relationship is true.

### Locations that point into the wrong representation

[Spectral issue 608](https://github.com/stoplightio/spectral/issues/608) describes
paths into a resolved document that differ from paths into the original input.
[Nushell's position fix](https://github.com/nushell/nushell/pull/14002) addresses
another location error: confusing byte offsets and character indices after
non-ASCII text.

OmniCaliber keeps original evidence distinct from derived analysis coordinates.
Mappings retain their precision, and unsupported mappings remain explicit.
The language server converts internal UTF-8 spans to the negotiated position
encoding at one boundary. Adapters still need format-specific mapping tests.

### Automatic fixes that change meaning

[Ruff 0.1.0](https://astral.sh/blog/ruff-v0.1.0) stopped applying unsafe fixes by
default. Its example replaces selecting the first item from a constructed list
with advancing an iterator.
The replacement changes the exception raised for an empty collection, which can
break error handling even though it satisfies the lint rule.

OmniCaliber separates safe, unsafe, and display-only fixes.
Unsafe application requires explicit opt-in. Model-generated suggestions remain
display-only, including when validation succeeds.
The fix engine checks edit conflicts and rechecks changed content.
Removing a finding does not establish that an edit preserves meaning.

### Review or cleanup that changes the acceptance decision

[Insta 1.43.0](https://github.com/mitsuhiko/insta/blob/1.43.1/CHANGELOG.md#1430)
fixed a case where automatic cleanup let tests pass with new pending snapshots.
The release stopped that cleanup from removing pending snapshots.

OmniCaliber's `baseline-diff` reads two baselines without accepting findings or
writing either input. A removed acceptance does not mean that the defect was
fixed. Errors and uncertain correspondence remain visible.

<!-- TODO(release:0.13.0): Verify that the rule summary shipped. -->

**Unreleased.** To try the rule summary, [build the CLI from `main`](/how-to/build-cli/).

Run `omnicaliber baseline-diff old.json new.json`. Start with the count of
affected files for each rule. Go to the first group for that rule to see
the evidence. If the stored rule identity changed, check the rule settings
and the worker code. The identity alone cannot tell you which changed.

A file without findings has no entry in a new baseline. Thus, a baseline
does not give you a list of all the files that the CLI checked.
`baseline-diff` shows changes to the scope of a rule only for files that
have entries in both baselines.

Baseline comparison also needs tests for files present on only one side.
[detect-secrets 1.0.3](https://github.com/Yelp/detect-secrets/blob/v1.5.0/CHANGELOG.md#v103)
fixed subtraction for non-overlapping file sets.
OmniCaliber tests empty and disjoint baselines explicitly, including additions
and removals when one side contains no findings.

## Compatibility limits design changes

Compatibility affects which changes an established project can make at an acceptable cost.
ESLint documented this cost when its version 9 rule API changed to prepare for language plugins.
Existing plugins required updates, and ESLint supplied compatibility utilities.
See the [ESLint announcement](https://eslint.org/blog/2024/05/eslint-compatibility-utilities/).

OmniCaliber currently permits breaking changes and updates callers together.
This freedom reduces compatibility work, but users accept interface changes and a less mature ecosystem.

## When another approach fits better

A specialized code analyzer can provide deeper language analysis than OmniCaliber.
A direct model review can require less setup for a one-time task.
Comparisons need to measure total cost, including rule authoring, extraction,
worker startup, model calls, and repeated runs.

Read [check results and their limits](/explanation/check-results/) for the result model.
The [integration reference](/reference/integrations/) describes available execution environments.
The [project documents](/reference/project-documents/) page describes the documentation available in this repository.
