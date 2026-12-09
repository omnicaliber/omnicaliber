---
visibility: public
---

# Prose analysis and frequency measurements

## Eligible text

The prose view shall include decoded headings, paragraphs, quotes, link labels,
and image descriptions. Code, HTML nodes, link destinations, and reference
definitions shall contribute no words. Text between inline HTML tags remains
eligible.

Inline formatting shall join adjacent text without adding spaces. Block
boundaries, line breaks, and excluded inline content shall separate words.
A word shall start with a Unicode letter or number and continue through letters,
numbers, and combining marks. Internal straight or curly apostrophes and ASCII
hyphens shall join words. Other punctuation separates words. A continuous run of
Chinese characters counts as one word under this convention.

## Matches and source evidence

- `find` shall perform case-sensitive literal matching and reject an empty
  pattern. Custom detectors may supply ranges into decoded prose.
- Each occurrence shall carry its original UTF-8 source fragments. A match
  across formatting may have several fragments. A decoded entity shall map to
  its complete source spelling.
- Synthetic separators shall have no source span. A match may cross them, but
  a match consisting only of synthetic separators shall be invalid.
- Rust prose ranges shall use UTF-8 bytes, Python ranges Unicode character
  indexes, and JavaScript ranges UTF-16 units. Invalid boundaries and empty or
  out-of-range matches shall be rejected. JavaScript shall reject ranges that
  split surrogate pairs.
- Source fragments are diagnostic evidence. The API makes no promise that
  replacing those fragments constitutes a valid edit.

## Worker string indexes

The Python `omnicaliber_worker.prose.LocatedText` and JavaScript
`javascript/src/located-text.ts` helpers shall convert native string ranges to
worker-protocol UTF-8 byte spans without loading a native parser. Construction
shall take linear time and space; each span conversion shall take constant time.
Python shall accept character indexes and JavaScript UTF-16 indexes.

Both helpers shall reject noninteger, empty, reversed, negative, and
out-of-bounds ranges. Python shall reject boolean indexes. JavaScript shall
reject boundaries within surrogate pairs and input containing unpaired
surrogates. Python shall reject all surrogate code points in input.

