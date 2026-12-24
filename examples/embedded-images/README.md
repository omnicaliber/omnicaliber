# Check embedded chart images

These files contain the same raster pie chart in a PDF and a DOCX. Each document
has one embedded image. The PNG is included so you can inspect the source pixels.
The fixtures use no masks, external resources, or native Word charts.

Run these commands from the repository root. Install Poppler for PDF extraction:

```sh
brew install poppler
```

Preview classification and visual checks without API credentials or model calls:

```sh
cargo run --locked -p omnicaliber-cli -- check \
  --config examples/conceptual-type-facet.json \
  --rule omnicaliber/image-pie-chart-decision-model \
  --plan --budget examples/budget.json5 \
  examples/embedded-images/pie-chart.pdf \
  examples/embedded-images/pie-chart.docx
```

This runs both local extractors and prints a planning ledger with four estimated
requests: classification and visual review for each document's image. It does
not produce model judgments. To try DOCX without installing Poppler, omit the PDF
argument.

For live review, supply `OPENROUTER_API_KEY` through the environment or `.env` and
remove the planning flags:

```sh
cargo run --locked -p omnicaliber-cli -- check \
  --config examples/conceptual-type-facet.json \
  --rule omnicaliber/image-pie-chart-decision-model \
  examples/embedded-images/pie-chart.pdf \
  examples/embedded-images/pie-chart.docx
```

The classifier should identify both images as charts. The pie chart rule
should report `pie_chart` and suggest bars for precise comparisons. Model judgments and probabilities
can vary. Add `--output-format json` to inspect each finding's `image_origin`,
including its parent document identity and PDF page/image or DOCX relationship.

Try the [Rust command adapter](../image-extractor.rs) to exercise the replacement
protocol with the same local backends:

```sh
cargo build --locked --example image-extractor
cargo run --locked -p omnicaliber-cli -- check \
  --config examples/embedded-images/command-extractor.json \
  --plan --budget examples/budget.json5 \
  examples/embedded-images/pie-chart.docx
```

The example reads stdin, calls the public `ImageExtractor` trait, and writes the
versioned response. Replace its backend to use another extraction method.
[`command-extractor.json`](command-extractor.json) selects it as the `command`
backend for both embedded-image extractors; point `command` at your own
executable to replace it. Relative paths resolve against the config's directory.
The [command protocol](../../docs/requirements/images.md#replaceable-extraction)
describes the required JSON response. Custom commands own their dependencies,
remote access, and extraction charges, including when used during planning.

Regenerate all three fixtures with Python's standard library:

```sh
python3 examples/embedded-images/generate.py
```
