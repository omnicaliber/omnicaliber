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

## Check a rendered SVG

Install the fonts the chart uses and set `OPENROUTER_API_KEY`. The example
config enables two model rules. Select one to send only that question set.

```sh
cargo run --locked -p omnicaliber-cli -- check \
  --config examples/charts/chart-visual.json \
  --rule omnicaliber/svg-visual-decision-model examples/charts/bar-chart.svg
```

`bar-chart.svg` places long district names under narrow bars so the x-axis
labels overlap, and positions the title above the top edge so it is clipped.
The defect rule asks about `overlapping_text` and `clipped_text`.

```sh
cargo run --locked -p omnicaliber-cli -- check \
  --config examples/charts/chart-visual.json \
  --rule omnicaliber/svg-pie-chart-decision-model examples/charts/pie-chart.svg
```

The chart rule asks whether the image primarily shows a pie or doughnut
chart. A `pie_chart` warning suggests a bar chart for precise comparisons.
Both rules default to a confidence threshold of 0.8.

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
