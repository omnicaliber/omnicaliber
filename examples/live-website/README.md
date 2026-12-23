# Accessibility and prose on a live website

These pages deliberately contain findings so you can try browser accessibility,
prose, and HTML checks together. Serve them over HTTP: each page inserts its main
copy with JavaScript, and the capture host waits for that copy before checking it.
The deterministic checks below need no provider credentials. The optional semantic comparison described later uses a budgeted model call.

Run all commands from the repository root. Install dependencies and build the CLI:

```sh
npm --prefix javascript ci
(cd javascript && npx playwright install chromium)
cargo build --locked --package omnicaliber-cli --bin omnicaliber
```

In one terminal, start the example website:

```sh
python3 -m http.server 8000 --bind 127.0.0.1 --directory examples/live-website
```

In another terminal, capture the page and run both sets of rules:

```sh
node javascript/src/website-cli.mjs http://127.0.0.1:8000/mixed.html \
  --output website-mixed \
  --ready-selector '#ready' \
  --lint ./target/debug/omnicaliber \
  --config examples/live-website/website.json
```

The output directory must not already exist. To check your own website, replace
the URL and choose a readiness selector that identifies its loaded content.
Use a different output directory for each capture. Website evidence includes
full URLs. Keep credentials out of URLs, including queries and fragments.

## Rules and expected results

| Rule                                | Engine            | What the mixed page demonstrates                                     |
| ----------------------------------- | ----------------- | -------------------------------------------------------------------- |
| `button-name`                       | axe-core          | An unnamed order button.                                             |
| `color-contrast`                    | axe-core          | Light gray text on white.                                            |
| `image-alt`                         | axe-core          | A notebook image with no alt attribute.                              |
| `region`                            | axe-core          | A paragraph outside any landmark; moderate impact becomes a warning. |
| `omnicaliber/no-em-dash`            | OmniCaliber prose | An em dash in the copy inserted by JavaScript.                       |
| `omnicaliber/repeated-sentence`     | OmniCaliber prose | A duplicated sentence of at least eight words in that copy.          |
| `omnicaliber/html-placeholder-link` | OmniCaliber HTML  | A product-details link whose destination is `#`.                     |

`website.json` selects the three native rules with error severity and four axe
rules, and pins the optional axe plugin. All selections use qualified IDs.
Add `--rule axe-core/image-alt --rule omnicaliber/no-em-dash` to run only those two.
Set exclusions in rule options, for example `"axe-core/button-name": {"exclude": ["#third-party-widget"]}`. Unknown rules and options fail before navigation.

Repeat the capture command with these URLs and output directories:

| Page          | Output directory | Expected combined exit | Expected result                                                                                  |
| ------------- | ---------------- | ---------------------- | ------------------------------------------------------------------------------------------------ |
| `mixed.html`  | `website-mixed`  | 1                      | Accessibility violations and all three configured Rust findings.                                 |
| `clean.html`  | `website-clean`  | 0                      | The selected checks pass or are inapplicable. This does not establish accessibility conformance. |
| `review.html` | `website-review` | 2                      | Gradient contrast needs manual review; the prose finding remains reportable.                     |

Unexpected capture or analyzer errors also exit 2. Observed DOM changes can
require review; the host does not freeze the page during capture and analysis.

## Inspecting the evidence

The browser host writes accessibility findings and incomplete judgments to
`providers/axe-core/report.json`, with full engine results in `providers/axe-core/raw/accessibility-N.json`.
The manifest records hashes, readiness, scope, and completion. Rust diagnostics
print to the terminal and name `rendered.html` with locations in that saved HTML.
The command does not combine Rust diagnostics into the accessibility JSON file.

To save the prose and HTML results as JSON without navigating again:

```sh
./target/debug/omnicaliber check --config examples/live-website/prose.json \
  --output-format json website-mixed/rendered.html > website-mixed/content-report.json
```

This command exits 1 because the fixture intentionally fails those rules.
Compare `source.html` with `rendered.html`: the hydrated paragraphs only appear
as body content in the latter. The Rust HTML adapter excludes script text, so
JavaScript string literals in the server response do not count as prose.

