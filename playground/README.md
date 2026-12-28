# Browser playground

Open the [documentation](https://www.omnicaliber.com/) and
select **Browser playground**.

The playground opens on **One rule, three views**. Choose **Run checks**
to try it locally. The example picker starts with the same experiments as
the buttons above it.

- **One rule, three views** checks “guarantees” in Markdown prose, a Rust comment
  and a picture of an ad. Select a finding in each file. The same rule points
  to a word in the source or a box in the image. Inline code and string literals
  stay outside the prose view.
- **Inspect a claim** opens a travel guide with a mistake. Open **Semantic
  overlay** after the run and select **Properties** for the claim. You can see
  what the engine extracted without a key. With a provider ready, run again to
  see the model’s assessment. The model has no web evidence.
- **Read a scanned PDF** shows how one rule finds words on both a native text
  page and a scanned page. Compare the extraction steps under the findings.
- **Try a local model** compares two refund policies. Give them the same
  deadline and run again to see how the scores change.

The playground uses the shared Rust engine in a Web Worker. OpenRouter decisions
are optional and use a visitor's session-only key. It supports UTF-8 text,
Markdown, MDX, code, structured records, and TOML, plus the binary formats below.
The file extension selects the same reader as in the CLI: `.txt` is plain text
without Markdown syntax, and only the line limit and checks of linked values and
comments read TOML. Each
text file is limited to 256 KiB; a selection can contain 10 files.

The shared example picker and uploader support these local checks:

| Input                     | Browser execution                                                                 | Evidence and limits                                                               |
| ------------------------- | --------------------------------------------------------------------------------- | --------------------------------------------------------------------------------- |
| JSON, JSONL, YAML, CSV    | Shared Rust schema, numeric, date, and uniqueness checks                          | Original source ranges and record/field identities; 256 KiB per source and policy |
| Rust, JS, TS, TSX, Python | Shared Rust comment extraction with Oxc and tree-sitter                           | Comment bodies only, mapped to source lines; parse errors stay visible            |
| PNG, JPEG                 | Tesseract.js English OCR followed by shared prose rules                           | Recognized word boxes and extraction scores; at most 16 million pixels            |
| Audio                     | Quantized Whisper Tiny English followed by shared prose rules                     | Approximate transcript time intervals; at most 30 seconds                         |
| PDF                       | PDF.js native text, or OCR of rendered pages without any, then shared prose rules | Page with extracted text run or OCR word box; first 10 pages only                 |
| DOCX                      | Mammoth text extraction followed by shared prose rules                            | Derived text only; original node locations unavailable                            |
| Chart type                | Quantized MobileCLIP-S0 with five candidate labels                                | Whole-image evidence and relative label scores                                    |
| Passage comparison        | Quantized MobileBERT-MNLI                                                         | Both input passages and entailment, neutral, and contradiction scores             |

Binary uploads are limited to 10 MiB. Extracted prose checks accept 256 KiB of
UTF-8 text. Images, audio, and documents retain the SHA-256 identity of the supplied
bytes. Passage comparisons hash the pair of input strings. Chart and comparison
scores are experimental, uncalibrated assessments, not production rule findings.
There is no inference upload or API key for these demos.

PDF extraction reads a page with OCR only when the page has no native text. It
does not inspect images on other pages, annotations, or redaction safety. DOCX extraction does not inspect layout, images, or revisions. Scope
omissions and failures remain visible alongside completed findings. Original
coordinates are never inferred from flattened DOCX text. Extracted text is literal
prose; Markdown syntax and suppression-looking comments do not exclude it.

Open **Native workflow reference** below the editor to browse CLI examples
without changing your files or results. Try checking skill names in `AGENTS.md`,
resolving published links against Markdown pages, or testing a plugin with two
workflow files.

Choose a browser example to load its content and check presets. Uploading files
preserves the current checks.
Cancel a run before changing examples.
Sample data and policies come from repository fixtures. The short audio sample is
synthetic speech of the repeated-prose example, generated with macOS `say` and
converted to 16 kHz PCM WAV. OCR uses a canvas-generated text sample.

## Chained extraction

"Scanned PDF · Read pages, then check the text" loads a PDF with one page of
native text and one page that is only an image. The playground renders the second
page at the CLI's size, reads it with Tesseract.js, and runs the same prose rules
over both pages. Each finding on extracted text names its extraction steps with
the CLI's [derivation names](../docs/requirements/cli.md#format-views), such as
`pdf-text` or `pdf-rendered-pages → image-ocr`. Original file outlines the words
that a selected OCR finding cites.

The playground picks these steps itself: it doesn't read a rule's `derivations`
setting or run configured extractors. It doesn't read images embedded in DOCX
files. A page that fails to render or to be read leaves the run incomplete and
keeps findings from the other pages.

## Linked files and TODOs

Choose "Markdown · Broken page and stale heading" and run checks.
`omnicaliber/references-exist` maps `/guide/` to `docs/` in this example.
Select the stale link in the findings, then add `## Start` below `# Setup` in
`docs/install.md`. Run checks again. Only the missing upgrade page remains.

To check your own links, upload the Markdown files together. The browser
usually supplies just the filenames, so `[Install](install.md)` can resolve
but `[Install](docs/install.md)` needs the relative path. If a target is
absent from the upload, the playground tells you which file to include.

`omnicaliber/sync` compares values that `omnicaliber-sync` comments link across
Rust, JavaScript, TypeScript, TSX, Python, JSON, YAML, TOML, Markdown, and MDX
files:

- "Rust and TypeScript · Out-of-sync limit" links one constant in both files.
- "YAML and JSON · Out-of-sync limit" reports a changed key and a missing one.
- "Python and TOML · Out-of-sync timeout" compares values by meaning: Python's
  `10_000_000` matches TOML's `1e7`, and only the timeout is reported.
- "Two Markdown files · Event list out of date" asks the page's AI provider
  whether a linked block still agrees with its labeled list.

A link to a file that isn't loaded is reported as not checked. Co-change
against a base commit needs repository history and runs only in the CLI.

The TODO examples check comments that wait on something. `omnicaliber/todo-date`
reports past dates using the page clock. `omnicaliber/todo-issue` looks up each
referenced GitHub issue with an unauthenticated request from the page to
`api.github.com`, so running the "TODOs waiting on upstream issues" examples
contacts GitHub. A rate limit or network failure leaves that TODO not checked.
"TODOs waiting on the world" runs only the AI gate in the browser; verifying a
condition needs the CLI's web-grounded verifier.

## Document policy

"Markdown · Front matter, headings, addresses, and length" checks one document with four
rules. `omnicaliber/front-matter-schema` checks its metadata,
`omnicaliber/heading-increment` its outline, and `omnicaliber/email-address-policy` its
addresses. These three read only Markdown and MDX. `omnicaliber/max-lines` limits the
number of lines in any text file, including code, records, TOML, and `.txt`. A file that
doesn't parse still gets its line count.

Select the finding for `ownre` to highlight just the misspelled key. Rename it
to `owner` and run the checks again. The schema still flags `in review` because
the status must be `draft` or `approved`.

## MDX

"MDX · Prose inside components" checks paragraphs nested in JSX elements, which
Markdown would read as code. It also checks a TODO in a JavaScript comment.
Malformed MDX fails the file with a line and column.

Some malformed MDX can crash the parser, which stops the engine. The page reports
that file as failed and starts the engine again for the next one.

## Local AI availability

The Checks panel shows whether Chrome Decisions API is ready, needs a model
download, or is unavailable. Availability checks do not download models. Choose
Download AI model to start preparation from a user gesture. When unavailable,
the page links to the [Chrome developer trial](https://chromestatus.com/feature/5155080092385280)
and explains how to enable the Decisions API flag in supported builds.

With no OpenRouter key, enabled AI checks use Chrome's ready on-device model.
Adding a key selects OpenRouter; a failed remote request does not switch to
Chrome. Both providers use the shared rules on Markdown or extracted text.
Chrome results identify their model as `chrome/decisions-api` and have no API
charges. Neither provider supplies web evidence for claims in this demo.

## Shared checks

The Checks panel lists content checks from the engine catalog. Active and disabled checks
appear beside checks requiring OpenRouter. Expanding Checks shows applicable rules. Turn on Show non-applicable to include
other rules with muted styling and an explanation of their file-type or browser
limitations. Each rule shows its file types and analysis scope in an
Applies to line. Search by name, purpose, or file type, or turn on Show
non-applicable to include the rest of the catalog. Filters do not change enabled checks. For multiple files, each
rule shows which files it can check.

General examples enable local checks with editable settings. Em Dash
Frequency uses a limit of one per 1,000 words; the overlapping No Em Dash check
starts off. Front Matter Schema
and Email Address Policy start off because their settings depend on your project. Record checks
start with example selectors for `id`, `lower`, `upper`, `start`, and `end`;
change those selectors for your own data. AI checks start checked and run when the
selected provider is ready. An example of specific checks, such as the sync
examples, starts with only those checks. Experimental model checks require opt-in or selecting
their dedicated example.

Choose a rule's settings icon to edit its JSON options and inspect its schema in a right-side drawer. The engine
validates enabled applicable rules before allowing a run. For preferred terms,
use options such as `{"terms":{"blacklist":"denylist"}}`. Finding policy controls
set severity and supported confidence thresholds. Low-confidence findings remain
visible with a label.

The single AI settings button opens the shared connection drawer. Rules that require a key show Off · requires OpenRouter. Close or Escape returns to the page;
edits and the session key remain available.

The review workspace separates original files from extracted text. Select a
finding to highlight its source; use the tabs to compare that evidence with the
original. Results separate findings, checks that ran without a conclusion (Not
determined), failures (Couldn't finish), and AI checks without a provider (Not
run). Run details
contains model scores, coverage and extraction limits, including what was not checked. File
switching appears when multiple inputs are loaded.

Editable text uses Edit source and Highlighted source tabs, showing one view at a
time. Selecting a finding opens Highlighted source; Edit source returns to the
editor. A Results / Semantic overlay toggle selects the right-hand inspector.
Both inspectors reference the source on the left; selecting a finding or semantic
item opens Highlighted source. The semantic inspector shows structure and claims
beside the document. Each item with properties provides a Properties action that
opens a right-side drawer; selecting the item itself only highlights its source.
The overlay uses compact filters and one collapsed Extraction details section.

The semantic overlay also shows claim candidates from image OCR, audio
transcripts, and PDF or DOCX text. Selecting a claim highlights its extracted
text and mapped image boxes, audio intervals, or PDF pages when available.
DOCX locations remain derived text only. OpenRouter claim analysis uses the same
literal text as local checks; Markdown syntax does not exclude claims.
Candidates remain unverified until an enabled check evaluates them. Extraction
omissions and failures remain visible in the overlay.

The brand-ad image example checks configured preferred terms and exposes its
claims for inspection. Enable an AI check to evaluate them with a provider. Unavailable checks are greyed out and listed as not
run in results.
These checks review extracted wording, not visual branding or tone of voice.

PDF originals use a local page preview with page navigation.

Run checks starts all enabled applicable checks for the loaded files. Editing
content or settings clears stale results and requires another run. OpenRouter
rules require a session key; the run controls disclose the selected provider and
any API budget. The AI provider selector offers Automatic, Local AI, and
OpenRouter. Automatic prefers a configured OpenRouter key, then a ready Chrome
model. Explicit choices never fall back to another provider.
Extracted text uses the selected prose rules and options, including enabled
OpenRouter checks.

See the workflow research for the
competitor patterns adopted and rejected in this design.

## Local models and downloads

The build copies Tesseract runtime files, English language data, and PDF.js image
decoders from locked npm packages into same-origin static assets. Model inference uses Transformers.js and
single-threaded ONNX Runtime WASM in a dedicated worker. Model weights load only
after Run checks and use these pinned revisions:

| Model                            | Revision                                   |
| -------------------------------- | ------------------------------------------ |
| `Xenova/whisper-tiny.en`         | `79fb389fc764e7c395bd330e9531d9d32ada7049` |
| `Xenova/mobileclip_s0`           | `757d59c9c6870a76a4b0306f05f5061bca15c39f` |
| `Xenova/mobilebert-uncased-mnli` | `8b0ea66ab7b190bba77418ba03b67d69cfc9a1ee` |

Transformers.js caches downloaded model assets in browser storage when available.
Documents and transcripts remain in memory. Cancellation terminates the inference
worker; a later run creates another worker and can reuse cached model files.
No WebGPU device is required. Browser memory and CPU speed affect performance;
loading all models at page startup is deliberately avoided.

The real-model smoke tests exercise the supplied examples, not model calibration.
Whisper can misrecognize words, and MobileCLIP can divide scores among several
labels even for the supplied pie chart. No precision or recall claim follows from
a successful smoke test. Model sources and their licenses are available in the
[Whisper](https://huggingface.co/Xenova/whisper-tiny.en),
[MobileCLIP](https://huggingface.co/Xenova/mobileclip_s0), and
[MobileBERT](https://huggingface.co/Xenova/mobilebert-uncased-mnli) repositories.

## Build and test

Install the repository's Rust toolchain, Node, and these browser tools:

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.105 --locked
npm --prefix playground ci
cd playground && npx playwright install chromium
```

From the repository root:

```sh
just browser-check
just browser-test
npm --prefix playground run preview
```

Open `http://127.0.0.1:4173`. A server is required for module Workers and Wasm.
`playground/dist` contains static assets only. No server code handles documents.
To use an existing Chrome installation for tests, set `PLAYWRIGHT_CHANNEL=chrome`.
The tests generate native results from shared fixtures and compare them with
independently compiled Wasm results in a browser.

The UI uses TypeScript and Preact components. Vite bundles the page and Worker,
including their Wasm asset URLs. After the first build, use
`npm --prefix playground run dev` for frontend development. Rust changes require
`npm --prefix playground run build` to regenerate the bindings. Generated files
live in `playground/generated`; the deployable output is `playground/dist`.
`just browser-check` builds the bindings before running TypeScript, Biome, and
ESLint. The bridge passes JavaScript objects through `serde-wasm-bindgen`.

To run the real model-download tests in Chrome:

```sh
RUN_BROWSER_MODELS=1 PLAYWRIGHT_CHANNEL=chrome npm --prefix playground test -- tests/models.spec.js
```

These tests download pinned public weights and run local inference. The normal
browser suite covers structured checks, OCR, document extraction, cancellation,
and evidence navigation without downloading these models.

## Hosting

The public repository hosts the playground. Visitors can download the built
HTML, JavaScript, and Wasm.

Its Documentation and browser demo workflow builds the assets and runs the
browser interaction tests on pull requests and `main`. On `main` pushes in the
public repository, it deploys to GitHub Pages together with the
[documentation site](../docs-site/README.md) at `/` and
runs a hosted smoke test that checks an actual rule. Forks skip deployment.

GitHub Pages must be enabled with GitHub Actions as its build source. The
workflow uses the `github-pages` environment and needs `pages: write` and
`id-token: write` only in the deployment job. Static assets use relative URLs,
so a repository subpath works without rewriting the app.

To smoke-test another deployment:

```sh
DEMO_URL=https://example.org/demo/ npm --prefix playground test -- tests/demo.spec.js -g 'runs the actual Wasm rule'
```

## Provider and privacy

The endpoint is `https://openrouter.ai/api/alpha/decisions`. The Worker supplies
`Authorization: Bearer` and `Content-Type: application/json`, rejects redirects,
and omits cookies. The Rust provider owns candidate selection, answer validation,
retries, deadlines, and cost accounting. Each attempt has an abort handle tied
to its Rust future; dropping a timed-out request also aborts its fetch. Response
headers reach Rust before body reads so rate-limit cooldowns apply immediately.
The key is held only in memory and is never exported. Clear key also cancels the active request.

The existing [one-way-door artifact](https://toddschiller.com/artifacts/one-way-door/)
uses the same direct browser fetch pattern. A preflight against the exact
Decisions endpoint returned HTTP 204 with wildcard origin and the required
headers on 2026-12-04. An unauthenticated POST returned HTTP 401 with CORS headers.
A browser run from the deployed GitHub Pages origin also received readable HTTP
401 responses from the exact endpoint using a deliberately invalid key, retained
local findings, and cleared the key on reload. No valid credential was used.
Browser tests cover
success, authentication failure, retries, malformed answers, budgets, and
cancellation with controlled responses.

The budget applies separately to each applicable file. Editing settings makes no
provider requests. A failed
or cancelled remote run retains local findings and reports incomplete remote
coverage. Estimates use editable assumptions; provider usage is reported
separately. The OpenRouter controls support text Jev decisions only. It does not silently use
a proxy or substitute a different provider.

Native process adapters, persistent engine verdict caches, and arbitrary URL
fetching are outside the browser runtime. The local demonstration models are
separate from the production decision-provider contract and require calibration
before use as production policy judgments.

## Performance observations

On an Apple M1 Max with Chrome 158 and macOS 27.2.1, a fresh browser context
served over localhost reached its first finding in 292 ms. The Wasm file was
about 5.13 MB, or 1.61 MB with gzip. Linking the code grammars
([ADR 0051](../docs/decisions/0051-shared-source-code-extraction.md)) later added
about 0.5 MB gzipped to an optimized engine. An 11,008-byte prose fixture took
6.8 ms median and 7.3 ms p95 across 30 warm runs. Wasm linear memory after those
runs was 5,308,416 bytes; this excludes the browser, JavaScript heap, and Worker
overhead. Measurements were taken during other local builds.

At a 390 x 844 viewport with Chrome's 4x CPU throttle, startup was 434 ms and
warm lint was 29.6 ms median / 33.2 ms p95, with the same linear memory size.
This is desktop emulation, not a measurement on a physical phone. Localhost
startup excludes public-network download latency. Reproduce these observations
with `PLAYWRIGHT_CHANNEL=chrome node playground/measure.mjs`; set `DEMO_URL` to
measure a hosted deployment.
