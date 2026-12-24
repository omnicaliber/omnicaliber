---
visibility: public
---

# SVG snapshots and checks

## Markup and source evidence

`artifacts::svg::Document::parse` shall accept standalone UTF-8 XML with an
`svg` root in `http://www.w3.org/2000/svg`, with or without a `DOCTYPE`.
It shall reject malformed XML and other roots. Parsing shall perform no I/O
or script execution. The parser shall never load external DTDs or entities.
Inline SVG in HTML remains part of the HTML adapter.

Attributes may use internal entities, including for namespace URLs. The parser
shall enforce the entity expansion limits of `roxmltree`. In element content,
a declared entity can insert text or markup with no matching source span at
the reference. The parser shall reject such references and report the entity
name and location.

`tree()` shall expose the namespace-aware XML tree for visiting elements,
attributes, comments, and text. Element and attribute ranges shall refer to
the original source. `TextSource` shall retain the snapshot and provide the
shared half-open UTF-8 ranges, one-based lines and byte columns, and lazy line
index. No automatic edits are promised.

## Extracted text

The default `ProseArtifact` view shall include text under SVG `text` elements,
joining adjacent `tspan`, `textPath`, and link contents. Separate `text` elements
shall have synthetic separators. Predefined XML entities and numeric character
references shall decode to characters. Evidence shall cover the full source
spelling of each reference. CDATA shall contribute
literal content without its delimiters. CR and CRLF shall normalize to LF while
retaining their source ranges. Other whitespace shall remain as authored.

`descriptions()` shall expose a separate source-mapped view of `title` and
`desc` contents. These shall not enter the default drawing-text word count.
Attributes such as `aria-label` shall remain available through the XML tree.

Both text views shall exclude foreign namespaces and descendants of `defs`,
`symbol`, `clipPath`, `mask`, `pattern`, `marker`, `script`, `style`, `metadata`,
and `foreignObject`. Extraction shall not expand `use`, perform OCR on paths,
interpret CSS visibility or whitespace, or infer visual reading order from
coordinates. It describes authored text in document order, not browser layout.

Parsed comments outside excluded subtrees shall supply the existing suppression
directives. CDATA containing comment-like text shall not supply directives.

## Rules and CLI

The CLI shall detect `.svg` case-insensitively and accept `--format svg`,
including for stdin. SVG shall support the
[default rules](rules.md#rule-selection-and-defaults), `omnicaliber/em-dash-frequency`, and `omnicaliber/unslop-decision-model` through the shared prose
runners. Front-matter and reference checks shall fail explicitly. Baselines and
text/JSON diagnostics shall use original SVG source evidence. SDK document
constructors and the incremental Markdown runner remain Markdown-only.

The following rules shall be opt-in and reject frequency or schema options:

| Rule                                       | Behavior                                                                                                                                                                       |
| ------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `omnicaliber/svg-viewbox`                  | Require a root `viewBox`; validate every SVG `viewBox` as exactly four finite numbers with positive width and height. Negative origins and exponent notation are allowed.      |
| `omnicaliber/svg-aspect-ratio`             | Validate the entire `preserveAspectRatio` value; require a same-element `viewBox` except on `image`. Accept SVG 1.1 `defer`, valid alignments, and optional `meet` or `slice`. |
| `omnicaliber/svg-unique-ids`               | Report each repeated unqualified `id` after its first occurrence, including foreign elements.                                                                                  |
| `omnicaliber/svg-visual-decision-model`    | Check for overlapping and clipped text.                                                                                                                                        |
| `omnicaliber/svg-pie-chart-decision-model` | Warn about pie and doughnut charts.                                                                                                                                            |

Missing `viewBox` and zero dimensions are policy findings, not XML parse errors.
An omitted `preserveAspectRatio` is valid. The rules shall not require origins
of zero, prohibit fixed dimensions, or prohibit deliberate `none` or `slice`.
Markup findings shall point to the attribute, or the root opening delimiter
when a required attribute is absent. Duplicate rule selections shall run once.
SVG-only rules selected for other CLI formats shall fail before credentials load.

## Rendered-image checks

`visual::render_svg` shall render through resvg without image resolvers, scripts,
or network access. Its caller shall supply the font database. The visual runner
shall load installed system fonts; output may differ across hosts with different
fonts. An empty font database with a `text` element shall fail. The renderer does
not guarantee glyph coverage or browser-equivalent CSS and font behavior.

The drawing shall retain its aspect ratio and be clipped to its fitted viewport,
then centered on a white 1024 by 1024 PNG. Inputs containing `image`, `feImage`,
`foreignObject`, `script`, `animate`, `animateMotion`, `animateTransform`, or
`set` shall fail visual checking. Non-fragment `href` resources shall also fail,
except navigation links on `a`. Local markup and text findings shall survive
rendering or provider failures. The renderer supports static SVG; it does not
reproduce embedding-page styles, interaction, or animation.

Each selected rule sends the PNG as an inline `image_url` part in its own
OpenRouter Decisions request. `omnicaliber/svg-visual-decision-model` asks
only about `overlapping_text` and `clipped_text`.
`omnicaliber/svg-pie-chart-decision-model` asks only `pie_chart` and suggests
a bar chart for precise comparisons. It follows the
[image rule's policy](images.md#why-chart-advice-has-its-own-rule).
The host applies a default threshold of 0.8 to each reported probability. This is an experimental review threshold,
not a calibrated accessibility test.
Findings shall anchor to the root element; image coordinates shall not be
represented as XML byte locations. Suppressing a rule at the root skips
that rule's rendering and remote request. CLI credential loading still follows selected
rules, before parsing suppressions.

The `execution::lint_svg` runner validates the complete selection before
extracting text or rendering.

## Evidence

[Adapter](../../src/artifacts/svg.rs), [runner](../../src/execution/svg.rs),
[renderer](../../src/visual.rs), [SVG tests](../../tests/svg.rs),
[CLI tests](../../omnicaliber-cli/tests/cli.rs), and [provider tests](../../tests/decisions.rs).
