# Spec-driven development example

Run a local requirements review using version 1 of the
[Plugin Communication Protocol](../../schemas/worker-protocol/README.md) and the
reference resolver. This example follows [#84](https://example.org/contribution)
and the semantic concepts survey.
It adds no core rules or semantic-provider API. Python 3.10 or later and the
project's Rust toolchain are required. Checks make no network or model calls.

From the repository root:

```sh
cargo build --locked --bin omnicaliber
target/debug/omnicaliber plugins --config examples/spec-driven/policy.json \
  examples/spec-driven/clean.md
target/debug/omnicaliber plugins --config examples/spec-driven/policy.json \
  examples/spec-driven/broken.md
target/debug/omnicaliber plugins --config examples/spec-driven/policy.json \
  examples/spec-driven/malformed.md
```

The clean file exits 0. The broken file exits 1 with eight findings, including
both definitions of a duplicate requirement. The malformed file exits 2 because
its unknown status prevents complete extraction. JSON reports preserve the
host's completion, gate, evidence, and original source locations.

Check architecture references separately using the existing CLI:

```sh
target/debug/omnicaliber --rule omnicaliber/no-em-dash \
  --references examples/spec-driven/references.json examples/spec-driven/clean.md
target/debug/omnicaliber --rule omnicaliber/no-em-dash \
  --references examples/spec-driven/references.json examples/spec-driven/broken.md
```

These exit 0 and 1 respectively. The second reports missing `ADR-9999`.
The inventory scans only this example directory, which includes a synthetic
ADR fixture using the repository's naming convention.
The ordinary prose rule selects a cheap local check alongside references.

## Concepts and conventions

| Concept               | Encoding                            | Policy                                                                              |
| --------------------- | ----------------------------------- | ----------------------------------------------------------------------------------- |
| Architecture decision | `ADR-0002`                          | Resolve to `docs/decisions/0002-*.md`; leading zeros matter                         |
| GitHub reference      | `#84`                               | Refers to an issue or PR in `omnicaliber/omnicaliber`; check syntax locally |
| Requirement identity  | `REQ-001`                           | Unique within the input document, including drafts                                  |
| Lifecycle             | `current`, `draft`, `someday`       | Drafts need a driving GitHub reference; current requirements reject placeholders    |
| Verification relation | `AC-001` or comma-separated IDs     | Current requirements need at least one uniquely resolved acceptance case            |
| Acceptance case       | `AC-001` with Given/When/Then prose | Require nonempty context, event, and outcome in order                               |
| Deferred marker       | `TBD`, `TODO`, `FIXME`              | Located within a record; reported at the marker, rejected only in current behavior  |

`#84` means the repository's shared issue/PR namespace, not a GitHub Projects
board item. Its canonical link is <https://example.org/contribution>;
GitHub redirects PR numbers to their pull request. A syntactically valid number
is not evidence that the issue exists. The example does not query GitHub or
check issue state. The fixtures use #84 as research provenance, not as a claim
that it implemented the synthetic requirements.

An ADR explains a major architectural choice. A requirement defines observable
behavior, and an acceptance case describes evidence to collect. We allow a
requirement without an ADR or issue; ordinary features need no architecture
record. A draft's issue identifies the work needed before it becomes current.
The document keeps drafts and wishlist ideas under the repository's familiar
Draft and Someday headings, with explicit status fields for extraction.

## Record grammar

The example adopts a small prose grammar to make selection explicit:

```text
Requirement: REQ-001 | current | #84 | AC-001 :: The reader shall retain the source. End.
Acceptance: AC-001 :: Given a captured source When the file changes Then the capture is unchanged. End.
```

A requirement has four header fields: identity, status, GitHub reference, and
acceptance references. Use `-` for an absent relation. An acceptance case has
only its identity in the header. Headers stay on one source line; bodies may
wrap. `::` and `End.` delimit a record. These markers are reserved within record
bodies. Requirement and acceptance IDs use exactly three digits in this profile.

`rules.py` extracts immutable `Record` objects once per document, then locates
narrower concepts that each retain their containing record: `Placeholder`
markers (`TBD`, `TODO`, `FIXME`) in a body, a `Reference` for the header's
GitHub field, a `VerificationRef` per acceptance target, and the `ScenarioClause`
clauses of a well-formed Given/When/Then body. These collections form one shared,
typed index, and each check is a visitor over a selected type (`visit`). A
visitor sees one concept and reads its relations by name — a placeholder reads
`record.status`, a verification reads its `resolved` acceptance records — rather
than reaching into raw fields or walking links by hand. Visitors report at the
concept's own offsets, so the GitHub, verification, scenario-clause, and
unfinished-requirement findings point at the offending token rather than the
whole record. Checks that report an absence or a broken overall shape
(`draft-needs-issue`, `verification-required`, `scenario-shape`) have no narrower
evidence and stay at the record; duplicate identity is an aggregate over the
whole collection rather than a per-concept visit. All findings belong to the
single `spec/review` export; message prefixes identify the checks. Character
offsets become UTF-8 byte ranges through `LocatedText.span()` at the protocol boundary, and the host maps
decoded prose back to source evidence.

## Why a typed concept index, not a syntax tree

The concepts above form a typed index with named relations — a child-to-parent
`record` reference and `VerificationRef.resolved` edges — that checks visit by
type. They are deliberately not a single abstract syntax tree walked by a generic
visitor. A document of this kind is a graph, not a tree: the same source span can
carry two concepts at once (the survey's example is a section that is both a
`spec/RequirementGroup` and a `prose/Section`), and references such as `#84`,
`ADR-0002`, or a `verifies` target are relations to other records or files, not
containment. A tree node has one parent and cannot express either. Version 1
also exposes no section tree at all, so a syntax tree here would be shallow
ceremony. Some checks are aggregates — duplicate identity counts siblings across
the whole collection — which node-by-node descent cannot express on its own.

This is a statement about shape, not about per-rule effort. The traversal and
extraction would be the host's responsibility, not each worker's: in the
proposed provider system a worker
would select a concept type and visit it, while the host (Rust) owns decoding,
extraction, and the index. The question is only what primitive the host should
expose, and a typed concept graph with relations subsumes a bare syntax tree
while also covering overlap and cross-file references. The `visit` function here
is a single-worker stand-in for that host-owned seam, because version 1 has no
concept wire message yet.

The existing prose adapter excludes fenced code, so the intentionally unfinished
record in the clean file's code example is ignored. Ordinary explanatory prose
is ignored unless it contains a reserved record marker. Malformed markers, an
unknown lifecycle state, or a document with no records fail extraction instead
of producing a clean report. This grammar is for the example, not a new required
format for this repository's golden specs.

## Concepts borrowed from the literature

[StrictDoc](https://strictdoc.readthedocs.io/en/latest/latest/docs/strictdoc_01_user_guide.sdoc-TRACE.html)
uses requirement identifiers and typed relations. Here those ideas let us detect
unused duplicate definitions and distinguish a verification target from an
architecture decision. Acceptance IDs resolve only within the selected file.
A draft may omit verification, but any relation it supplies must resolve.

[Alistair Mavin's EARS notation](https://alistairmavin.com/ears/) expresses the
trigger or precondition before the system response. The clean fixture includes
an event-driven statement and an unwanted-behavior statement. The
[vale-ears package](https://github.com/tbhb/vale-ears) demonstrates linting this
notation. We use EARS as an authoring example; the worker does not claim to
validate its full grammar. Given/When/Then checks establish scenario shape only.

The spec-driven linting survey
recommends lifecycle-aware placeholder checks and missing acceptance evidence.
The fixtures allow TBD in a draft and reject it in current behavior. We omit
heuristics such as banning every occurrence of "and" or demanding a number in
every requirement. Neither is a reliable test of an independently verifiable
obligation.

## What a clean run establishes

A clean run establishes that the selected records satisfy these structural
checks. It does not establish that software implements the requirement or that
an acceptance case was executed. These synthetic cases have no implementation
test links. The host has no section tree in version 1, so this example cannot
check that a status agrees with its enclosing heading. Block quotations and
other eligible prose containing record markers are treated as records.

The worker shares extraction internally. Reuse across separate plugin exports,
cross-file requirement indexes, test-result imports, and review fingerprints
would need additional contracts. The example therefore exercises the
survey's independent extraction and policy functions within today's worker
boundary. It does not implement the survey's proposed semantic-provider system.

Run the executable acceptance checks after building the CLI:

```sh
python3 examples/spec-driven/test_example.py target/debug/omnicaliber
```
