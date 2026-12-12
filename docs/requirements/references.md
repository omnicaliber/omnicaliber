---
visibility: public
---

# Cross-artifact references

## Scope

The Rust reference service checks whether local file references and configured
symbolic references resolve to unique targets in a declared project inventory.
The CLI can build inventories from local project roots. Rules can reuse the
index or supply a custom resolver through `ReferenceResolver`.

Markdown parsing only resolves reference labels to destinations. It does not
check whether those destinations exist. `omnicaliber/references-exist` is an
ordinary, opt-in rule that checks them against the inventory, including targets
outside the files selected for linting.

## Inventory and resolution

- An inventory shall declare named project scopes and whether each scope is
  complete. Targets shall carry a project, a canonical project-relative path,
  and a nonempty revision supplied by the caller. Revisions record provenance;
  the service shall not verify revision labels against Git or content hashes.
- Building an index shall reject duplicate project names, reference type names,
  and paths within a project, undeclared target projects, noncanonical paths,
  and invalid reference type regexes. Each regex shall contain a named `id` capture.
- Definitions shall map identifiers to targets. Duplicate identifiers shall
  remain visible as multiple candidates, in project-relative path order.
- Resolution shall distinguish `Resolved`, `Missing`, `Ambiguous`, and
  `Unavailable`. Only a complete scope can establish absence or uniqueness.
  Missing or incomplete projects shall produce `Unavailable`, even when an
  indexed candidate exists.
- Bare symbolic references shall use the referring target's project. An
  explicit project qualification shall select only that project. Resolution
  shall not search unrelated projects as a fallback.
- The index shall perform no filesystem or network access. Callers shall build
  a new index when their inventory changes. It shall not silently refresh
  targets while checks run.

## Rule-defined reference types

A path-based reference type shall contain a unique name, a regex for reference occurrences,
a regex over target paths for definitions, and an `inline_code` flag. Both
patterns shall capture `id`; the reference pattern may capture `project`.
Identifiers shall compare exactly, including case and leading zeros.
Occurrences or definitions with no nonempty identifier are not usable;
index construction shall reject such matched definitions, and extraction shall
skip such reference matches.

The engine shall provide no built-in symbolic naming conventions. ADRs,
requirements, tickets, and other identifier schemes belong to rules or project
configuration. The [example configuration](../../examples/reference-types.json)
defines this project's ADR convention explicitly; no ADR regex or filename
layout shall be embedded in production Rust code.

`ReferencePattern::new(name, pattern, inline_code)` shall compile a rule-defined
reference type independently of any inventory or definition strategy. Its
`extract` method shall return typed occurrences with original source spans.
Rules may resolve those occurrences using any `ReferenceResolver`, including
resolvers that do not use file paths. `ReferenceType` shall configure the
built-in path-based strategy by pairing a pattern with a definition regex.

Extraction shall inspect literal source spelling in Markdown text nodes and,
when configured, inline code. It shall exclude fenced and indented code blocks,
raw HTML, and link destinations from symbolic matching. It shall not join
matches across Markdown nodes or decode entities before symbolic matching.
Each occurrence shall retain its original half-open UTF-8 byte span. Link
labels may contain symbolic references independently of their destinations.

## File references

- Markdown links and images, including effective reference-style links, shall
  supply decoded destinations. Diagnostics shall anchor to the full link or
  image source envelope.
- Paths shall resolve relative to the referring file. A leading `/` shall mean
  the project root. `.` and `..` shall normalize lexically; escaping the root
  shall produce a missing-target finding. Backslashes are unsupported.
- Percent escapes shall decode as UTF-8. Invalid escapes or invalid UTF-8 shall
  produce `Unavailable`. Queries shall not change the target file.
- External URL schemes and protocol-relative URLs shall be outside extraction.
  There shall be no network request or external URL availability claim.
- A nonempty fragment on an existing file shall produce `Unavailable` because
  the built-in resolver does not validate fragment identifiers. A missing file
  shall still produce `Missing`. Empty destinations shall refer to the source
  file, and an empty fragment shall require only file existence.

## Findings and completeness

