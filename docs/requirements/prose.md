---
visibility: public
---

# Prose analysis and frequency measurements

## Eligible text

The prose view shall include decoded headings, paragraphs, quotes, footnotes,
link labels, and image descriptions. Code, HTML tags and comments, link
destinations, and reference definitions shall contribute no words. Text between
inline HTML tags remains eligible.

A footnote shall be read whether or not the document refers to it, including its
indented later paragraphs. A footnote reference shall add no words and shall not
separate the text around it.

### Table cells

Each Markdown header or body cell starts a prose block. Standalone HTML
and HTML blocks in Markdown already separate `th` and `td` content. Nested
blocks can split a cell further. Empty cells contribute no sentences.
Whole-document checks still see one stream of words in reading order.
A rule that needs a complete Markdown row can traverse its cells in the
[snapshot](markdown.md). Sentence rules use the shared block boundaries
because adjacent cells can describe unrelated things.

[Amazon Textract](https://docs.aws.amazon.com/textract/latest/dg/how-it-works-tables.html)
also distinguishes column headers and locates individual cells. Its page
geometry helps readers find text in scans. We use byte ranges because
authors edit source files. We don't infer merged cells or expand HTML spans.
The public API describes extraction and gives no evidence about which
surrounding cells a prose checker should send for judgment.

An occurrence's `source_excerpt` spans its first through last source
fragment. Intervening syntax and code help a reader reconstruct the
wording. Only the individual fragments support the judgment. The excerpt
can omit opening or closing markup outside those fragments.

### HTML blocks in Markdown

The text of an HTML block, such as `<details>`, shall be eligible. The element
lists in [HTML](html.md#eligible-prose) shall decide which elements are excluded
and which start a new block. A line ending shall separate words, as a Markdown
soft break does. Attributes shall contribute no words, so an `<img>` tag's `alt`
isn't read.

Each block is read on its own from its tokens, because Markdown can split one
element across several blocks. An element that excludes its text therefore does
so only within its own HTML block. It ends at its end tag, at the end of an
element around it, or at a start tag that ends it in HTML, such as the next `<p>`
or `<li>`. Nesting depth shall not affect the result.
Findings shall point at the original bytes, including for entities, multibyte
characters, and lines with quote or list prefixes.

### MDX

Text inside a component, such as `<Tab>` or `<Note>`, shall be eligible at any
depth. A component shall separate the text around it, because the source doesn't
say how the component displays. Lowercase elements, such as `<b>` and `<pre>`,
shall follow the same lists as HTML.

- Props and attributes shall contribute no words. `<Tab title="Install">` shows its
  title to readers, but `<Tab id="install">` doesn't, and the source can't say
  which props a component displays. HTML attributes are left out too.
- Imports, exports, and expressions shall contribute no words. One that holds JSX
  with text, such as `{beta && <p>New</p>}`, shall be reported as unread. So shall a
  prop that holds JSX with text, and an expression that is only a string or
  template with words.
- A comment is an expression that holds only a JavaScript comment,
  `{/* like this */}`.

### Text that isn't read

CommonMark reads an indented block after a blank line as code. In Python-Markdown
and its relatives, the same text after `!!! note`, `??? note`, or `=== "Tab"` is
the body of an admonition. The source alone can't settle which one the author
meant, so the text shall not be checked, and the run shall report it as unread.
The report shall give its position and the reason.

- Text directly below the marker line, with no blank line, is part of the same
  paragraph and shall be read.
- An indented block that holds only a fenced code block shall not be reported.
  Neither shall ordinary code, hidden HTML, or HTML attributes. Each prose rule's
  `limitations` shall name those exclusions.
- An HTML block too large for the tokenizer (4 GiB) shall be reported the same
  way.
- Unread text shall change neither completion nor the gate, because it may be
  code. A project that uses admonitions would otherwise never pass.
- Unread text shall be reported only when a selected rule reads prose, or when it
  holds an address that an [email address rule](rules.md#email-addresses) reads as code. The
  [CLI](cli.md#machine-readable-output) and [MCP](mcp.md) specs say where it
  appears. The editor server shall not report it, because it would repeat the
  report after every edit.

### Comparison with other tools

These were checked on 2026-12-12 by reading each tool's source and running the
named release on one region per file. None of them reported a region that it
skipped.

| Tool                                                                                                                                                                                                   | What we follow                                                                                                                                                                                                 | What we reject, and why                                                                                                                                                                                                                                                                                                                                                                                                |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Vale 3.31.0](https://github.com/vale-cli/vale/blob/96031a585bdf31c77f8bd763c7932ebe04c6be77/internal/lint/md.go#L22-L35)                                                                              | Footnotes are always on. Text in HTML blocks is read, and [`script`, `style`, and `pre`](https://github.com/vale-cli/vale/blob/96031a585bdf31c77f8bd763c7932ebe04c6be77/internal/lint/ast.go#L18-L25) are not. | It [searches the source](https://github.com/vale-cli/vale/blob/96031a585bdf31c77f8bd763c7932ebe04c6be77/internal/lint/walk.go#L249-L271) for rendered text to find positions. We keep exact spans. Its parser [drops footnotes that nothing refers to](https://github.com/yuin/goldmark/blob/v1.8.6/extension/footnote.go#L228-L246), without a notice. We read them.                                                  |
| [markdownlint 0.42.2](https://github.com/DavidAnson/markdownlint/blob/92992da11c2da77f8c4261378563098f3dc77f80/README.md#L27-L32)                                                                      | Footnotes are always on, with no dialect setting.                                                                                                                                                              | It [parses HTML content again as Markdown](https://github.com/DavidAnson/markdownlint/blob/92992da11c2da77f8c4261378563098f3dc77f80/lib/micromark-parse.mjs#L295-L330). CommonMark doesn't, so that would read `*` and `_` as formatting that readers never see.                                                                                                                                                       |
| [textlint 16.1.4](https://github.com/textlint/textlint/blob/b003b44e77372376540e40739302e77e0253d308/docs/products/textlint/features/markdown-parsing/requirements.md#L301-L306)                       | Every region stays in the syntax tree, with its position.                                                                                                                                                      | Each rule decides whether to read an `Html` node, and a rule that doesn't says nothing. We extract the text once for every prose rule.                                                                                                                                                                                                                                                                                 |
| [LTeX+ 19.0.0](https://github.com/ltex-plus/ltex-ls-plus/blob/2c822b788fc6273645a2f29a2dae4f6dff908ce8/src/main/kotlin/org/bsplines/ltexls/parsing/markdown/MarkdownAnnotatedTextBuilder.kt#L376-L397) | Nothing.                                                                                                                                                                                                       | It has no footnote extension, so it can read a footnote as a link definition and skip it. It also skips HTML blocks.                                                                                                                                                                                                                                                                                                   |
| [LanguageTool HTTP API](https://languagetool.org/http-api/)                                                                                                                                            | Positions map back to the text with its markup.                                                                                                                                                                | The caller labels what is markup, so nothing records what was left out.                                                                                                                                                                                                                                                                                                                                                |
| [Harper 3.4.0](https://github.com/Automattic/harper/blob/4550b4729f43b331cd24b0ec60d487e739a3b35e/harper-core/src/parsers/markdown.rs#L152-L156)                                                       | It uses the same Markdown parser with footnotes on.                                                                                                                                                            | It uses most extensions. One of them makes it [drop text](https://github.com/Automattic/harper/blob/4550b4729f43b331cd24b0ec60d487e739a3b35e/harper-core/src/parsers/markdown.rs#L264-L274) next to a `:::` line. We turn on only footnotes and tables. It also [skips HTML blocks](https://github.com/Automattic/harper/blob/4550b4729f43b331cd24b0ec60d487e739a3b35e/harper-core/src/parsers/markdown.rs#L285-L298). |

Three other projects shaped these choices:

- Vale [3.23.0](https://github.com/vale-cli/vale/releases/tag/v3.23.0) fixed
  reStructuredText directives whose bodies "without a word" were never linted. We
  follow its lesson and report what we can't identify.
- markdownlint [0.28.0](https://github.com/DavidAnson/markdownlint/blob/92992da11c2da77f8c4261378563098f3dc77f80/CHANGELOG.md#L178-L184)
  changed parsers "for better positional data". We take spans from the parser.
- Stylelint [15](https://github.com/stylelint/stylelint/blob/75bd87550d5afcfbc4ff0301ccefb6a211dcf1a1/docs/migration-guide/to-15.md#removed-processors-configuration-property)
  removed processors that pulled CSS out of other files, partly because they
  didn't work with `--fix`. Fixes inside HTML blocks use exact source ranges and
  the same [approval](#replacement-encoding) as other Markdown text.

#### MDX tools

These were also checked on 2026-12-12, from each tool's source and release notes.

| Tool                                                                                                                                              | What we follow                                                                                                                                                                                                                                                                                                                                     | What we reject, and why                                                                                                                                                                                                                                                     |
| ------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Vale 3.31.0](https://docs.vale.sh/formats/mdx)                                                                                                   | Text inside components is read. Attributes, expressions, imports, and exports aren't. Vale 3.18.0 skipped component children, which [3.19.0](https://github.com/vale-cli/vale/releases/tag/v3.19.0) fixed because they can be "a quarter of your prose". A block that is still open at the end of the file is an error, and other files still run. | Its own [bracket scanner](https://github.com/vale-cli/vale/blob/v3.31.0/internal/lint/mdx.go) approximates JavaScript and can misread a regular expression. We check the syntax with a JavaScript grammar. It finds positions by searching the source. We keep exact spans. |
| [eslint-mdx 3.10.2](https://github.com/mdx-js/eslint-mdx/blob/master/packages/eslint-mdx/src/parser.ts)                                           | A malformed file fails with a line and column.                                                                                                                                                                                                                                                                                                     | It lints the JavaScript. We check prose, so we only find where the JavaScript ends.                                                                                                                                                                                         |
| [textlint-plugin-mdx 1.1.0](https://github.com/textlint/textlint-plugin-mdx/blob/main/src/parse.ts)                                               | Comment-only expressions are comments, and attributes aren't text.                                                                                                                                                                                                                                                                                 | It treats other JavaScript as code and says nothing about text inside it. We report that text as unread.                                                                                                                                                                    |
| [remark-lint 10.0.1](https://github.com/syntax-tree/mdast-comment-marker/blob/main/lib/index.js) with remark-mdx 3.1.1                            | Suppressions are comment-only expressions.                                                                                                                                                                                                                                                                                                         | Nothing.                                                                                                                                                                                                                                                                    |
| [Biome 2.6.11](https://github.com/biomejs/biome/issues/13137)                                                                                     | Nothing.                                                                                                                                                                                                                                                                                                                                           | Its MDX support isn't in release builds, and it doesn't check prose.                                                                                                                                                                                                        |
| [markdownlint 0.42.2](https://github.com/DavidAnson/markdownlint/issues/985) and [Oxlint 1.97.0](https://github.com/oxc-project/oxc/issues/14278) | Nothing.                                                                                                                                                                                                                                                                                                                                           | Neither reads MDX.                                                                                                                                                                                                                                                          |

No tool here checks the text of props.

### Someday: Markdown dialects

A setting that names a project's dialect would let prose rules read admonition
bodies instead of reporting them. Nothing should infer the dialect from a file.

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

Python's `omnicaliber_worker` and JavaScript's `omnicaliber-javascript/worker`
shall export `LocatedText` without loading a native parser. For source spans,
construct it from the original source without normalization. For prose spans,
use the decoded prose. Search the same string in either case.

`byte_span(start, end)` in Python and `byteSpan(start, end)` in JavaScript
shall convert zero-based, half-open ranges to UTF-8 byte ranges with the same
exclusive end convention. Python counts Unicode code points and JavaScript
counts UTF-16 code units. For `Résumé skill`, `[7, 12)` becomes `[9, 14)`.
Empty matches shall give equal offsets, including at end of input. The
`span` method shall additionally reject empty ranges for findings.

Both methods shall reject noninteger, reversed, negative and out-of-bounds
indexes. Python shall raise `ValueError`, including for booleans. JavaScript
shall raise `RangeError`, including for boundaries inside surrogate pairs.
Construction shall reject surrogate code points in Python (`UnicodeEncodeError`)
and unpaired surrogates in JavaScript (`RangeError`).

Construction shall take at most linear time and space. ASCII needs no table.
For other text the table costs memory even for one match, but each lookup takes
constant time. Encoding a prefix for every match can take quadratic time when
matches occur throughout a file.

### Offset conversion tradeoffs

- [Google BigQuery](https://docs.cloud.google.com/bigquery/docs/reference/standard-sql/string_functions#byte_length)
  distinguishes byte length from character length. We use the byte length of
  each prefix as the expected offset in tests. Its
  [SUBSTR](https://docs.cloud.google.com/bigquery/docs/reference/standard-sql/string_functions#substr)
  treats position zero as one and accepts negative positions. Workers keep
  zero-based regex indexes and reject negatives so an unmatched group can't
  point into the file.
- [Ropey](https://docs.rs/ropey/latest/ropey/struct.Rope.html#method.char_to_byte)
  accepts the character index just past the last character and rejects larger
  indexes. We keep that boundary for insertions. Its logarithmic lookup suits
  editable text. A worker searches an immutable string, so a flat table avoids
  a tree traversal for each match.
- [Cameron's SIMD study](https://www.cs.sfu.ca/~cameron/ppopp074-cameron.pdf)
  accounts for two UTF-16 units per four-byte UTF-8 sequence. We use that
  correspondence to reject a boundary inside a pair. The paper converts whole
  streams with parallel bit deletion. That operation alone leaves no index
  for later regex lookups, so the SDKs keep byte offsets instead.

### Python AST locations

`LocatedText(source).ast_span(node)` shall return a pair of absolute Python
character indexes `(start, end)` for a node parsed from that source.
`source[start:end]` shall preserve the original spelling and line endings.
[CPython](https://docs.python.org/3.14/library/ast.html#ast.AST.lineno)
counts lines from one and UTF-8 byte columns from zero. The end is exclusive.

A line ends before LF, CR or CRLF. The next line starts after the entire
terminator, even if that leaves an empty final line. Both endpoints may
fall at the end of a line. Equal endpoints give an empty slice.

The helper shall raise `ValueError` for a missing or noninteger coordinate
(including `None` and booleans), an unknown line, a column outside the line
or inside a UTF-8 character, or an end before the start. Callers must use
the same source they parsed. Coordinates alone can't establish that identity.

#### Comparison of location indexes

- [Apple's NSString](https://developer.apple.com/documentation/foundation/nsstring/getlinestart%28_%3Aend%3Acontentsend%3Afor%3A%29?language=objc)
  separates the end of a line's content from the end of its terminator and
  rejects invalid ranges. We use that distinction for CRLF. Its broader set of
  separators would count U+2028 inside a Python string as a new source line.
- [ASTTokens](https://asttokens.readthedocs.io/en/latest/_modules/asttokens/line_numbers.html)
  indexes line starts and caches character positions for each byte on demand.
  We index lines once on first use. Clamping a column or mapping every byte of
  a character to its start could move a finding, so we require an exact match.
- [Rank and Select for Succinct Data Structures](https://www.sciencedirect.com/science/article/pii/S157106610900098X)
  studies counting occurrences in byte sequences. Counting character starts
  before a byte boundary gives its character index. We use that observation
  without building a second rank index. Binary search in the existing byte
  table costs logarithmic time in the line length. ASCII needs only addition
  after the bounds check.

### Phrase workers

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

[Shared prose implementation](../../src/artifacts/prose.rs), [Markdown extraction](../../src/artifacts/markdown/prose.rs),
[embedded HTML](../../src/artifacts/html/fragment.rs), [Rust tests](../../tests/prose.rs),
[Markdown region tests](../../tests/markdown_regions.rs),
[MDX tests](../../tests/mdx.rs),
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
format or traversing its native tree. `execution::lint_prose_sync` shall run the shared
em-dash rules for any conforming adapter. It shall report rules requiring
metadata or the Markdown async runner as per-rule failures. Existing Markdown orchestration shall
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
Markdown also requires every syntax node except text and HTML block content,
including link and image targets and reference labels, to stay unchanged. A batch that fails validation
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
successes. Every runner, synchronous or asynchronous, retains completed findings from
other local rules alongside errors. A `ProseSelection` exposes extracted regions, included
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
return unsupported when a structural scope is requested. An HTML
`<blockquote>` or heading inside Markdown doesn't establish a region.

Whole-artifact facets remain a separate routing decision, which hosts make
[before any rule reads the file](rules.md#conceptual-types). There is no persistent scope cache. Extraction and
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

Driving issue: internal/337.

Semantic scopes are not implemented. A future consumer should reuse typed
overlays, original evidence, feature provenance and extraction states. Unknown
concept kinds, unavailable producers and partial extraction must remain explicit
incomplete outcomes, with valid sibling findings preserved. A structural
section label does not establish word sense. Model-derived scope quality needs
separate labeled evaluation before automatic acceptance or exclusion.

## Persistent view reuse

Native `check` shall cache complete views locally by default.
Planning and `--no-cache` bypass reads and writes. A new view can still
reuse an identical model request under the
[decision contract](decisions.md#persistent-decision-cache).

| Input                                | What a hit avoids                                                | What still runs                                               |
| ------------------------------------ | ---------------------------------------------------------------- | ------------------------------------------------------------- |
| Markdown and MDX                     | Decoding prose, measuring words and building the source map      | Parsing the current document and applying its field selection |
| HTML                                 | Walking the parsed tree for prose, code and suppression comments | Parsing the current tree                                      |
| PDF and DOCX images                  | Extracting embedded images or rendering PDF pages                | Applying the current rules to each occurrence                 |
| Command, Tesseract and component OCR | Recognizing the same image again                                 | Linking words and boxes to the current parent                 |
| Audio commands                       | Transcribing the recording                                       | Validating cues and binding them to the current recording     |
| Plugin semantic views for file sets  | Collecting one eligible member                                   | Discovery, input preparation, validation and each comparison  |
| Other inputs and worker adapters     | No persistent view reuse                                         | The host runs the configured adapter                          |

The key shall cover the exact source bytes, view kind, cache format, core
version and namespace. Include the selected frontmatter fields for Markdown
and MDX. For image dependencies see [image extraction](images.md#reuse-of-images-and-ocr).
For command and model changes see [audio transcription](audio.md#audio-in-check).
Increment the cache format when a change to an adapter or its dependencies
can change extraction within a release.

Source edits and tracked extractor changes invalidate views automatically.
The cache cannot detect every change to external data, fonts or libraries.
After such a change, clear `views` under `--cache-dir` to rebuild views
and keep reusable decisions. Change `--cache-namespace` to invalidate both
views and decisions if a provider's behavior also changes.

[Cache diagnostics](cli.md#individual-cache-diagnostics) shall list selected
built-in routes with their rules and ordered derivations. Record each shared
extraction once, then each OCR lookup against its own image bytes. Distinguish
a hit, an absent key, a slot collision, observed expiry and a read error.
An unsupported adapter has no persistent lookup. A bypass skips an available
cache. Report failed writes separately from the lookup. Record fingerprints for source bytes,
namespace, version and the relevant field selection or extractor settings
when available. A Markdown hit still parses the document.

### Plugin collections

For [semantic views](rules.md#semantic-views), store the provider response
only when all input projections succeeded, every fact passed validation,
the provider reported no errors and it explicitly declared no external
dependencies. For example, call `declareDependencies({})` in a TypeScript
collector that reads only its request. A complete empty array qualifies.
Retry partial members while retaining valid facts and errors for this run.

Key the response by the captured bytes and the full collection request,
including project root, member path, role, options and prepared inputs.
Include the role inventory, provider export, protocol, version, schema
and implementation. Fingerprint the resolved executable, file arguments
and declared helpers by path and content. Check the implementation again
before accepting a hit or storing a response. Bypass reuse if identification
fails or the revision changes. On a hit, check the response against the
current snapshot, occurrence schema and source locations again.
Treat corruption or failed validation as a miss. Report the lookup as
`semantic_view` in cache diagnostics. See [ADR 0089](../decisions/0089-semantic-view-reuse.md).

#### Design comparisons

- **Academic.** Follow the constructive traces in
  Build Systems à la Carte, section 4.2.3.
  Keeping the result alongside input hashes saves the provider call.
  A verifying trace alone could check a result but couldn't supply the
  occurrences to a new process.
- **Open source.** Follow [Bazel's action inputs](https://bazel.build/remote/caching).
  A parser edit can change facts even when a manifest hasn't changed.
  Reject shared storage for these responses because occurrences may
  contain private source text and the local checksum cannot authenticate
  another writer.
- **Commercial.** [SonarQube Server](https://docs.sonarsource.com/sonarqube-server/discovering/code-analysis/incremental-analysis)
  can skip unchanged files for independent analyses on pull requests.
  Reject that shortcut for comparisons. Deleting a definition can make
  a reference in an unchanged file invalid.

### Threat model for derived data

Derived data inherits the sensitivity of its sources. A view of a public
document is public. A view that includes confidential material is
confidential. Apply the same access and retention rules to the derived
data as to the inputs. When a cache combines sources, limit access to
readers authorized for all of them. Use separate cache directories across
trust boundaries. A namespace partitions lookups and grants no access rights.

Store views under `--cache-dir` in `views`. The lookup key includes the
storage format version so incompatible source mappings cannot be reused. Entries can contain prose,
comments, plugin occurrences, source ranges, transcripts, OCR words and normalized pictures. Digests detect
accidental damage. They do not encrypt the data or authenticate writers.
Use only trusted writers, even for public inputs. Delete the directory
to erase stored views. Expiration limits reuse and does not guarantee deletion.

### Storage and reporting

Honor the shorter of the stored lifetime and the current
`--cache-ttl-seconds`. The first three hexadecimal digits of the digest
select a file slot. Check the complete key and checksum before reuse.
Collisions can displace data. Writers replace files atomically. Concurrent
readers wait up to five seconds for the same slot, then extract independently.
Never hold a view lock while calling a decision provider.

On a miss, rebuild from current inputs. Return failures and incomplete
evidence to the caller and never store them as complete. Skip storage of
entries above 8 MiB. Report hits, misses and skipped operations under the
[CLI caching options](cli.md#caching-options). A miss that produces a partial or oversized view also counts as
skipped. An unavailable cache must leave extraction available. The decision
cache retains its own error policy and cost accounting.

PDF and DOCX text extraction still runs on each check. Reusing those results
requires preserving page errors and mapping gaps. Component OCR needs a key
that covers the component and its model dependencies. Workers that perform
their own inference can use the [local worker cache](rules.md#local-worker-cache)
when the host grants access.

### Alternatives for derived data

[Bazel](https://bazel.build/remote/caching) separates action results from
content-addressed outputs. [Promptfoo](https://www.promptfoo.dev/docs/configuration/caching/)
reuses model responses. We apply each approach where its inputs match
what OmniCaliber needs to verify.

| Criterion                       | Bazel approach                                                                                    | Promptfoo approach                                                                                            |
| ------------------------------- | ------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------- |
| Dependencies and stale evidence | Adopt exact action inputs for extraction. The same decoded text can have different source ranges. | Adopt full request identity for decisions. A paragraph alone omits questions and surrounding context.         |
| Source mapping                  | Keep each map with its source snapshot. A changed source needs a new extraction.                  | Reuse scores in model coordinates. Rebuild findings against the current map.                                  |
| Privacy                         | Keep outputs local by default. Share them only with authorized readers of the sources.            | Keep responses local and separate from view files. Hash request content and exclude credentials.              |
| Cost                            | A hit avoids extraction. A miss need not incur a model charge.                                    | Reuse a validated sample before budget admission. Apply current thresholds afterward.                         |
| Concurrency                     | Use local slot locks and atomic writes. A shared build service would add a deployment dependency. | Keep the existing per-request coalescing for paid work. Independent processes can both submit a cold request. |
| Operations                      | Bound disk use with replaceable slots. Avoid a remote store and a separate garbage collector.     | Keep the existing decision database, expiry and ledger. A second response store would split savings reports.  |

### Cache metadata for step outputs

Every [command extractor](cli.md#command-cache-keys-and-output-metadata)
can supply a fingerprint for dependencies beyond the input. The host
combines it with the exact input and settings before lookup. A storage
veto and optional maximum age travel alongside the returned value. Keep OCR
words, transcript cues and other views independent of storage. The same
transcript can come from a local model or a service that forbids storage.

A hit skips the step. Anything that could rule out a hit must therefore
be available before execution. A veto on a fresh result can prevent a
write, but it arrives too late to block a read.

#### What the host already knows

[Rule locality](rules.md#rule-locality-and-incremental-execution) bounds
file dependencies. A [worker declaration](rules.md#declaring-worker-dependencies)
records the values used in a completed check for run comparison. Neither
identifies the model a command will load next.

- [ViewCache::reuse_as](../../src/view_cache.rs) separates the key
  from the callbacks that restore a value and select its reusable part.
  The entry carries its creation time and lifetime. A partial view can
  still supply evidence to the current check.
- [Decisions](decisions.md#persistent-decision-cache) reuse a validated
  sample for the same endpoint, request and namespace, even if a new call
  could give a different answer. Changing a threshold reapplies it to the
  sample. Host-managed worker decisions follow this path too.
- For [direct worker calls](rules.md#local-worker-cache), the worker
  selects the source, revision and read and write lifetimes. The host
  controls the grant, partition, clock and size limits. Only the worker
  can validate the contents of its opaque value. The
  [direct model example](../../examples/plugins/README.md#reuse-a-model-observation)
  keys the observation by exact request, model revision, prompt, options
  and visibility within that grant.

#### Who decides at each step

Share the following rules across caches. Keep their keys, validators and
stores separate.

1. **Before lookup**, the rule or derivation author names the dependencies
   and says whether a previous sample suffices or each call needs fresh
   evidence. The configured backend or export supplies the settings
   and identity required for that choice. For exact extraction with an
   external model, verify the pinned revision. For a decision sample,
   the requested model ID suffices with the rest of the decision key.
   An unchanged provider alias can still hit after a model update.
   Change the namespace to require a new sample.
   The host checks approval, input limits and
   storage scope, then combines verified identities with the exact inputs.
   Check retention restrictions here too. A deterministic flag alone
   cannot identify a model. Skip reads and writes when the caller needs
   fresh evidence or a required identity is missing, contradictory or
   unverifiable. Run approved work normally. Refused execution
   stays refused even if an entry exists.
2. **Before storage**, the producer can forbid storage or shorten the
   lifetime for this output. Omission adds no restriction to an established
   policy and grants no permission where policy is unknown. A veto wins.
   For example, a step with a one-hour limit can return a transcript with
   a ten-minute limit. Store the shorter limit beside the transcript.
   Reject storage if observed dependencies disagree with the lookup key.
   Keep failures, gaps and valid findings visible. Only store a complete
   value that passes its own validator. The host enforces source access
   restrictions and can always decline storage.
3. **On a hit**, check the full identity and require age below both the
   stored and current limits. Use the shortest applicable host, author
   and output lifetime at write time. A stricter reader takes effect
   immediately. Reads never extend expiry. Reject an unknown age or a
   clock before the write. Validate again and rebuild findings against
   current inputs. A bad view can be rebuilt. A corrupt decision must
   fail because automatic recovery could spend money.

A step veto applies to its own entry. A source restriction follows the
data. If a service forbids retaining a transcript, the host must also
prevent caching prose extracted from its cues. Enforce this through
host policy for every affected store. Use `--no-cache` when the host
cannot establish those permissions.

Planning and `--no-cache` still bypass reuse. Keep the separate
[worker grant](cli.md#worker-storage) because arbitrary worker values may
contain private data. Built-in lifetime and namespace settings do not
govern that store. Expiry alone never guarantees erasure.

#### What changes a hit

**Embedded OCR.** Keep the [component OCR default](images.md#reuse-of-images-and-ocr).
The approved component digest covers embedded weights. A new model changes
the digest. The same image in a different document can reuse recognition
when component identity, export, language and limits still match. Check
the component loads first, then validate the stored words and boxes and
attach them to the current page.

**Command OCR and [audio transcription](audio.md#audio-in-check).**
A wrapper can switch from model A to B without changing its executable.
Use `cache_key: "provider"` and include the active revision in the
provider fingerprint. If the wrapper can only identify the model after
execution, select `cache_key: "disabled"`. Without a declaration the host
only knows the executable and settings. Change `--cache-namespace` or
clear `views` after a hidden dependency changes.
A shorter lifetime still permits the wrong model within that interval.
For audio, recheck cue timing and coverage against the current recording.

**A worker checking published releases.** With a grant, key the list by
registry, package, visibility and selection revision. Exclude credentials.
Write a validated list for five minutes. At age two minutes a reader
allowing one minute must fetch again, even if the file hasn't changed.
Without a grant, fetch directly. On explicit refresh bypass the old list
even if invalidation fails. If the fetch fails, report the incomplete
check and retain independent findings. Never infer a missing release.

Use [individual diagnostics](cli.md#individual-cache-diagnostics) on a
single input to compare extractor fingerprints and distinguish a bypass
from expiry or a failed write. Workers can inspect `cache_enabled` and
callback statuses such as `expired`. An unchanged fingerprint cannot
reveal a hidden model switch.

#### Which precedents to follow

Follow [Gradle](https://docs.gradle.org/current/userguide/build_cache_concepts.html)
in declaring inputs before a task runs. Reject repeatability as a universal
requirement because a decision can legitimately reuse a previous sample.

Follow [Prefect](https://docs.prefect.io/v3/concepts/caching) in keeping
expiration alongside the result. Reject its default inclusion of the flow
run ID because a fresh check should reuse unchanged work across runs.

Follow [HTTP caching](https://www.rfc-editor.org/rfc/rfc9111.html) in
letting the response restrict storage and freshness. Reject heuristic
freshness for external observations. The caller decides whether a
minute-old release list suffices for this check.

#### Draft: carrying source restrictions between steps

Issue 1287
also considers source restrictions that a producer discovers at runtime.
A future host could carry those limits with each output, restore them on
hits and apply the stricter of stored and current restrictions downstream.
Skip reuse if the host cannot recover those limits. A per-entry lifetime
alone cannot enforce a deletion deadline.
