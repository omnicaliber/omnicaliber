# Native rules over managed inputs

A support article promises refunds for 30 days. The approved terms allow 14 days.
A useful check reports the conflicting passages in both captured documents. If
the terms file is missing, it reports an incomplete comparison. If a DOCX drawing
cannot be extracted, the observed contradiction can still be reported alongside
that omission.

The [comparison rule](compare.rs) implements this policy using public Rust APIs.
It requests a decision through the existing host model service and reports
references obtained from mapped segments. Thresholds are demonstration values
that need calibration for the intended policy. The
[executable](../native-compare-prose.rs) supplies the host and metered account.
[Integration tests](../../tests/native_prose.rs) run the same rule with an offline
transport, including supported, contradictory, and ambiguous answers.

## Request, evaluate, finish

Load a configuration with `Host::load`. Its `sources` bind auxiliary source roles to
paths; `extractors` configure DOCX, PDF, or audio text extraction. A native
comparison needs no worker manifest or executable. For plain text, it can
contain:

```json
{
  "rules": {},
  "sources": { "reference": "terms.txt" },
  "source_memory_mib": 8
}
```

Call `Host::prepare_prose_check` with a qualified rule name, primary path, and
named requests. For example, `statement -> primary` and `reference -> reference`
bind two operands. Both names and source roles are strings, while returned inputs,
segments, and evidence references are Rust types. Preparation captures immutable
sources, reuses equivalent projections within this check, and records dependencies.
Repeated input bindings count toward an 8 MiB aggregate payload limit. The existing
16 MiB fact-cache limit and policy source-memory allowance also apply.

`ProseCheck::input` returns a `ProseInput` or an error. Its methods expose original
snapshot identity, projection identity, format, extraction completeness, and
ordered segments. Each segment supplies text, optional extractor confidence, and
an opaque evidence reference. `outcomes()` exposes extraction gaps. A failed input
stays unavailable; successful sibling inputs remain usable.

The rule owns prompts, traversal, thresholds, and branching. `report_finding` resolves
supporting references against retained captures. It records invalid evidence as
a failure without erasing valid findings. References from another invocation
are rejected even if the files are unchanged. `mark_inconclusive` records uncertainty
for a registered segment. `fail` records failures without a segment target.

Use `report_absence` only after checking the relevant predicate. It requires a registered
target and complete extraction for every declared input. This conservative scope
fits a pairwise comparison; it does not implement relationship inventory coverage.
A missing reference, empty extraction, or omission prevents an absence finding.
The rule must still assess whether confidence and context suffice for its claim.

Pass the rule function's `Result<(), String>` to `finish`. The host preserves
findings, dependency records, target outcomes, and failures in the shared
`RunReport`. Cancellation and incomplete work produce an error gate. Reporting
and baseline policy consume this same result contract.

## Managed scalar and record comparisons

The [record comparison](records.rs) checks offered prices against a minimum from
a separately captured reference. Each record is independent: a malformed price
leaves other price violations reportable. The
[executable](../native-compare-records.rs) binds `offers -> primary` and
`reference -> reference`. It uses no model service or worker executable.

Create a configuration with `sources: { "reference": "reference.json" }`, an offers
file containing `{"offers":[{"price":9},{"price":[]},{"price":8}]}`, and a
reference containing `{"minimum":10}`. Then run:

```sh
cargo run --example native-compare-records -- policy.json offers.json
```

The report contains two findings with evidence from both files and an error for
the malformed price. The error gate exits 2. Remove the malformed record to get
a complete report with a findings gate and exit 1.

`Host::prepare_structured_check` accepts named `structured::Request` values.
Each request names a source role and scalar field selectors. Set `records` to
a JSONPath to enumerate records; leave it absent to select fields from the
document root. `Input::fields` exposes root fields, and `Input::records` exposes
record-relative fields and retained errors. `ScalarValue` distinguishes missing,
null, boolean, string, and exact decimal spelling. Its `date` and `decimal`
methods reuse the artifact analysis conversions. Numeric strings require opt-in.

A present field has its original `RecordLocation` and an invocation-owned
`EvidenceRef`. Missing and malformed fields have neither; malformed selections
also retain an explicit record error. Enumeration completeness does not certify
that every record is valid. The host preserves extraction errors even if the
rule ignores them. Independent failed inputs remain unavailable while usable
siblings can still support findings.

The returned `StructuredCheck` shares `report_finding`, `report_absence`, `mark_inconclusive`,
`fail`, `decide`, and `finish` with `ProseCheck` through `NativeCheck`.
Absence requires an evidenced target and complete declared inputs without
extraction or evaluation failures. The rule still chooses authority, matching
keys, units, and comparison policy.

