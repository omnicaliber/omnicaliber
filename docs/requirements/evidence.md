---
visibility: public
---

# Evidence provenance

## Contract and migration

A grounded finding identifies the original artifact by SHA-256 of its bytes and
byte length. Its analysis representation has a separate identity, kind, and
provider description. Identical transcripts from different recordings therefore
have different original identities. Byte-identical artifacts share content
identity; a path is display context and does not establish identity.

Artifact adapters own mappings. Execution captures primary, related, and every
frequency occurrence separately. Reporting reads captured evidence, and the JSON report and `--verbose` text serialize it. `GroundedFinding::validate` rejects a
different snapshot or representation. Missing mappings are errors. Built-in adapters cache original and analysis
identities per immutable representation; grounding additional fragments does not
rehash the artifact.
Check-local `Finding` values remain representation-relative. Public execution
runners capture them through `ArtifactAccumulator` before returning `RunReport`.
Each diagnostic retains its fragments and original snapshot. Mapping failures
remain beside independently captured findings. Selected and completed checks,
planning state, and snapshots remain available even when there are no findings.
`GroundedFinding::capture` supports check-local evidence binding. Rule-local
`CheckResult` values carry findings and failures without run completion or policy;
execution captures their evidence before returning the shared `RunReport`.
Visual finding literals require the original PNG `snapshot` field. Baselines
for derived audio, image, or PDF evidence require an explicit revision and
coverage contract.

Locations distinguish UTF-8 source fragments, original audio intervals, image
pixel rectangles, PDF observations, and whole-artifact evidence. Precision is
explicit. A source envelope may be coarse even though its byte boundaries are
exact. A location alone never establishes edit safety.

Related structured operands shall retain separate field addresses and source
evidence, including when CSV cells share the same row envelope. Grounding shall
apply each operand's own coarse flag. Baselines shall treat their spans as
same-artifact evidence under the version-4 correspondence contract; field
metadata does not add stability across changes to the source evidence.

A related location may also be an external web citation: a URL, an optional
title, and the excerpts a web-grounded verdict relied on (fact-checking,
[ADR 0023](../decisions/0023-open-world-fact-checking.md)). A citation is
provenance recorded with the finding, not a span in any inspected artifact, so
it carries no snapshot `ArtifactRef` and no byte range, and grounding passes it
through unresolved. Because a citation is provenance and web sources drift, it
shall not enter a finding's baseline fingerprint.

## Worked examples

- Audio cues `you` at 42 to 42.5 seconds and `guys` at 43 to 43.5 seconds produce
  transcript `you guys`. Evidence for the phrase retains both full intervals.
  A partial match in `guys` still identifies its complete cue. The inserted space
  has no interval. Overlapping cues retain separate speaker identities. Providers
  undo preprocessing: a clip starting at 60 seconds reports a local 2 to 3 second
  cue as original 62 to 63 seconds. The core never interpolates word timings.
- OCR words retain their complete original-image rectangles and extraction
  confidence. A substring gets the word rectangle, with coarse precision.
  Transcript separators have no rectangle.
- A PDF inventory line about an unapplied redaction identifies the original PDF
  hash and its page and rectangle. A missing-title observation identifies the
  document. Inventory byte offsets are explicitly analysis coordinates. Evidence
  contains no extracted PDF text, attachment names, or metadata values.
- Markdown `a &amp; **b**` decodes to `a & b`. Prose matching first maps back to
  separate original source fragments, retaining the `&amp;` envelope. Grounding
  preserves those fragments. Selected structured fields similarly retain original
  field envelopes and record addresses; coarse field mappings remain coarse.
  Grounded reporting includes record IDs and field pointers.

## Comparable designs