`check_references` shall accept the calling rule's stable ID, extracted
occurrences, and any `ReferenceResolver`. Findings and suppressions shall use
that rule ID. `omnicaliber/references-exist`, defined in `rules-standard`, shall
apply it to the [reference overlay](#reference-overlay) with the host's
resolver. Missing and ambiguous references shall produce findings,
with finding codes `missing` and `ambiguous`. Ambiguous diagnostics shall list all
candidate paths and revisions. Passing references shall produce no finding.

Unavailable resolution and invalid source spans shall produce execution failures.
Other completed findings shall remain reportable. Inline suppressions shall
apply to findings, but shall not turn unavailable resolution into a clean
check. The CLI shall support baselines for these findings through its existing
finding-management pipeline.

## CLI project inputs

`--project FILE.json` shall load the project inputs that supply the inventory.
It does not select a rule. The configuration enables
`omnicaliber/references-exist` like any other rule, and `--rule` narrows the
enabled rules. The project input file shall reject unknown fields. Example:

```json
{
  "projects": [
    { "name": "local", "root": ".", "revision": "working-tree" },
    { "name": "platform", "root": "../platform", "revision": "commit-abc" }
  ]
}
```

Roots shall resolve relative to the project input file. The caller supplies
revision labels and is responsible for their accuracy. Each root shall be a
directory. The loader shall inventory all regular files recursively, except
entries named `.git`. Git ignore rules shall not filter targets unless the
project sets `"gitignore": true`. Then paths ignored by `.gitignore` files inside
the root are left out of the inventory. Ignore files in parent directories, global
excludes, and `.git/info/exclude` shall not apply, so every checkout of the same
tree has the same inventory. Unreadable roots or entries, symlinks, other
nonregular files, and overlapping roots that remain in the inventory shall
fail the run with exit code 2. These failures shall not yield a partial inventory
marked complete. The loader records observed filesystem membership; it does
not provide an atomic filesystem snapshot or prevent concurrent file changes.

An optional `reference_types` array shall register explicit symbolic types.
An omitted or empty array shall retain only file-reference checking. Each type shall
use the fields `name`, `references`, `definitions`, and optional `inline_code`,
which defaults to true.

Named input files shall belong to one declared project. `--project` shall
reject stdin. A selected `omnicaliber/references-exist` shall report an
execution failure for stdin or another input outside the projects. Targets need not themselves
be selected for linting. The CLI shall build the index once, then merge
reference findings with other findings in source-offset and rule-ID order.
Exit codes shall remain 0 for clean checks, 1 for findings, and 2 for incomplete
execution or invalid inputs. Baseline generation shall not succeed when a
reference check is incomplete.

## Relationship overlay

The host shall build an immutable `RelationshipGraph` over snapshot-qualified
`NodeRef` endpoints. Repeated edges shall retain their kind and optional source
anchor, including edges with identical anchors.

`neighbors` shall return one entry per matching edge in the requested direction.
Parallel edges shall therefore repeat the same node. Result order is unspecified;
a registered node without matching edges shall return an empty vector.
An unregistered node shall produce `RelationshipError::MissingTarget`.

`chain_head` shall follow the requested edge kind and direction to a terminal
node. At each hop, parallel edges to the same neighbor shall count as one
successor. More than one distinct neighbor shall produce `RelationshipError::Ambiguous`,
even if the branches later converge. Revisiting a node, including a self-loop,
shall produce `RelationshipError::Cycle`. A missing starting node shall produce
`RelationshipError::MissingTarget`; a starting node with no matching edges shall return itself.
These rules apply in both directions and at every hop of a chain.

Both selector forms shall reject an unregistered target with
`RelationshipError::MissingTarget` before returning a `ResolvedContext`, even
when the graph is marked complete. Registration shall match the full `NodeRef`
identity, including project, path, revision, and optional fragment. A missing-target
diagnostic shall identify all of these components. Queries shall not register
targets or extend the inventory.

The host shall register all query targets, including isolated nodes, through
`builder.node` or edge endpoints. The host shall mark the graph complete only
when the inputs required by the selector's dependency scope have been accounted
for. The graph-wide completeness flag does not establish membership or plan the
selector's scope automatically.

`RelationshipGraph::edges` shall list every edge of one kind in insertion
order, with its source, target, and anchor. Parallel edges shall each appear.

The overlay is data. It shall not build findings or name a rule. A rule built on
it, such as `omnicaliber/stale-adr-reference` in `rules-standard`, owns its
identity and findings.

Declared `ChainHead` selectors shall use the same traversal semantics. The
stale-ADR rule shall report each reference occurrence at its own anchor,
including when parallel supersession edges lead to the current ADR. Its
`stale_references` evaluator shall pair each finding with its referrer
`NodeRef`, because a finding span is relative to the referrer's snapshot.
Results shall be ordered by referrer, then by finding order.

[Implementation](../../src/relationships.rs) and
[behavior tests](../../tests/relationships.rs) cover repeated edges with identical
and distinct anchors, neighbor multiplicity, multi-hop chains, forks, cycles,
self-loops, and preserved reference occurrences.
Unit tests in `rules-standard/src/evaluation/supersession.rs` cover the rule's
findings. The
[relationship-graph example](../../examples/relationship-graph.rs) runs the
stale-reference evaluator and an absence check over synthetic documents. The
absence check reports an uncovered requirement only in a complete scope and
treats it as inconclusive otherwise. The overlay follows
[ADR 0016](../decisions/0016-relationship-overlay.md) and
[ADR 0022](../decisions/0022-relationship-check-contract.md).

## Project relationships

Project inputs may declare whole supersession among records of one conceptual
type ([ADR 0050](../decisions/0050-host-assembled-project-relationships.md)):

```json
"supersession": {
  "type": "genre/adr@1",
  "field": "superseded_by",
  "reference_type": "adr"
}
```

The host shall assign the type to inventoried Markdown files (`.md` or
`.markdown`) only with the configuration's deterministic facet signals:
front-matter `type:`, then path globs relative to the configuration directory,
then filenames. A model shall not decide membership. Loading shall fail with
exit code 2 for a reserved or wildcard type, or when no configured signal in the
type's namespace assigns the type.

For each record, the host shall read the top-level front-matter field. A string
is used as written. An unquoted number keeps its source spelling, so `0050`
stays `0050`. The value shall resolve as an identifier of the named reference
type to exactly one record of the declared type, which supersedes the record
that declares it. Invalid front matter, another value kind, and a value that
names no record, several records, or a file of another type shall record an
error against the declaring record and add no edge. An absent field adds no
edge. Partial supersession stays in prose.

A configuration's top-level `project` key names a project inputs file relative
to the configuration directory. The CLI loads it when `--project` is not given,
and the MCP server loads it too.

The host shall supply the inventory, each referring Markdown document's target
inside a declared project, the resolver, and the supersession edges. Core shall
extract the document's [reference overlay](#reference-overlay) and pass all of
them to rules as a `ProjectRelationships` service
([ADR 0055](../decisions/0055-core-owned-format-views.md)). Rules read it through the
`ProjectRelationships` executor stage, which shares the document's suppressions.
The service is an asynchronous host capability, so these rules declare
`requires_provider`. Synchronous entry points reject them. The LSP server
[leaves them out and says so](lsp.md#rules-that-need-a-service), with the
other rules that need an asynchronous service. An asynchronous run without the service, or with a
document outside the projects, shall report an execution failure for each
selected rule.

`omnicaliber/stale-adr-reference` shall build a relationship graph from the
supersession edges and one reference edge per reference that resolves to a
record, anchored at the reference. A file reference resolves without its
fragment. A reference that resolves to the referring document itself, such as a
same-page anchor, adds no edge. It shall then run `stale_references`. A
reference shall be an execution failure instead of a finding when its chain head
carries a record error, when its resolution is unavailable, or when it is
ambiguous among candidates that include a record. A record error surfaces only
through references that reach the record. Without a supersession declaration
the rule shall report an execution failure. The stale check is a presence rule,
so it does not consult graph completeness.

`omnicaliber.json5` names `omnicaliber-project.json` as its project inputs, so
self-lint and ad-hoc CLI runs both supply the service. It assigns `genre/adr@1` to numbered files in
`docs/decisions/` and disables the rule for that directory. Landed records are
append-only, a superseding record links what it replaces, and the index lists
every record. Its front-matter schema requires `status: superseded` exactly when
`superseded_by` is present.
[CLI tests](../../omnicaliber-cli/tests/supersession.rs) cover chains, link
forms, self-links, ambiguity, declared types, suppressions, record errors,
cycles, missing context, configured inputs, and `gitignore`.

## Comparison sources and design choices

- [eslint-plugin-import's resolver contract](https://github.com/import-js/eslint-plugin-import/blob/main/resolvers/README.md)
  passes the reference, referring file, and configuration to a resolver. Its
  first successful resolver wins. We use referring-artifact context and a
  resolver interface, but preserve ambiguous candidates within an inventory
  instead of picking whichever definition was discovered first.
- [Sphinx Intersphinx](https://www.sphinx-doc.org/en/master/usage/extensions/intersphinx.html)
  maps symbolic names through inventories, supports named external projects,
  and can load inventories locally. This motivates explicit project namespaces
  and separation of inventory construction from checking. We do not yet import
  Sphinx inventories or fetch remote inventories.
- [Antora resource IDs](https://docs.antora.org/antora/latest/page/resource-id/)
  separate resource identity from published URLs and reject duplicate resource
  identities. Its
  [coordinates](https://docs.antora.org/antora/latest/page/resource-id-coordinates/)
  include component and version. We keep project identity and revision
  provenance, while reporting duplicate symbolic definitions at their uses.
- [remark-validate-links](https://github.com/remarkjs/remark-validate-links)
  checks local files and headings and leaves external URLs and undefined
  Markdown references to other checks. We similarly state the scope of file
  checking. Fragment validation remains explicitly unavailable here.

Pattern extraction and resolver selection belong to the calling rule. The
engine supplies reusable matching, indexing, and diagnostic machinery.
These are design references, not claims of API compatibility.

## Reference overlay

The reference overlay shall hold the reference occurrences that an artifact
adapter extracted from one snapshot, each with its `ReferenceKind` and original
span, together with that snapshot's identity. It shall be data only, under the
same boundary as the claim, relationship, and facet overlays, and shall perform
no resolution. Rules shall resolve its occurrences with the host's resolver.
The `ProjectRelationships` stage shall report an execution failure instead of
running a rule when the overlay's snapshot differs from the evaluated document.

Two adapters shall produce overlays:

- A Markdown view: links, images, and the configured symbolic reference types,
  extracted with `ReferenceIndex::extract`.
- Code comment bodies: `execution::comments::lint` with `CommentReferences`
  extracts each comment body as Markdown, plus Rustdoc-style intra-doc links in
  documentation comments. That run's selected rules come from its
  configuration, so the caller enables `omnicaliber/references-exist` there.

Other formats shall produce no overlay. `omnicaliber/references-exist` declares
Markdown-structure analysis, so selecting it for another format shall fail
validation, naming the rule.

## Acceptance cases and evidence

With the example ADR type configured, `ADR-0001` resolves to `docs/decisions/0001-storage.md` even when that file is
not linted. A second `0001-*.md` makes the reference ambiguous. A reference to
`platform:ADR-0002` searches only `platform`; an unavailable platform scope
fails the check. A Unicode prefix shall not corrupt the occurrence's byte span.
Code-block examples shall not create references. Removing a target shall
produce a missing finding on the next run with a rebuilt inventory.

[Resolver](../../src/references.rs), [overlay](../../src/references/overlay.rs),
[rule](../../rules-standard/src/references_exist.rs), [CLI inventory loader](../../omnicaliber-cli/src/reference_inputs.rs),
[CLI integration](../../omnicaliber-cli/src/main.rs), and [tests](../../omnicaliber-cli/tests/references.rs).

## Someday

Fragment indexes, explicit IDs in frontmatter, remote inventory import/export,
SDK bindings, and selective incremental rechecks are outside the
current contract. Conservative relationship reruns follow the [execution contract](rules.md#relationship-execution-and-reruns). The service supports custom resolvers without prescribing
these implementations.

## Composition boundaries

`extract_references` shall extract Markdown links and caller-supplied symbolic
patterns without requiring an inventory index. Reference policy shall be
available through `rules::references::check_references`.
`ReferenceIndex::extract` shall apply the configured patterns. Extraction and
policy shall preserve the resolution and suppression semantics above.

## Explicit inventory coverage

The [inventory reader](../../src/relationships/inventory.rs) supplies bounded
snapshot-local graph facts under the [named-input contract](rules.md#managed-inventory-inputs).
Its initial producer covers verification-to-requirement links. Custom kinds use
an explicitly authorized namespace; `core.covers` uses the same direction.
Other core kinds require producers with their corresponding endpoint contracts.
The existing overlay and its chain selectors retain their separate APIs.

Kind identifiers match `[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)+` and contain at most
128 ASCII bytes. Declarations compare semantic revision, endpoint roles,
attribute schema, assertion shape, and coverage contract. Conflicts fail before
worker evaluation. The explicit inventory is the entire eligibility scope for
this producer; it does not discover external records or infer inverse edges.

## Draft

### Managed relationship vocabulary and scope

Specified in [ADR 0042](../decisions/0042-managed-relationship-inputs.md), driven by
internal/168. These requirements
extend the [implemented inventory producer](#explicit-inventory-coverage) to
broader producer and cross-scope contracts. The overlay contract above also
remains current.

A kind identifier shall match `[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)+` and contain
at most 128 ASCII bytes. The host shall reserve `core` and register the following
kinds. No automatic inverse or transitive edges shall be inferred.

| Kind              | Assertion direction                       | Evidence and absence scope                                                                                                                                                     |
| ----------------- | ----------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `core.references` | Referring occurrence to referenced target | Preserve each occurrence and its resolution evidence. Absence needs complete extraction of eligible occurrences in the declared referring scope.                               |
| `core.supersedes` | Replacement to replaced record            | Preserve the replacement's explicit assertion. A unique current head needs complete incoming-supersession coverage over the declared inventory, not only known outgoing edges. |
| `core.covers`     | Covering record to covered requirement    | Preserve the coverage assertion and both endpoints. An uncovered requirement needs a registered target and complete discovery and extraction of eligible covering records.     |

Providers shall declare an owned namespace, semantic revision, emitted kinds,
endpoint eligibility, assertion evidence, and coverage obligations. Namespace
ownership shall be explicit in host configuration; reverse-DNS naming alone shall
not prove ownership. Provider kinds require no core enumeration. Core-kind
producers shall conform to the table above. Several producers may contribute to a
kind when the host explicitly selects them and their declarations match. The host
shall reject conflicting declarations, unregistered kinds, and unsupported
semantic revisions before evaluation. An unselected producer shall not silently
expand the claimed scope.

Declarations for the same kind shall agree exactly on semantic revision, endpoint
roles, attribute schema structure, assertion-evidence shape, and coverage contract
ID. Schema declarations shall compare structurally; hashing is an implementation
choice. Different producer
implementation identities may implement the same declaration; any declaration
mismatch shall fail preflight. This is structural comparison, not semantic proof.
Producer meaning and coverage assertions remain trusted contracts. Evidence
bindings establish provenance, not the truth of an attribute or relationship.

The first implementation shall use one host-owned JSON inventory reader and a
per-run declaration table. It shall accept explicitly supplied records and links;
coverage shall mean coverage of eligible records in that declared inventory.
It shall not claim exhaustive repository discovery or verify real-world approval.
Third-party execution protocols and generalized semantic contract validation are
outside this increment.

Each edge occurrence shall retain producer identity and input-qualified assertion
evidence. Each endpoint shall bind its `ArtifactRef` and optional snapshot-local node
to a captured original and analysis representation. Caller revision labels alone
shall not establish content equality. Invalid endpoint or assertion evidence
shall remain an error; valid siblings shall survive.

Coverage shall identify the declared inventory, query scope, relevant kinds,
selected producers, exclusions, and extraction failures or omissions. A producer
shall claim completeness only for its eligibility contract. The host shall combine
all producers required by a check; one producer's success cannot establish whole
scope completeness. A scope enum or graph-wide boolean alone shall not certify it.
Absence shall require a registered target and sufficient coverage for that exact
query. Explicit exclusions narrow the claim and shall appear in the result.
A cross-scope endpoint shall require a separately captured, registered target;
unresolved boundaries shall leave the affected query incomplete.

The host shall retain missing-target errors and inconclusive targets independently
of findings. Observed edges may support presence in incomplete scopes. Claims of
uniqueness or a final chain head shall require coverage beyond observed presence.

## Citation integrity

`rules::citation_integrity::check` shall check author-named sources through an
explicit Rust API. [The manifest example](../../examples/citation_integrity.rs)
provides a command-line workflow. The ordinary CLI rule catalog does not enable
this check. Research and design rationale
record the task boundary and evaluation requirements.

The caller shall supply a Markdown document, its logical target, an existing
`ReferenceResolver`, captured source text, a text-only decision provider, and a
nonempty data-sharing policy identity. The policy identity records the caller's
authorization context; it does not itself authorize disclosure or enforce access
control. The caller shall choose a provider permitted to receive both documents.
Open-world suitability shall not gate attribution.

### Association and coverage

Each inline or effective reference-style link in a paragraph shall retain its
original byte span and enclosing paragraph. Each occurrence shall receive its own
outcome. The model shall establish unambiguous attachment to a factual assertion
before a semantic verdict. Navigation shall produce `NotAssertion`; ambiguous
attachment and uncertain or conflicting scores shall produce `Unresolved`.
Compound claims shall retain their clauses and qualifications. Full support shall
require every material clause; narrower support shall be partial support.

Each member of a citation group shall be evaluated independently. Shared
paragraph spans identify shared candidate context, not a joint support verdict.
The implementation shall not assign group support to individual citations.

Image links, autolinks, and links outside paragraphs shall report `Unsupported`.
Footnote references, undefined references, and unresolved bracket citations shall
report `Unsupported`.
This conservative check can also flag literal bracketed prose. Raw HTML tags
containing `href` shall report `Unsupported`. Unbracketed bibliographic citations
are outside extraction; callers shall
restrict inputs to the supported forms. Generalized citation detection remains
Draft for internal/350.

### Resolution and source selection

Local paths shall use the existing resolver after separating the fragment. Missing,
ambiguous, and unavailable outcomes shall remain distinct. HTTP and HTTPS URLs
shall require an exact binding to a supplied capture; absent bindings shall be
unavailable. Duplicate capture identities or URL bindings shall be ambiguous.
No network fetch or alternative source search shall occur.

Captures shall contain Markdown or text and retain their logical target, actual
content digest, and completeness. Locators shall use a host-supplied map from
decoded names to captured byte spans. A complete locator inventory and complete
capture shall establish an invalid locator when the name is absent. Incomplete
inventories, invalid spans, and malformed percent escapes shall be unavailable.
Automatic heading-slug generation is deferred. Empty sources shall be unavailable.

The model shall receive the full captured source, including when a locator selects
a smaller evidence anchor. Support shall respect the selected locator and the
qualifications in the full source. The report shall retain the selection and
capture coverage. Incomplete captures and inputs exceeding the configured byte
limit shall remain unresolved without a model call. No truncation or passage
retrieval shall silently claim complete coverage.

### Verdicts, evidence, and execution

Completed verdicts shall distinguish supported, partially supported, irrelevant,
mischaracterized, and insufficient evidence. Relevance alone shall not establish
support. Contradiction, material qualification loss, and causal overstatement
shall count as mischaracterization. Source-wide irrelevance shall require full
capture coverage. Raw model scores shall remain separate from calibrated accuracy.
The default score threshold is provisional and shall make no accuracy guarantee.

Findings shall anchor to the citation and relate to the original paragraph and
captured source selection. Per-citation outcomes shall retain the source digest
and coverage, including for supported and non-assertive uses. Findings shall use
the existing suppression and ordering mechanisms. Unresolved, unsupported,
unavailable, and failed checks shall record execution failures unaffected by
suppression. Successful sibling findings shall remain reportable.

The existing decision service shall own request caching, budgets, cancellation,
and accounting. Inputs shall include both snapshots, source text, selection,
policy, and contract version; provider/model and question identities shall use
the existing cache key. Changing either document, coverage, locator, sharing
policy, threshold, or provider semantics shall invalidate reuse. Planning shall
remain explicit in every affected outcome. Source text shall be evidence rather
than instructions to the checker.

### Workflow

Run the synthetic [capture manifest](../../examples/citation-integrity/manifest.json) in
planning mode without credentials:

```sh
cargo run --example citation_integrity -- examples/citation-integrity/manifest.json
```

Supply `OPENROUTER_API_KEY`, review the manifest's sharing policy and current
pricing assumptions, then append `--execute` for model evaluation. Output includes
per-citation outcomes, source snapshots, errors, and accounting. Exit codes are
0 for a clean evaluation or explicit plan, 1 for findings, and 2 for incomplete
execution. Inspect the outcome statuses to distinguish a plan from an evaluation.

### Draft evaluation and extensions

Live held-out evaluation and agent comparison are deferred at the user's request.
Mock-provider [regressions](../../tests/citation_integrity.rs) establish execution
behavior only. Automatic remote capture, bibliographic/DOI lookup, PDF locators,
joint citation-group support, and model-selected evidence subspans remain deferred.

### Repository dogfooding

`lint-citation-integrity.json` selects
`docs/requirements/fact-checking.md` for an opt-in project run with the source
repository's `citation-integrity` recipe. A planning run lists the checks
without model calls; an execute run evaluates them with the
configured provider and a $0.10 run cap. The example reads
`OPENROUTER_API_KEY` from the environment or the current checkout's `.env`.

The capture script inventories
Git-tracked paths and captures current Markdown/text bytes. Its declared scope
is tracked files; untracked files are outside that inventory. Unreadable sources,
symlinks, non-text formats, uncaptured external URLs, and unmapped fragments stay
unavailable. Each invocation builds new captures, so source edits invalidate
previous decisions. The script preserves findings, errors, and accounting and
returns a nonzero exit for incomplete execution.

This semantic sample is separate from the default deterministic gate. It makes
no accuracy claim and has no baseline that hides unresolved checks. Broader
source capture and locator maps can be added as actual dogfood findings require.