Prose checks consume the saved main-frame light DOM. They exclude scripts,
styles, code, and elements with the `hidden` attribute, but do not evaluate CSS
visibility. Attribute text, frame contents, and shadow-root contents are outside
this prose view. Axe may analyze open shadow roots; that does not expand prose
coverage or provide saved DOM evidence for those nodes. See the
[HTML extraction contract](../../docs/requirements/html.md) and
[website contract](../../docs/requirements/websites.md#browser-accessibility-analysis).

Accessibility baselines and suppressions are unsupported. No fixes are applied.
The checked-in pages also serve as fixtures in the browser test suite:

```sh
OMNICALIBER_BIN="$PWD/target/debug/omnicaliber" npm --prefix javascript run test:website
```

## Does the alt text describe the image?

`image-alt` checks for a text alternative. It does not establish whether that
text refers to the image. Both `clean.html` and `unrelated-alt.html` pass that
presence check, but the latter describes the red notebook as a lighthouse.
`functional-alt.html` uses "View notebook details" on a linked image: functional
text can be appropriate without listing the visible objects.

To compare the displayed pixels with alt text and nearby page context, configure
an image-capable OpenRouter decision model and `OPENROUTER_API_KEY`, then run:

```sh
node javascript/src/website-cli.mjs http://127.0.0.1:8000/unrelated-alt.html \
  --output website-unrelated-alt --ready-selector '#ready' \
  --lint ./target/debug/omnicaliber \
  --config examples/live-website/website-semantic.json --budget examples/budget.json5
```

The budget file has illustrative prices and a $0.10 ceiling per native invocation; replace its model
and prices with your provider's assumptions. `website-semantic.json` enables
`omnicaliber/image-alt-decision-model` alongside the prose/HTML and axe rules. The browser plan
passes resolved native rule options to the CLI; provider credentials come from
the environment and the shared CLI defaults. The browser host reads normal rule
requirements to select its captures. Add `--rule omnicaliber/image-alt-decision-model` to check only
that rule; there is no dedicated semantic-check flag or subcommand.
The shared decision client provides caching, deadlines, retries, and accounting.
The text-only System One provider cannot perform this comparison.

The `omnicaliber/image-alt-decision-model` rule should flag the lighthouse description. The correct
and functional descriptions are acceptable examples. Model judgments are not
fixed test expectations: the provisional thresholds have not been calibrated.
Missing or empty alternatives are omitted from this comparison and recorded;
use `image-alt` for missing alternatives and review decorative purpose manually.

Inspect the native diagnostics, `model-accounting.json`,
`image-alt-contexts.json`, and individual `images/alt-N.png` captures.
Mismatches and inconclusive errors include both probabilities and prepared-image
identity. The model receives an aspect-preserving fit within 1568 pixels per
side, padded with white to at least 280 pixels per side; captured originals
remain unchanged. An assessability score below 0.8 or mismatch between 0.2 and
0.8 produces an inconclusive error and exit 2. A clear mismatch exits 1 under
the example's error severity. Consistent alternatives produce no finding.

Re-evaluate saved pairs with the same ordinary rule selection and reporting:

```sh
./target/debug/omnicaliber check --format website --rule omnicaliber/image-alt-decision-model \
  --config examples/live-website/semantic.json --budget examples/budget.json5 \
  --accounting-report website-unrelated-alt/model-accounting.json \
  --output-format json website-unrelated-alt/image-alt-contexts.json \
  > website-unrelated-alt/content-report.json
```

This uses the standard native findings JSON. Incomplete judgments are also
reported on stderr and return exit 2, as for other native rules. The library's
comparison API returns full judgments, including consistent alternatives.

The comparison covers visible main-document `img` elements, using an element
screenshot and captured title, heading, nearby text, and link destination. It
checks clear semantic contradictions, not comprehensive alternative quality or
WCAG conformance. Frames, shadow DOM, CSS background images, and unloaded lazy
images are outside coverage. Context limits, missing pixels, hash mismatches,
observed DOM changes, and provider failures remain incomplete results. Animation
and CSS-only changes are not frozen; inspect the captured pixels when reviewing
a finding. Neither this rule nor axe proves a page accessible.

## Recheck saved evidence

Use a local ruleset to check the saved HTML without reopening the page.

```sh
node javascript/src/website-cli.mjs --replay website-mixed \
  --lint ./target/debug/omnicaliber --config examples/live-website/prose.json
```

With the original website policy, replay names the axe rules that need a live
browser and exits 2. It still reports prose findings. Replay checks hashes
before using saved files. Use trusted captures and policies. A model rule
can still call its provider.

## Audit the deployed documentation

From the repository root, check the pages in the documentation sitemap.
This example uses deterministic rules. Choose a new directory for each run.

```sh
node javascript/src/website-cli.mjs \
  --sitemap https://www.omnicaliber.com/sitemap-index.xml \
  --output docs-audit --lint ./target/debug/omnicaliber \
  --config examples/live-website/prose.json
```

Read `docs-audit/batch.json` to match each numbered directory to a listed URL.
Check discovery separately from the page totals. If a child sitemap fails,
every known page could pass while part of the inventory remains unknown.
Trust the sitemap and its pages before running a browser against them.
The host checks the origin of listed URLs but allows page redirects.

Recheck just the placeholder links without opening a browser or fetching
the sitemap again.

```sh
node javascript/src/website-cli.mjs --replay-batch docs-audit \
  --lint ./target/debug/omnicaliber --config examples/live-website/prose.json \
  --rule omnicaliber/html-placeholder-link
```

The [batch limits](../../docs/requirements/websites.md#sitemap-discovery-and-coverage)
bound the work. An incomplete audit exits 2 even if some pages have findings.
Replay preserves those gaps.

## Check an issue or a Notion page

Choose the website command above to check the visible interface. Choose the
API commands below to check the author's content. Replace the URLs with
resources you can read. Use a fresh private output directory for each capture.
The files can contain private text.

Set `GITHUB_TOKEN` in the environment for private issues. This example checks
every issue for a label and a level-two heading named "Steps to reproduce".
For a mix of bugs and feature requests, use a [resource policy](../resource-policies/README.md)
to require the heading only on issues labeled `bug`.

```sh
node javascript/src/remote-cli.mjs github https://github.com/OWNER/REPO/issues/123 \
  --output issue-capture --lint ./target/debug/omnicaliber --config examples/remote.json
```

Set `NOTION_TOKEN` for an integration that can read the page. The same policy
checks the page title and looks for em dashes in nested text blocks. For a
finding on a block, append a hash sign and the filename without `.txt` to
the page URL. A failed subtree still allows findings on other blocks.

```sh
node javascript/src/remote-cli.mjs notion https://www.notion.so/Notes-0123456789abcdef0123456789abcdef \
  --output page-capture --lint ./target/debug/omnicaliber --config examples/remote.json
```

Omit both lint options to capture only. To try a different policy against
the saved inputs, replace the config in this command. Use `page-capture`
instead for the Notion example.

```sh
node javascript/src/remote-cli.mjs replay issue-capture \
  --lint ./target/debug/omnicaliber --config examples/remote.json
```

Check `manifest.json` for the retrieval scope, file hashes and failures.
Exit 2 indicates incomplete evidence or execution failure. Exit 1 means a
finding reached the configured severity threshold.