Requests support JSON and YAML sources, including the existing JSON-LD format
alias. They accept 1 to 32 input names, at most 128 field aliases across requests,
and 16,384 selector bytes including record selectors. Names are limited to 64
bytes. Invalid selectors or roles reject the request before capture. Record
inputs have the [bounded projection limits](../../docs/requirements/structured.md#bounded-record-projections):
256 records, 4096 cells, and 1 MiB each for selected bytes and serialized
projection data. Root scalar selections allow 1 MiB of selected source bytes.
The shared 8 MiB aggregate input limit, 16 MiB fact-cache limit, and policy
source-memory allowance also apply. Exceeded limits fail without truncation.

CSV/JSONL populations, mixed prose and structured requests in one check,
adaptive planning, and native multi-rule scheduling are not supported here.
Each invocation recaptures declared sources and recomputes results. Captures
retain their bytes even if the files change before reporting. Editing either
source or its selectors changes the dependency identity; no verdict is reused.

```sh
cargo test --test native_structured
```

## Model service

`ProseCheck::decide` uses the `ModelService` attached to the host. It supplies
captured source identities to the existing accounting context and uses the same
provider cancellation and budget admission. There is no native-specific provider
client. Missing services, denied budgets, provider failures, and unevaluated
planning responses leave the check incomplete.

To run the example with your configured credentials and price assumptions:

```sh
cargo run --example native-compare-prose -- policy.json statement.txt prices.json
```

Set `OPENROUTER_API_KEY` and provide price assumptions for the default
`typesafe/jev-1.14` model. Use the existing
[budget assumptions format](../../docs/requirements/accounting.md). The command
prints the shared JSON report and exits with its gate status. It reuses exact
provider decisions for 30 days in `.omnicaliber-cache/example-decisions.sqlite3`
under the working directory. Each check still maps evidence to the current files.

The offline tests require no credentials or paid calls:

```sh
cargo test --test native_prose
```

## Why this boundary

The code-first runtime study adopts
ordinary code plus explicit managed requests from Pants. The native rule follows
that division: it names operands and writes predicates; the host captures inputs
and resolves evidence. This increment uses a fixed request set. Adaptive requests
and a type-directed scheduler remain outside its scope.

The multi-artifact study adopts
explicit dependency accounting from Bazel Skyframe. Clean results retain source
bindings too. A missing dependency cannot become an empty successful input.
Every invocation recaptures its sources; there is no persistent verdict cache or
automatic tracking of arbitrary filesystem reads in rule code.

The relationship-input comparison
and [ADR 0042](../../docs/decisions/0042-managed-relationship-inputs.md) adopt UIMA's
separation of original artifacts, analysis representations, and typed annotations.
DOCX nodes, PDF rectangles, and audio intervals keep their native evidence types.
The authoring API reuses these mappings without introducing a universal graph.

## Existing APIs and remaining gaps

This review covers the statement/reference worker, reviewer coverage, and comment
consistency. It distinguishes public analysis APIs from host-managed preparation.

| Consumer or operation                                | Public APIs that already suffice                                                                  | Gap addressed or retained                                                                                                                                                                                                                                                         |
| ---------------------------------------------------- | ------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Statement/reference prose                            | `TextSource::resolve_evidence`, `ProseView`, typed `Evidence`, `ModelService`, shared `RunReport` | `prepare_prose_check` now connects configured capture and extraction to typed native inputs. `report_finding`, `mark_inconclusive`, and `finish` remove response-envelope bookkeeping.                                                                                            |
| Original/derived locations                           | `ProseView` location mapping and native evidence representations                                  | No new location model. Grounding continues through the existing captured-source path.                                                                                                                                                                                             |
| Structured predicates                                | Structured records and cells, including `Cell::date()` and `Cell::decimal()`                      | Public analysis supports caller-owned documents. `prepare_structured_check` supplies managed named scalar and bounded record inputs with shared capture, dependencies, and evidence.                                                                                              |
| Distinct approved reviewers in `coverage.py`         | `RelationshipGraph`, `NodeRef`, `resolve`, and `ResolvedContext::is_complete`                     | Public graph APIs support caller-assembled overlays. The bounded inventory request, projection, and preparation types in `relationships::inventory` remain private. Target-specific `absence_complete` requires inventory semantics, so it is not replaced by prose completeness. |
| Comments versus syntax context in `comment_rules.py` | `execution::comments::lint` accepts `protocol::ExtractedComments`                                 | Built-in comment execution is public but uses protocol types. Managed capture and a protocol-independent custom comment/context input remain gaps. Context ownership and omissions cannot be inferred from prose segments.                                                        |
| Shared extraction across independent native rules    | Worker execution already shares a run-local fact cache                                            | This entry point owns one native check. A multi-rule native scheduler needs a concrete consumer before adding public cache or scheduling APIs.                                                                                                                                    |

For example, two approval records by the same reviewer count once. A third
record that failed extraction prevents a claim that a requirement lacks enough
reviewers unless its target-specific dependency scope is complete. That consumer
shares capture, evidence validation, and completion needs with prose comparison,
but needs distinct reviewer identities and inventory coverage. Those semantics
remain in the relationship capability.

Likewise, a comment saying "retries three times" cannot be judged against a
truncated function body as though the body were complete. Comment/context
association and syntax omissions remain explicit inputs to comment rules.