ESLint processors extract virtual files and remap diagnostics in postprocessing.
Autofix requires separate remapping and opt-in. Here, adapters own original
locations and consumers must not infer edit safety from localization.
[ESLint processor contract](https://eslint.org/docs/latest/extend/custom-processors#custom-processor-specification).

Deepgram utterances and words expose intervals relative to the audio stream,
with channel and optional speaker information. Here, the provider's complete cue
is the evidence unit; adapters must normalize preprocessing offsets before
returning it. The current cue schema retains speakers but has no channel field.
[Deepgram utterance response](https://developers.deepgram.com/docs/utterances#analyze-response).

W3C PROV-DM separates entities, activities, agents, and derivations. Here, original
bytes and analysis text have distinct identities, with an extraction description
connecting them. This contract borrows those concepts without implementing RDF.
[W3C PROV-DM](https://www.w3.org/TR/prov-dm/).

## Implementation and tests

- [Snapshot identity and location types](../../src/artifacts/evidence.rs).
- [Capture and report composition](../../src/execution/results.rs).
- [Audio snapshot constructor](../../src/artifacts/audio.rs),
  [OCR binding](../../src/artifacts/image.rs), and
  [PDF inspection](../../src/artifacts/pdf.rs).
- [Reporting](../../src/reporting.rs),
  [mapping and mismatch tests](../../tests/evidence.rs), and
  [PDF reporting tests](../../omnicaliber-cli/tests/pdf.rs).

Source diagnostics at `0..0` represent whole-artifact evidence, preserving
existing missing-field rules. Other zero-width source ranges identify an original
UTF-8 boundary. Derived transcript and inventory ranges must be nonempty and
intersect mapped content. These rules do not assign locations to synthetic text.

Shared heading extraction and original heading evidence follow the
[omnicaliber/heading-increment contract](rules.md#heading-increment).

## PDF native text and rendered pages

Native PDF prose findings shall map transcript ranges to original word
rectangles through `PdfText` evidence. The mapping shall distinguish original
PDF and transcript identities and state Poppler's rotated media-box coordinate
frame. Native extraction shall not imply visibility. See
[PDF extraction](pdf.md#native-prose-extraction).

Whole-page visual findings shall preserve PDF identity, one-based page,
rendering method, `rendered_pages` coverage, and the rendered PNG identity.
No defect-specific rectangle shall be invented. See
[page review](pdf.md#rendered-page-visual-review).

## Mapped text across revisions

`MappedText` shall retain original identity and emit ordered node-associated
segments with explicit synthetic separators. `MappedFragment` shall preserve
roles and disjoint mappings across primary and supporting operands. Provider
references and display context shall remain separate from required matching
anchors. See [DOCX extraction](docx.md#node-associated-text-and-revision-example)
and [revision correspondence](finding-management.md#library-matching).

Mapped text shall implement `TextSource` grounding with `MappedText`
representation kind, `Derived` precision, and `DerivedNode` locations. Grounded
fragments shall retain the original package digest and byte length separately
from emitted-text identity. Mapped text shall expose a `ProseArtifact` view whose
synthetic separators have no original mapping. Representation identities shall
be cached per emitted snapshot and invalidated when a builder appends a node.

## Format-independent semantic capture

`execution::revision_capture::capture` shall accept semantic findings whose named
primary and supporting operands address decoded `ProseArtifact` text. It shall
map every operand to all supporting representation fragments and resolve native
evidence through `TextSource`. It shall reject mappings to a different original
snapshot, retain valid sibling findings alongside failures, and offer no fixes.

The resulting revision shall retain typed navigation independently of matching
anchors. Source ranges, PDF word rectangles, DOCX nodes, OCR pixels, and audio cues
shall retain their native precision and coordinate systems. Exact operand counts
shall include overlapping occurrences throughout eligible prose, including text
that produced no finding. DOCX story namespaces shall participate in anchor keys;
counts across all eligible stories may conservatively produce ambiguity.

Callers shall provide logical identity, rule and extraction revisions, scope,
evaluation completeness, absence coverage, and extraction failures. The capture
API shall not infer original coverage from successful extraction. Hosts may attach
the revision to a shared run report or compare it directly through `Baseline`.
See the [format examples](../../examples/extraction-revisions/README.md).

## Evidence for managed cross-format inputs

Implemented under [ADR 0042](../decisions/0042-managed-relationship-inputs.md) for
internal/168. Named
`omnicaliber/mapped-prose@1` inputs support DOCX nodes, PDF native words, audio
cues, and plain UTF-8 text. [Worker tests](../../tests/worker_mapped.rs) exercise
the shared reporting path with offline extraction fixtures.

Before providing these projections, shared source capture shall own immutable
original bytes and each retained derived representation and adapter mapping.
Extraction shall consume the capture, never reopen the original path. A tool that
requires a path shall receive a host-owned temporary copy of that capture whose
lifetime covers extraction. Original identity, extraction, and evidence shall
refer to the same captured bytes, even if the original file changes or disappears.

The existing source-memory budget shall account for distinct original buffers and
retained derived text and provider-output buffers. Shared buffers shall be charged
once and reservations retained for their lifetimes. The host shall enforce the
remaining byte allowance while receiving derived output and fail explicitly on
exhaustion. Serialized fact payloads shall retain their separate budget. Parser
allocations, subprocess RSS, and temporary disk files are not covered by this
memory accounting; existing subprocess output and lifecycle limits still apply.

Named-worker result conversion shall resolve evidence through the adapter mapping
and preserve existing native location types in shared diagnostics. It shall not
force binary-source evidence through `SourceIndex` or invent original byte spans.
Tests shall exercise the actual worker-to-report path for DOCX, PDF, and audio,
including source mutation/deletion after capture and both buffer budgets.

Each named mapped-prose input shall retain its own original and representation
identity, source role, provider semantic identity and settings, selected ranges,
mapping precision, warnings, and omissions. The host shall resolve worker evidence
through the existing adapter mappings. Required operands from distinct sources
shall never be grounded against a concatenated synthetic source.

DOCX evidence shall retain provider node locations and coverage limitations.
PDF evidence shall retain native word rectangles, coordinate conventions, and
reading-order limits. Audio evidence shall retain full original cue intervals,
speaker information when supplied, and provider-declared uncertainty. Unknown
confidence shall remain unknown. Unsupported nodes, pages without native text,
omitted audio, and synthetic separators shall remain explicit. Successful empty
extraction shall not imply complete original coverage.

The host shall distinguish completion of evaluation over emitted records from
coverage sufficient for an absence claim. A rule shall report supported positive
findings beside failed or inconclusive comparisons. It shall not infer absence
from omissions, unassessed transcription accuracy, or unavailable OCR.

Cross-artifact assertion and operand locations shall resolve to captured evidence
before they support a grounded finding. Existing unresolved `ArtifactRef` anchors shall
remain labeled as unresolved provenance and shall not authorize absence, revision
acceptance, or automatic edits. Snapshot offsets and provider node IDs shall not
establish identity across revisions; the existing revision correspondence contract
shall govern acceptance separately from dependency equality.

## Native managed prose

`Host::prepare_prose_check` shall expose named mapped-prose inputs to native Rust
rules without requiring worker envelopes or access to private host modules.
Plugin preparation shall own validated, private prepared facts. Native preparation,
evidence resolution, and absence checks shall consume typed identity, completeness,
and capability data without deserializing worker payloads. Worker dispatch shall
serialize the same prepared values. Malformed metadata or native capability data
shall fail at preparation. Source binding shall contribute to the projection digest
and preserve original evidence. Serialization shall preserve the existing protocol
shape, exact scalar spelling, extraction errors, and target outcomes.

Preparation shall reuse captured sources, mapped extraction, projection identity,
and dependency recording. Each check owns its temporary preparation state.
Native inputs shall retain the 8 MiB aggregate payload limit, counting repeated
bindings, alongside the existing fact-cache and source-memory bounds.

`ProseCheck` shall issue opaque segment evidence references tied to its invocation,
input name, projection identity, and fact identity. Grounding shall reject foreign
references, absent evidence, and original-snapshot mismatches. The shared report
shall retain each input's projection and source identity and each finding's typed
original evidence and excerpts. A rejected finding shall not erase valid siblings.

Missing inputs, extraction failures, empty extraction, and omissions shall remain
visible. Successful sibling inputs may support positive findings. An absence
finding shall require a registered target and complete extraction across all
requested inputs. Rule code remains responsible for predicate evaluation and
whether confidence and context support its conclusion. Native prose completeness
shall not substitute for target-specific relationship inventory coverage.

Native model calls shall use the host's metered `ModelService`, with named captured
sources in the accounting context and the existing cancellation and budget path.
Finalization shall preserve rule errors and target outcomes in the shared report;
cancelled or incomplete checks shall not be marked completed.

Implementation: [native execution](../../src/execution/native.rs),
[shared preparation](../../src/plugins/facts.rs),
[typed prepared data](../../src/plugins/facts/prepared.rs), and
[shared grounding](../../src/execution/plugins.rs).
Acceptance cases: [public API tests](../../tests/native_prose.rs).
Motivating examples and remaining capability gaps:
[native authoring guide](../../examples/native/README.md).

Native scalar and record checks share this lifecycle through `NativeCheck`.
Their fields carry the same invocation-owned references, with original logical
addresses and location precision. Missing fields shall have no evidence handle.
See [native managed selections](structured.md#native-managed-selections) for
selection, resource limits, and partial-result requirements.

### Implementation comparisons and limits

The prepared-fact contract follows these implementation patterns:

| Reference     | Pattern followed                                                                 | Limit or rejected behavior                                                                                                      |
| ------------- | -------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------- |
| rust-analyzer | Private analysis state, typed internal values, and separate protocol conversion. | An incremental database remains deferred.                                                                                       |
| Spectral      | Host-owned source mapping and diagnostics retained alongside parsed data.        | Failed grounding shall remain an explicit error; an unresolved lookup cannot certify a clean result.                            |
| Deequ         | Typed values that preserve success or failure, with separate serialization.      | Reject the success-only JSON export behavior that filters failed metrics. Shared results shall retain failures and uncertainty. |

These are choices about individual patterns, not endorsements or rejections of
whole tools. The implementation comparison
records the inspected revisions and links to their source code. Projection identity,
original evidence, and absence eligibility remain governed by this specification.
Under [ADR 0042](../decisions/0042-managed-relationship-inputs.md), a universal
CAS/RDF/code-graph replacement and a required query language remain outside this
implementation; incremental execution remains deferred.

## Browser analyzer evidence

Browser accessibility diagnostics shall ground node records in retained analyzer
JSON with source identity and exact JSON byte ranges. These are evidence locations
in the analyzer output, never byte ranges in application source. Raw results
shall retain help links, impact, selectors, HTML, and check data. Optional saved-DOM
associations and viewport overview screenshots shall remain separate from that
source grounding. Unavailable associations shall remain explicit. See the
[website accessibility contract](websites.md#browser-accessibility-analysis).

## Commands inside a source file

The [runbook example](../../examples/plugins/README.md#check-commands-inside-a-runbook)
keeps the original Markdown file as the target. Each `run:` line supplies one
analysis string. The worker decodes it from the host's immutable `source`.
Opening the path again could pair a command from a later save with an older
snapshot. A project that already has an independent generated file needs a
verified link to its input bytes before it can use this technique.

The worker owns the semantic mapping. Each decoded character consumes one
literal character, one escape or a pair of surrogate escapes. For example,
the `r` in `--force` can occupy six source bytes as `\u0072`. The worker
checks the decoded value and boundaries, then passes the contiguous spelling
to `source_finding`. The SDK converts character indexes to UTF-8 offsets.
The host validates the range and captures the original snapshot. It cannot
detect a worker that selects the wrong valid occurrence.

The reported representation is source. The message carries the transformation
revision, decoded digest and match index. These identify the intermediate
result for inspection without adding a second artifact to discovery. They
do not provide a machine-readable chain of transformations. Use
[mapped prose](#evidence-for-managed-cross-format-inputs) when the host must resolve multiple fragments
or distinguish named inputs. A single source range cannot represent a match
across unrelated lines. Never join those spans across intervening syntax,
assign generated separators a location or derive edit safety from this map.

The optional [worker cache](rules.md#local-worker-cache) stores a positive
character index by decoded digest and revision. The worker validates a hit
and builds fresh boundaries from the current literal. An invalid cached
index triggers a fresh search and an error. Missing or stale mappings and
invalid strings leave the check incomplete. Keep independent findings.
Only a complete scan with no command lines supports a missing-command
finding. Under [ADR 0062](../decisions/0062-worker-protocol-2.md), line 1
in text and the empty JSON span anchor a whole-file finding. Neither names
an offending character. SARIF omits the region. Inline directives and
baseline matching operate on the original file and its captured evidence.

### Design comparisons, 2027-01-01

- Follow [ESLint processors](https://eslint.org/docs/latest/extend/custom-processors)
  in keeping fix translation separate. Move remapping into the worker before
  capture. Rewriting paths in a reporter would leave suppression and baseline
  decisions tied to generated files.
- [VFile](https://github.com/vfile/vfile#api) groups contents, path history
  and messages. Adopt the association with one document. A virtual path
  cannot recover the spelling of an escape. As in
  [project policy tests](rules.md#project-policy-tests), use supplied bytes
  and stable names. An overlay would help an analyzer that resolves imports
  or discovers sibling files. This check does neither, so it needs no virtual
  file system.
- [ECMA-426](https://tc39.es/ecma426/) maps generated positions and uses
  UTF-16 columns for JavaScript. A point alone gives no end for an escape.
  Keep both boundaries and convert to bytes only at the SDK boundary.
  [IntelliJ language injection](https://plugins.jetbrains.com/docs/intellij/language-injection.html)
  can add prefixes and suffixes. A warning on that added syntax has no
  source range.
- [Sentry](https://docs.sentry.io/platforms/javascript/sourcemaps/troubleshooting_js/debug-ids/)
  describes failed filename matching after URL changes. Adapt its pairing
  of generated code and maps by identifying decoded content separately.
  Equal decoded commands can have different source bytes, so sharing their
  source offsets would still be wrong.
- [Van Deursen, Klint and Tip](https://homepages.cwi.nl/~paulk/publications/JSC93.pdf)
  track origins through term rewriting. Keep origins during decoding instead
  of searching the source for equal text. This one-step example needs no
  rewrite graph. Neither the paper nor the product documentation establishes
  how our cache, suppressions and baselines interact. The
  [mapping tests](../../python/tests/test_command_projection.py) and
  [CLI tests](../../omnicaliber-cli/tests/worker_run.rs) cover those cases.
