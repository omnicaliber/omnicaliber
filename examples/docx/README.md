# DOCX prose extraction

The Rust `docx::Xberg` adapter implements the first integration proposed in the
DOCX research. It runs an installed Xberg
1.5.5 CLI without changing this project's Rust toolchain. Install that exact
release from [Xberg's distributions](https://github.com/xberg-io/xberg/releases/tag/v1.5.5).
The adapter rejects other versions because conversion behavior affects evidence.

From the repository root:

```sh
cargo run --locked --example docx-extractor -- examples/docx/sample.docx > /tmp/docx.json
cargo run --locked -p omnicaliber-cli -- check \
  --config examples/docx-prose.json /tmp/docx.json
```

The example reports an em dash and a repeated sentence. The linter exits 1 for
these findings. Supply an executable path as the extractor's second argument
if Xberg isn't on PATH. Extractor failures exit 2. Successful extraction with
warnings also exits 2, but writes usable output first. Inspect that output and
run the rules even when extraction reports warnings; retain both exit statuses
in automation. A failed extraction that writes no output must fail the workflow.

The JSON envelope records the original DOCX digest, exact converter stdout and
its digest, converter version, settings, diagnostics, and the complete decoded
result. The rules select `result.content`. Their locations address this generated
JSON. They do not identify Word paragraphs, XML nodes, pages, or editable DOCX
ranges. Structured nodes remain available in `result.document` for inspection,
but their IDs are also derived.

## Scope

The adapter requests plain text and structured output, including headers,
footers, and footnotes. It excludes hidden text and comment bodies, disables
quality processing and repeated-text stripping, and uses Xberg's own treatment
of tables, endnotes, text boxes, fields, and tracked revisions. It doesn't
calculate fields or select a revision policy. These behaviors need broader
fixture validation before any document-wide completeness claim. Warning-free
output means only that the provider reported no warnings.

OCR, embedded-image OCR, model calls, and cache reuse are not configured.
Project and user configuration discovery is disabled. Both command output pipes
and input bytes have a 64 MiB limit. Each command has a 60-second deadline by
default. The library lets hosts choose another deadline.

The sample checks apply to extracted text only. They cannot prove that the
original DOCX has no prohibited terms, contains every required section, or has
valid heading adjacency. The main CLI also checks DOCX prose directly when the
configuration names the extractor, as in
`{"extractors": {"docx-text": {"backend": "xberg"}}}`. Those runs report
Xberg's node locations rather than JSON coordinates, and they exit 2 because
coverage stays unverified.

Regenerate the deterministic fixture with:

```sh
python3 examples/docx/generate.py
```

Run the optional real-provider test with:

```sh
XBERG_EXECUTABLE=/path/to/xberg cargo test --locked -p omnicaliber-core \
  --test docx real_xberg -- --ignored
```

The fixture contains `Café & tea` split across formatted runs, an em dash, a table between
paragraphs, a repeated sentence, and hidden text. Extraction should preserve the
split word and block order and omit `Hidden draft.`. This is a smoke fixture;
the research's larger acceptance matrix remains necessary before adopting Xberg
as a default extractor.