The phrase workers shall reject empty phrases and return non-overlapping
matches. Replacement edits shall use the converted match span. The host shall
retain responsibility for original-source evidence and edit validation,
including entities and discontiguous markup. See the
[worker authoring examples](../../examples/plugins/README.md#native-string-ranges).
[Python tests](../../python/tests/test_worker_prose.py),
[JavaScript tests](../../javascript/tests/located-text.test.ts), and
[host integration tests](../../omnicaliber-cli/tests/plugins.rs) cover these contracts.

## Frequency

Given eligible occurrences and a `FrequencyPolicy`, the result shall expose
occurrences, count, eligible word count, rate, policy, and whether the limit was
exceeded. The normalization amount shall be positive and finite; the maximum
shall be finite and non-negative. Invalid values shall fail.

The rate shall be `count / words * per`. Only rates strictly above the maximum
shall fail. A zero-word view shall return rate zero and shall not fail. There is
no minimum word or occurrence count. Measurements cover the whole document.
Duplicate prose ranges shall count once; distinct overlapping ranges shall count
separately. SDKs shall reject occurrences from another view.

For example, `ve**ry** very` contains two matches for `very`, with two source
fragments in the first match. One match in two words measures 500 per 1,000
words. A rate equal to the configured maximum passes.

## Evidence

[Shared prose implementation](../../src/artifacts/prose.rs) and [Markdown extraction](../../src/artifacts/markdown/prose.rs), [Rust tests](../../tests/prose.rs),
[Python tests](../../python/tests/test_prose.py),
[JavaScript tests](../../javascript/tests/prose.test.ts), and
[shared cases](../../examples/frequency-cases.json).

## Shared rule inputs across formats

The common prose representation shall live under `artifacts::prose`. Existing
Markdown and crate-root exports shall remain compatible. Markdown eligibility
above remains unchanged; [HTML](html.md) owns its own extraction policy.

`TextSource` shall expose immutable source text, original slices, and diagnostic
positions. `ProseArtifact` shall add a decoded `ProseView` and parsed suppression
comments in source order. Adapters shall provide evidence into the same source
snapshot and shall own all syntax-specific decoding and eligibility decisions.

`ProseBuilder` shall construct a view from one original source. Appending a
fragment shall reject empty decoded text, empty source spans, invalid bounds,
and split UTF-8 boundaries. Literal fragments shall map byte-for-byte;
transformed fragments shall map as a whole. Finishing the builder shall compute
the word count and return an immutable view. Separators shall carry no evidence.
A block break is a separator that also records a structural boundary, such as
between a heading and the following paragraph. The view shall expose its blocks
in order; a view without block breaks is one block. Markdown, HTML, SVG text,
email fields, and extracted comments shall record block breaks. Line breaks
and excluded inline content shall use plain separators.
Source fragments shall preserve reading order even when recovery changes tree
order; merging fragments shall not discard an earlier source range.

Rules operating on prose shall consume these capabilities without selecting a
format or traversing its native tree. `rules::lint_prose` shall run the shared
em-dash rules for any conforming adapter. It shall reject rules requiring
metadata or the Markdown async runner. Existing Markdown orchestration shall
use the same prose policy implementation while retaining format-specific checks.

[Cross-format tests](../../tests/html.rs) exercise the same rule over Markdown,
HTML, and a custom plain-text adapter. The
interface comparison records
precedents from textlint, Vale, ESLint, Spectral, and unified.

## Selected structured strings

JSON, JSONL, and YAML shall expose independent plain-text prose views for
explicitly selected strings. JSON escape mapping, coarse YAML evidence, and
record identity follow [structured records](structured.md). Fields shall not
share sentence boundaries, repetition detection, or frequency denominators.

## Grounded evidence

Prose matching resolves decoded text to original fragments before evidence
capture. Grounding shall preserve those fragments separately, including related
and aggregate occurrences. Original source coordinates do not establish edit
safety. See [evidence provenance](evidence.md).

## Replacement encoding

`ProseArtifact::prose_replacements` lets an adapter approve and encode a batch
of replacements for decoded prose ranges. The default returns no replacements.
The edit target must also map through `ProseView::edit_target`; diagnostic
fragments alone do not prove editability. Markdown and HTML currently accept only
nonempty alphanumeric text with internal ASCII spaces. They reparse the complete
batch once and require the expected prose text.
Markdown also requires every non-text syntax node, including link and image
targets and reference labels, to stay unchanged. A batch that fails validation
keeps all its candidates diagnostic-only. Callers must preserve an approved
batch as one atomic fix; approval does not establish that arbitrary subsets are
safe. Other text remains a wording
suggestion. See [preferred terminology](rules.md#preferred-terminology).

## Structural occurrence selection

`ProseScope` selects occurrences in the existing prose view without rewriting
text or coordinates. Its `include` and `exclude` lists accept `"quotation"` and
`{"section": "Heading text"}`. Empty inclusion means all eligible prose.
Section labels compare exact, case-sensitive eligible heading prose with outer
whitespace trimmed. Inline code contributes no label text. Blank labels and unknown selectors, including concept
selectors, are configuration errors. Duplicate headings select every matching
section. A missing heading yields a successful empty inclusion, or an exclusion
that removes nothing.

Markdown quotations are block quotes. HTML quotations are `blockquote` and `q`
elements. Quotation marks in ordinary text do not establish a structural region.
Sections reuse ordered heading facts and include their heading and lower-ranked
subsections, ending at the next heading of equal or higher rank in the same
outline, or at the end of the source. Headings inside quotations follow the same
outline contract. Excluding quotations overrides inclusion of their sections.
HTML follows recovered structure; nonmonotonic or missing heading envelopes fail
selection explicitly. Eligible prose remains subject to each adapter's existing
exclusions, regardless of scope.

An occurrence must fit wholly inside at least one included source envelope and
intersect no excluded envelope. Overlapping inclusions do not duplicate matches.
Matches spanning a boundary are ineligible, including matches whose evidence
lies on opposite sides of an excluded region. Full prose remains available as
read-only context. Selection precedes candidate overlap resolution, suppression,
and edit approval. No finding or edit may be authorized from excluded context.
The existing entity mapping, discontiguous evidence, replacement approval and
fix safety tiers still apply.

`ProseArtifact::prose_regions` supplies complete facts or an error. Its default
is unsupported. Invalid evidence and partial extraction are errors, never empty
successes. The report-producing asynchronous runners retain completed findings
from other local rules alongside errors. The synchronous `lint_prose` API still
returns an error for the whole call; callers needing partial results use the
report-producing runner. A `ProseSelection` exposes extracted regions, included
envelopes and explicit exceptions for inspection without model calls. A complete
empty selection is distinct from an error and from a populated exclusion list.

Markdown and HTML implement extraction. Native `omnicaliber/preferred-terms` checks use it
through CLI checks and fixes, and through editor or SDK hosts that run the shared
native rule. Custom Rust occurrence rules can reuse `ProseScope::select` and
`ProseSelection::occurrence`. Run `cargo run --example prose-scopes` to inspect
regions and run a custom modifier detector. The
[example](../../examples/prose-scopes.rs) and
[terminology tests](../../tests/preferred_terms.rs) demonstrate this reuse.
[Scoped terminology configuration](../../examples/scoped-preferred-terms.json)
provides the equivalent exceptions for `omnicaliber/preferred-terms`.
Worker inputs and their protocol do not expose this selection API. Other formats
return unsupported when a structural scope is requested. HTML embedded inside
Markdown retains Markdown's extraction policy.

Whole-artifact facets remain a separate routing decision. A host that gates a
rule by facet must gate before passage selection; this feature does not complete
ordinary CLI facet gating. There is no persistent scope cache. Extraction and
selection repeat against each immutable snapshot and current policy, including
after fixes or editor changes. Native terminology checks already depend on the
whole document, so edits to headings or quotes invalidate their results. Existing
baselines match findings that are still emitted; excluded findings produce no
new acceptance record. This API is for occurrence rules. Aggregate rules must
choose a selected denominator explicitly before reusing it.

Evidence: [selection](../../src/artifacts/scopes.rs),
[Markdown adapter](../../src/artifacts/markdown/mod.rs),
[HTML adapter](../../src/artifacts/html.rs), and
competitive audit.

### Competitor precedents and deliberate differences

The competitive audit
records primary sources, versions and evidence limits. These choices govern the
structural selection API:

| Precedent                                     | What we follow                                                                                                                             | What we reject or defer, and why                                                                                                                                                                                                                                                                           |
| --------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Vale structural scopes and nested sections    | Select quotations and sections deterministically. A section includes lower-ranked descendants and ends at the next same-or-higher heading. | Reject a general CSS selector language for this delivery. OmniCaliber already exposes adapter capabilities and mapped evidence; the concrete terminology cases need only two selectors. Defer Vale-style aggregate blocks because occurrence selection alone cannot define a frequency denominator.        |
| textlint AST visitors and range filters       | Adapters extract structure once; independent rules reuse mapped ranges. Keep scope selection distinct from diagnostic suppression.         | Reject report-only filtering as the implementation of input scope. It would leave excluded candidates affecting overlap resolution and fix batches, and would not change aggregate denominators or model context. Selection runs before candidate resolution; existing suppressions still apply afterward. |
| Grammarly sentence keywords                   | Allow authors to express a bounded, explicit context condition. Here that condition is a heading label.                                    | Defer sentence-keyword predicates. They would add another policy mechanism without resolving the trial's technical word senses. A keyword match must not be presented as semantic recognition.                                                                                                             |
| Acrolinx terminology domains and linked terms | Keep selection of an artifact's policy separate from acceptance of an individual occurrence.                                               | Reject treating document-domain membership as proof of a term's meaning at an occurrence. Existing facets and typed overlays already represent those different concerns; this feature does not introduce a second concept system or fill unrelated routing gaps.                                           |
| WRITER's legacy `Use carefully` workflow      | Preserve an author's ability to review terminology suggestions. Existing unsafe fix opt-in remains necessary.                              | Reject interpreting a review-required status as automatic contextual acceptance. Flagging every use for human review does not implement a structural or semantic exception. The cited legacy workflow does not establish current product parity.                                                           |
| Congree linguistic variants                   | Recognize dictionary-maintenance burden as a separate problem from passage selection.                                                      | Defer inflection, derivation and synonym expansion. This rule promises literal mappings and conservative edits; the cited vendor claims do not establish word-sense accuracy or source-edit safety.                                                                                                        |

Vale's documented unmatched selection produces an empty block on line one.
OmniCaliber instead exposes a successful empty inclusion through its selection
API without inventing a source anchor. Missing required content belongs to a
rule that explicitly checks absence. Unsupported or incomplete extraction must
remain an error, because an empty selection would otherwise falsely establish
complete coverage.

The cited competitor pages do not establish OmniCaliber's exact source-evidence
and edit-safety guarantees. Those guarantees come from this project's existing
prose and evidence contracts: preserve original fragments across entities and
markup, keep surrounding context read-only, and require adapter approval before
any edit. Structural selection must also work without model calls. Semantic
recognition needs a separately evaluated producer with explicit uncertainty.

### Draft: semantic occurrence selection

Driving issue: [#337](https://example.org/contribution).

Semantic scopes are not implemented. A future consumer should reuse typed
overlays, original evidence, feature provenance and extraction states. Unknown
concept kinds, unavailable producers and partial extraction must remain explicit
incomplete outcomes, with valid sibling findings preserved. A structural
section label does not establish word sense. Model-derived scope quality needs
separate labeled evaluation before automatic acceptance or exclusion.
