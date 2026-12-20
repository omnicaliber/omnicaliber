---
visibility: public
---

# HTML document snapshots

## Parsing and source evidence

`artifacts::html::Document::parse` shall parse UTF-8 HTML using SWC's HTML
parser. It shall accept complete documents and body markup without an explicit
HTML shell. Parsing shall use document context with scripting enabled, without
executing scripts, loading resources, or evaluating CSS. Context-specific
fragments such as a bare table row do not have a separate parsing mode.

The snapshot shall retain the original input and expose the shared
`TextSource` and `ProseArtifact` capabilities. Locations shall use half-open
UTF-8 byte ranges, one-based lines and byte columns, and the same LF, CRLF, CR,
and invalid-boundary conventions as Markdown. Both adapters shall build a line
index lazily and reuse it for later position queries.

The parser shall recover malformed markup according to SWC's tree construction.
The adapter shall capture character-token spans while the parser controls
lexical states, then verify that mapped characters reproduce each eligible tree
text node. Fatal parser failures, oversized input, and ambiguous mappings after
recovery shall return errors. An inferred element shall not receive a fabricated
source location. Source order and recovered tree order may differ; findings
shall sort by source position.

Decoded entities shall map to their complete original spelling. A two-character
entity shall map both characters to that spelling. Literal text shall map to
its exact bytes. CRLF normalization shall retain the two-byte source evidence.
No automatic edit is promised by these mappings.

### Template text between table rows

A Django conditional such as `{% if show %}<tr><td>Item</td></tr>{% endif %}`
puts text where HTML expects rows. SWC can move both tags before the table
and join them into one text node. Its source range then includes `Item`,
which belongs to the cell. This also happens with ordinary text between rows.

If the captured characters disagree with the node, the adapter shall exclude
characters covered by other text nodes strictly inside its range, including
hidden text. The remaining characters must reproduce the node exactly. Each
keeps its original byte range. If the match still fails, the CLI shall report
the mapping error, leave suppressions in that file unjudged and retain
findings from other files.

