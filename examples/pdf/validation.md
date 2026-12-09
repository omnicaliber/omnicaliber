# Live Jev validation

On 2026-12-05, three uncached runs of all eight PDF fixtures sent 27 page
requests to `typesafe/jev-1.14` through OpenRouter. Each request asked the four
existing visual questions. At the default 0.8 threshold, every run flagged both
defects in `rendering-defects.pdf` and no visual defects on the other eight
pages. These synthetic fixtures exercise the integration; one positive page is
not enough to calibrate a production threshold.

## Scores

Ranges cover the three runs. Full scores are in [validation.csv](validation.csv).

| Fixture               | Page | Overlapping text | Clipped text |
| --------------------- | ---- | ---------------- | ------------ |
| rendering-defects.pdf | 1    | 0.97 to 0.98     | 0.97         |
| unsafe-redaction.pdf  | 1    | 0.02             | 0.11 to 0.12 |
| removed-text.pdf      | 1    | 0.02             | 0.09 to 0.11 |
| release-draft.pdf     | 1    | 0.01 to 0.02     | 0.02         |
| two-columns.pdf       | 1    | 0.01             | 0.02         |
| rotated.pdf           | 1    | 0.02             | 0.04         |
| mixed-pages.pdf       | 1    | 0.02             | 0.03         |
| mixed-pages.pdf       | 2    | 0.02 to 0.03     | 0.30         |
| no-native-text.pdf    | 1    | 0.02 to 0.03     | 0.25 to 0.28 |

Anatomy scores were at most 0.03 and pie-chart scores were 0.01. The black-box
examples produced similar visual scores even though only one retained the
confidential text. Local `omnicaliber/pdf-covered-text` and `omnicaliber/preferred-terms` checks found
that retained content. A visual pass cannot establish safe redaction.

The combined runs exited 2 because the deliberately text-free pages reported
incomplete native-text coverage. All 27 visual requests succeeded, and native
findings remained available alongside those coverage errors.

## Rendering correction

The initial nine-page run returned HTTP 400. A diagnostic request exposed
`Invalid image dimensions.` The original 1600-pixel longest edge exceeded
[Jev's documented maximum of 1568 pixels](https://docs.typesafe.ai/images).
A 1024-pixel diagnostic succeeded; the page renderer now uses 1568 pixels to
retain more detail, and the three complete runs used that corrected size.
The real Poppler regression test checks the resulting dimensions.

Very narrow pages can still fall below the provider's 280-pixel minimum on
one side. Provider rejection remains an explicit evaluation error. Padding or
tiled review would need separate evidence and quality validation.

## Cost and reproduction

The 27 successful page calls reported $0.006212430 in total. The successful
1024-pixel diagnostic reported $0.000103614, for $0.006316044 in reported cost.
The initial nine requests and one rejected diagnostic supplied no usage or cost
metadata, so their charge is unknown. Keeping the initial $0.186754818 estimate
and a $0.03 reserve for the rejected diagnostic puts conservative accounting
below $0.23, within the authorized $2 validation budget.

Each batch used a $0.50 admission budget, a $0.02/request reserve, and
[OpenRouter's listed price](https://openrouter.ai/typesafe/jev-1.14) of
$0.042 per million input tokens with free output. The fixed reserve is a
validation precaution, not a provider fee. Successful responses replaced
estimates with reported charges. Caching was disabled.

From the repository root, repeat a batch with installed Poppler and an
`OPENROUTER_API_KEY`:

```sh
cargo run --bin omnicaliber -- --no-env-file --no-cache \
  --config examples/pdf/combined.json --pdf-image-mode pages \
  --budget examples/budget.json5 --accounting-report /tmp/pdf-accounting.json \
  --show-low-confidence --output-format json examples/pdf/*.pdf \
  > /tmp/pdf-findings.json
```

The example budget is $0.10 and omits the extra validation reserve. The model,
questions, rasterization, and provisional threshold can all affect these scores.
