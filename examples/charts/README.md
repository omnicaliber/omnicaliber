# Linting chart and graph specifications

These examples lint declarative chart *specifications* (Vega-Lite and Chart.js),
where the chart type, data-to-channel encodings, and axis configuration are
present as structured data. They reuse the existing structured artifact
(`omnicaliber/json-schema` plus `structured.fields`), so they run today with no engine
changes. Deciding whether an arbitrary *image* is a chart, and recovering its
axes, is deliberately out of scope here (see the
chart and graph linting survey).

Run these from the repository root. Every fixture intentionally produces
findings and exits non-zero.

## Deterministic rules over Vega-Lite specs

```sh
cargo run --locked -p omnicaliber-cli -- check \
  --config examples/charts/vega-lite-policy.json \
  examples/charts/vega-lite-pie.json \
  examples/charts/vega-lite-truncated-bar.json \
  examples/charts/vega-lite-dual-axis.json
```

| Fixture                        | Finding                                                                | Why                                                                           |
| ------------------------------ | ---------------------------------------------------------------------- | ----------------------------------------------------------------------------- |
| `vega-lite-pie.json`           | `omnicaliber/json-schema` (no pie)                                     | `mark: "arc"` encodes quantity as angle and area, the least accurate channels |
| `vega-lite-truncated-bar.json` | `omnicaliber/json-schema` (zero baseline) and `omnicaliber/no-em-dash` | A bar with `scale.zero: false` inflates ratios; the title also has an em dash |
| `vega-lite-dual-axis.json`     | `omnicaliber/json-schema` (dual axis)                                  | `resolve.scale.y: "independent"` puts two series on unrelated y scales        |

The `omnicaliber/no-em-dash` finding on the truncated-bar fixture comes from
`structured.fields: ["$.title"]`: the existing prose rules apply to chart text
(titles, axis titles, tooltips) just as they do to any other string. A chart
without a title exits 2, because the selector matches nothing in that file.

## Deterministic rules over Chart.js specs

```sh
cargo run --locked -p omnicaliber-cli -- check \
  --config examples/charts/chartjs-policy.json \
  examples/charts/chartjs-pie.json \
  examples/charts/chartjs-truncated-bar.json
```

| Fixture                      | Finding                                   | Why                                                    |
| ---------------------------- | ----------------------------------------- | ------------------------------------------------------ |
| `chartjs-pie.json`           | `omnicaliber/json-schema` (no pie)        | `type: "pie"` (also catches `doughnut`)                |
| `chartjs-truncated-bar.json` | `omnicaliber/json-schema` (zero baseline) | A bar chart with `options.scales.y.beginAtZero: false` |

## Multimodal Jev on a rendered chart

The visual rule renders the SVG chart offline and asks a vision model about
visible defects, returning a calibrated probability per judgment. This is the
same image-plus-text decision path the [image](../../README.md#lint-text-in-png-and-jpeg-images)
and SVG visual rules use. It needs installed fonts to render the text and an
`OPENROUTER_API_KEY` for the provider.

```sh
cargo run --locked -p omnicaliber-cli -- check \
  --config examples/charts/chart-visual.json \
  examples/charts/bar-chart.svg
```

`bar-chart.svg` places long district names under narrow bars so the x-axis
labels overlap, and positions the title above the top edge so it is clipped.
`omnicaliber/svg-visual-decision-model` reports `overlapping_text` and `clipped_text` judgments with
their probabilities; the central confidence threshold decides which reach the
gate. Overlapping and clipped labels are among the most common real chart
defects.

The same rule also asks whether the rendered chart is a pie or doughnut chart
(`pie_chart`) and warns if so, because a pie encodes quantity as angle and area,
which are judged less accurately than the position and length a bar chart uses.
Classifying a whole image as a pie is a single, reliable question, unlike the
general chart detection and axis extraction left as future work.

```sh
cargo run --locked -p omnicaliber-cli -- check \
  --config examples/charts/chart-visual.json \
  examples/charts/pie-chart.svg
```

`pie-chart.svg` is four wedges, so `omnicaliber/svg-visual-decision-model` returns a high `pie_chart`
probability with the message recommending a bar chart. The remaining
chart-specific visual questions (3D distortion, an apparent truncated baseline,
color-only series encoding, chartjunk density) are the natural next step and are
discussed as future work in the survey.

## Policy provenance

These configurations are independently written house policies illustrating
published guidance. They are not imports of any product's ruleset.

| Source                                                                                                                                                                                                  | Policy here                                                                    |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------ |
| Cleveland and McGill (Graphical Perception, JASA 1984) and [Stephen Few, Save the Pies for Dessert](https://www.perceptualedge.com/articles/visual_business_intelligence/save_the_pies_for_dessert.pdf) | Warn on pie, doughnut, and arc marks; prefer position or length                |
| Tufte, graphical integrity and the lie factor                                                                                                                                                           | Require a zero baseline for bar and area (length) encodings                    |
| [Tonglet et al., Is this chart lying to me? (ACL 2026)](https://arxiv.org/html/2508.21675)                                                                                                              | Dual-axis and truncated-axis are named misleaders checkable from axis metadata |
| [Draco, visualization design knowledge as constraints](https://idl.uw.edu/draco)                                                                                                                        | Hard constraints map to errors, soft constraints to warnings                   |

The zero-baseline rule is conditioned on mark type: it applies to bar and area
(length encodings) and not to line or point (position encodings), where a
non-zero baseline is legitimate.