We follow [ESLint's unused directive check](https://eslint.org/docs/latest/use/configure/rules#report-unused-eslint-disable-comments)
and track whether each directive suppressed a finding. We distinguish
a rule that found nothing from one that could not run. We keep one source
file for [suppression accounting](finding-management.md#unused-suppressions).
[HTML-Validate transformers](https://html-validate.org/usage/transformers.html)
extract HTML chunks from mixed input. We avoid splitting templates into
chunks because a comment before a conditional can govern a row inside it.
The adapter reads template tags as static text. It neither evaluates conditions
nor predicts which rows a browser will display.

## Eligible prose

Text under ordinary body elements shall participate, including headings,
paragraphs, lists, links, buttons, and table cells. Inline phrasing elements
shall join adjacent text; other element boundaries shall separate it. Comments
shall contribute no prose and shall not split surrounding text.

The following elements and their descendants shall be excluded: `head`, `script`,
`style`, `code`, `pre`, `kbd`, `samp`, `template`, `noscript`, `textarea`, `title`,
`iframe`, `xmp`, `noembed`, `noframes`, and `plaintext`. Any element with a
`hidden` attribute shall also be excluded, regardless of its value. Excluded
content shall separate surrounding prose.

Attribute values, including `alt`, `title`, and `aria-label`, shall not participate
in this initial body-prose view. CSS visibility, `aria-hidden`, browser state,
and JavaScript output shall not affect static extraction. The view makes no
claim to reproduce the text visible or accessible in a rendered browser.

Parsed comments outside excluded subtrees shall supply the existing
`omnicaliber-disable`, `enable`, `disable-line`, and `disable-next-line`
directives. Comments in script strings, attribute values, or excluded code
shall not suppress findings. Directive semantics remain in
[finding management](finding-management.md).

## Rules and hosts

`omnicaliber/no-em-dash`, `omnicaliber/em-dash-frequency`, and `omnicaliber/repeated-sentence` shall use the shared prose rule runner,
including the source-local numeric-range exception, suppressions, ordering, and
frequency semantics. They shall not contain HTML-specific detection logic.

The Rust CLI shall run selected asynchronous prose rules on decoded HTML
alongside structural checks, with shared suppressions, diagnostics and baselines.
Planning shall estimate eligible calls without sending HTML to a provider.
Synchronous hosts shall continue to reject remote checks. Frontmatter and
Markdown reference checks remain unavailable for HTML. HTML support does not change the existing Markdown-only Python and
JavaScript document constructors or incremental Markdown runner.

## Evidence

[HTML adapter](../../src/artifacts/html.rs),
[shared prose rules](../../src/rules.rs),
[HTML and cross-format tests](../../tests/html.rs), and
[CLI tests](../../omnicaliber-cli/tests/cli.rs) cover literal and entity dashes, Unicode, CRLF,
inline formatting, exclusions, recoverable markup, suppressions, mixed inputs,
format overrides, unsupported rules, and baselines.

## Structural view and SEO rules

`Document::structure()` shall expose read-only elements in recovered tree order,
with HTML namespace and parent checks, inherited `hidden` state, decoded
attributes, and descendant text. Template contents shall be excluded. This view
shall remain separate from body prose. It shall retain the parsed tree without
performing I/O, executing scripts, or computing CSS visibility.

`TextField` shall carry decoded text and an optional original UTF-8 source
envelope. Attribute evidence shall cover the complete attribute, including its
name and original entity spelling. Text evidence shall cover the source envelope
of contributing text nodes. These envelopes shall not promise safe automatic
edits or per-character mappings. Inferred elements shall have no source span.

The HTML rule runner shall support the SEO rules listed in
[local rules](rules.md#html-seo-rules), alongside synchronous prose rules. It
shall deduplicate selected rule IDs and sort findings by source offset and rule
ID. Other artifact runners shall reject HTML rules explicitly. Python and
JavaScript document constructors remain Markdown-only.

Structural rules shall read parsed suppression comments in head as well as the
existing eligible body comment scope. Comments in code, template, script,
style, or hidden subtrees shall not supply structural directives. Prose rules
shall retain their existing comment scope, excluding head. An absent metadata
element shall anchor at the explicit head element's start, or byte zero when
head was inferred. Empty-value findings shall prefer the field envelope and
fall back to the element envelope. Duplicate metadata findings shall anchor to
each additional element in recovered tree order.

[SEO tests](../../tests/html_seo.rs) and [CLI tests](../../omnicaliber-cli/tests/cli.rs) cover
presence, cardinality, Unicode and entity lengths, attributes, namespace and
inert-content exclusions, head suppressions, mixed prose execution, configuration,
unsupported formats, and source relocation.

### Comparison with source linters and page auditors

Compared on 2026-12-01.
[HTML-validate](https://html-validate.org/dev/writing-rules.html#dom-library)
uses a source-oriented DOM without error recovery and exposes raw values and
source locations. Our SWC adapter uses recovered HTML structure and exposes
decoded fields alongside original source envelopes. Recovery helps rules inspect
interpreted page structure, but may move nodes or discard duplicate attributes.
The structural view therefore does not promise source-conformance checks for
every malformed construct. Such checks would need retained token evidence or
parser diagnostics in addition to the recovered tree.

[Lighthouse](https://developer.chrome.com/docs/lighthouse/overview) audits pages
through a browser, while
[Screaming Frog](https://www.screamingfrog.co.uk/seo-spider/issues/) includes
site-crawl checks such as duplicate metadata and broken destinations. Our HTML
runner checks one static source snapshot. It has no browser state, HTTP response
facts, or complete site inventory, so a clean result cannot establish rendered
metadata, indexability, or cross-page consistency. Those are limits of the
current inputs, rather than different SEO recommendations.

The [rule-authoring comparison](rules.md#comparison-and-rationale-for-html-rules)
covers composition and extensibility. The
parser research records the SWC
choice and its source-location constraints.

## Placeholder destinations

The opt-in `omnicaliber/html-placeholder-link` rule reports HTML anchors whose decoded
`href`, after trimming whitespace, is empty or exactly `#`. Findings highlight
the complete attribute envelope, including entity spelling. Anchors without
`href`, nonempty fragments such as `#details`, and other destinations pass.
Template contents and anchors with inherited `hidden` attributes are excluded.
Structural comment suppressions apply. The rule accepts no options.

This checks unfinished destinations, one concrete usability defect within the
website-quality research. It does
not claim a link is broken or a page was AI-generated. A page-top link or a
JavaScript-managed anchor can intentionally use `#`; users must suppress those
cases. The parser does not inspect event handlers or run scripts to establish
intent. See [slop tests](../../tests/slop.rs) and [CLI tests](../../omnicaliber-cli/tests/cli.rs).

## Email addresses

The [email address facts](rules.md#email-addresses) of an HTML document shall come
from the `href` of any element, the [eligible prose](#eligible-prose), and the text
in `code`, `pre`, `kbd`, and `samp` elements. Links and text inside those four
elements shall have the `code` label. A link's evidence is its `href` attribute.

Code that can't be mapped to the original source shall be reported as not read.

These shall give no addresses, and nothing shall report them: hidden elements,
comments, attributes other than `href`, and anything inside `template`,
`script`, `style`, `title`, `textarea`, `iframe`, `noscript`, `noembed`, `noframes`,
`xmp`, or `plaintext`. A `<wbr>` ends the text before it, so an address that holds one
isn't found.

## Browser capture

The [website host](websites.md) now supplies response HTML, serialized HTML after
JavaScript, element geometry, referenced images, and viewport screenshots. The
HTML adapter continues to parse the supplied file without browser I/O. Findings
on rendered HTML refer to that saved serialization. A screenshot or element
rectangle does not establish a source byte span.

Computed-style lint rules, overlap checks using geometry, and comparisons across
page layouts remain future work. The existing PNG visual rule can review the
saved screenshot independently of HTML rules.

Shared heading extraction and original heading evidence follow the
[omnicaliber/heading-increment contract](rules.md#heading-increment).
