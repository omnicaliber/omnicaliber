---
visibility: public
---

# Live websites and direct retrieval

## Host and invocation

`node javascript/src/website-cli.mjs URL --output DIR` shall capture one HTTP(S)
page into a new directory. Node and the locked Playwright dependency are required.
`npx --prefix javascript playwright install chromium` installs the default
browser. `--channel chrome` shall use an installed Google Chrome instead.
Both channels run headlessly in a fresh browser context with service workers
blocked. The host shall reject embedded URL credentials and non-HTTP(S) entry
URLs. Local development servers are supported. This is a local browser tool;
it does not isolate network access for an untrusted multi-tenant service.

The default `--mode rendered` shall execute JavaScript. `--mode static` shall
disable JavaScript and save the response HTML and requested images. Static mode
still uses a browser. It shall reject `--ready-selector`.

The host shall refuse to reuse an existing output directory. Capture shall not
crawl links, run interaction scripts, or reuse a personal browser profile.
The Rust parsers and Markdown SDK constructors retain their existing contracts.

## Readiness and capture evidence

Navigation shall wait for the load event. `--ready-selector CSS` shall then wait
for the first matching element to become visible. The host shall wait for current
document fonts and eager or already-loaded image decoding before recording
rendered evidence. Unloaded lazy images shall not block capture; they shall
remain explicit incomplete image references in the manifest. The load
event alone does not establish that an application has completed hydration.
Callers checking delayed content should supply a readiness selector.

`--timeout` shall default to 30000 milliseconds and accept 1 through 300000.
Browser launch has that timeout; capture after launch has a separate deadline
of the same duration. `--width` and `--height` shall default to 1280 and 720 CSS
pixels, each accepting 1 through 4096. Device scale shall be 1.

Each successful capture shall save:

- `source.html`: the main navigation's response body, with transport decoding
  performed by the browser. The host shall require `text/html`, valid UTF-8 bytes,
  and a UTF-8 or ASCII HTTP charset when specified. It shall not transcode HTML.
- `images/`: supported image response bodies requested by the browser.
- `manifest.json`: schema version 1, requested and final response URLs, HTTP
  status, mode, browser version, viewport, readiness settings, start and finish
  times, artifact paths, byte lengths, SHA-256 hashes, image URLs, and errors.

Rendered mode shall also save `rendered.html`, `elements.json`, and `page.png`.
The HTML shall serialize the main frame after the readiness waits. The element
snapshot shall record main-frame light-DOM elements in document order, their
attributes, viewport-relative bounding rectangles, display, visibility, and
opacity. It shall record scroll position and the document URL. The screenshot
shall cover the current viewport in PNG format. The manifest shall also record
the document URL after capture, which may differ from the response URL after
client-side navigation.

Captures occur sequentially within one browser session. The timestamps bound
the observation interval; they do not promise an atomic freeze of DOM and pixels.
Animations and late application changes can affect the artifacts. Child frames
and shadow trees are outside the element and serialized-HTML views. Pixels can
include their rendered output. HTML locations refer to the saved file, not to
application templates. Element rectangles do not establish HTML byte locations.

## Referenced images and completeness

Image capture shall retain browser image responses, including selected responsive
images and requested CSS backgrounds. Browser URL resolution shall handle relative
URLs, base elements, and redirects. Image records shall retain redirect-chain URLs
so an original reference can resolve to its final response. Matching shall ignore
URL fragments, which are not sent in HTTP requests, while retaining the original
reference URL in the manifest. Repeated response URLs
shall be saved once. Filenames shall use a hash of the final URL and an extension
selected from the response content type, never an untrusted URL path.

Supported response types are PNG, JPEG, SVG, WebP, GIF, and AVIF. Retention shall
be limited to 100 distinct response URLs, 10 MiB per image, and 100 MiB of image
bodies in total. These are retention limits; Playwright can buffer responses
before the host checks their size. They are not network transfer or process
memory limits.

The manifest shall record each main-frame `img` source, srcset, selected URL,
and loaded state. An unloaded or unsaved selected image shall make the capture
incomplete. Inline data and blob images without a retained browser response are
also incomplete. Referenced-image capture shall not scroll to trigger lazy loading, fetch every
srcset alternative, or reconstruct an offline page with stylesheets and fonts.
Image coverage means the images requested in this page state, not a full website
inventory. Resource HTTP errors, failed requests, JavaScript errors, unsupported
image response types, retention limits, and readiness failures shall be recorded
as capture errors. A failed capture shall preserve its available artifacts and
an incomplete manifest after output directory creation succeeds.

## Lint execution

Without `--lint`, the command shall only capture artifacts. `--lint PATH`
requires `--config` naming a configuration. The host shall resolve that
configuration before opening the browser, using `plugin browser-plan` against the
future saved HTML path. Ordinary `--rule` selections use qualified identities,
including `omnicaliber/no-em-dash`, `omnicaliber/image-alt-decision-model`, and `axe-core/image-alt`.
Omitting selections runs the enabled rules after ordered path overrides.
The plan lists [unrequested defaults](rules.md#default-rules-that-cant-check-a-file)
that cannot check the capture in `skipped`, with each rule ID and reason. It
disables those rules in the saved configuration. Requesting an unsupported
rule in the configuration or with `--rule` fails before capture.

The plan shall partition rules by their required inputs. Live-page modules run
inside the capture session. Worker rules consume retained HTML through
`omnicaliber check --config FILE [--budget FILE] --rule ID`. Native prose/HTML rules consume saved HTML; image rules
consume matching saved PNG/JPEG or SVG artifacts. Selecting an image analysis
without any matching captured artifact shall fail. The native image-alt analysis
consumes paired occurrences. Capture failures prevent ordinary HTML/image lint;
ready image-alt pairs remain evaluable beside their capture failures.

The host shall save resolved native options as `resolved-native-rules.json` and
pass them to the ordinary CLI. `--budget` supplies a per-invocation spending
ceiling, not an aggregate cap across the website command. Provider credentials
and normal model handling remain the responsibility of that CLI.

Exit status shall be 0 for a complete capture with no lint findings, 1 for lint
findings, and 2 for capture, invocation, or lint execution failures. The manifest's
`complete` field describes capture only. Rust diagnostics shall name saved files;
the manifest supplies the relationship to website URLs. Existing accounting,
provider credentials, and rule behavior belong to the invoked Rust CLI.

## Replay of saved website evidence

The website host shall accept `--replay DIR` with `--lint` and `--config` in
place of the URL and capture options. It shall resolve the supplied policy
against the saved HTML path without opening a browser. It shall identify
selected live providers by rule ID and return 2 if any require a browser.
A saved report describes the previous run. Replay shall never count it as
a fresh check. Contextual image checks require the saved image contexts.

On explicit replay, verify the recorded hashes of selected HTML and image
files and check available inputs even after an incomplete capture. Report a
missing or changed input and retain other findings. An incomplete capture
still exits 2. Replay does not prevent a selected rule from contacting its
own provider. Only replay trusted local captures with trusted policies.

## Direct retrieval through APIs

The [API host](../../javascript/src/remote-cli.mjs) shall accept `github` or
`notion`, one HTTPS URL and `--output NEW_DIRECTORY`. Supply both `--lint`
and `--config` to check the capture. Use `replay DIR` with those options to
check it again without contacting the source. Use the website host instead
to check the rendered user interface.

The host shall send credentials only to the selected service's API and refuse
redirects. It shall omit query strings and fragments from source identity,
omit authentication headers from evidence and remove both source tokens
from the environment of the lint process. The host shall limit API retrieval
to 100 requests, 90 seconds and 500 Notion blocks. It shall report exhausted
limits as incomplete.

- For a GitHub issue, fetch the record once. Reject pull requests. Save
  title, state and label names in `issue.json` and the original Markdown in
  `body.md`. A null or empty body produces an empty file. A missing body
  field or failed request leaves the body unavailable. Comments and
  attachments are outside scope.
- For a Notion page, save the title and number and checkbox properties in
  `page.json`. Follow paginated child lists and save the joined plain text
  of each block's rich text under its undashed block ID with a `.txt`
  extension. This excludes formatting, captions, table cells, other property
  types, files, comments, child pages and databases. Report unsupported
  blocks, missing continuations and inaccessible subtrees. A synced copy
  that refers to another block makes the capture incomplete. Report its
  block ID without following the reference outside the selected page.
  Continue checking other blocks. The observation can span multiple edits.

Both hosts shall print the source URL without its query or fragment and the
manifest path. Website captures retain URLs in evidence, so callers must
use credential-free website URLs. The API manifest
records the source kind, resource ID when available, scope, start and finish
times, errors, capture completeness and SHA-256 of each saved input.
Diagnostics name the saved representation. A JSON location identifies the
field, and a block filename identifies the block even if siblings move.
An incomplete run exits 2 and keeps findings from available inputs.
Otherwise the CLI's severity gate determines success or exit 1.

See the [capture and replay examples](../../examples/live-website/README.md).

### Repository fetchers

The API host shall also accept `PLUGIN/FETCHER URL` with `--output`, `--lint`
and `--config`. Invoke [the selected worker](rules.md#source-workers) through
`plugin read-source`. Never choose a command from a URL. Only run trusted
policies and workers. The program inherits the invoking environment and
must enforce its own destination, authentication and redirect policy.
The built-in API limits above apply only to GitHub and Notion.

Save each representation as `source-NAME.FORMAT`. Record the qualified
export, URL, resource ID, scope and coverage errors with the capture.
Keep valid artifacts on partial coverage. A failed exchange leaves an
incomplete manifest without raw worker output. Replay shall verify saved
paths and hashes and run local checks without invoking the fetch operation.
See the [ticket example](../../examples/source-worker/README.md).

## Batch capture and replay

The source defines membership, stable IDs, revisions and discovery errors.
The runner saves evidence supplied during discovery and visits deferred
resources once per ID after discovery. Repeated listings share a capture.
A different URL or revision for the same ID leaves discovery incomplete.
Keep each listing when the source supplies its position.

Record the capture format in `batch.json`. Both hosts report discovery,
capture and evaluation separately. Verify the manifest digest, requested URL
and identity before evaluation or replay. A live check can finish during
capture. Replay uses only the saved evidence and the new policy. Never
retry discovery or retrieval on replay.

### Repository collections

Run `remote-cli.mjs PLUGIN/FETCHER URL --enumerate` with `--output NEW_DIR`,
`--lint` and `--config`. Request one [inventory](rules.md#source-workers)
from the named export. Save the requested URL and the worker's description
of the collection. Discovery has 90 seconds within a five-minute batch.

Save inline evidence without another read. For each deferred item, use
the original fetcher and the listed URL. Never take a command, export or
policy path from the reply. Check the returned ID against the listing.
A revision describes the listing. A later fetch can observe newer content,
so the capture records its own time and hashes. Apply resource policies as
for a single capture. Use `replay-batch DIR` to evaluate saved inputs again.

The [pull request worker](../../examples/github-pulls/README.md) uses both
paths. Drafts and closed requests without a merge supply inline text.
Other requests need a file list to select the verification policy. Keep
this selection in the repository so the host needs no GitHub review logic.

## Batch checks of open GitHub issues

Run `github-issues OWNER/REPO` with `--output NEW_DIR`, `--lint` and
`--config`. The [batch example](../../examples/resource-policies/README.md#check-open-issues)
also selects a reproduction check for bugs. Apply the same checks and
credential restrictions as for one issue.

The GitHub source shall request open issues in creation order, oldest first.
Follow [pagination](https://docs.github.com/en/rest/using-the-rest-api/using-pagination-in-the-rest-api)
even when a page contains only pull requests. Use the next relation to advance
the page number on the fixed API endpoint. Exclude records with
[`pull_request`](https://docs.github.com/en/rest/issues/issues#list-repository-issues).
Check the first observation of each node ID once. Compare the update time,
title, body, labels and state on repeats. Report conflicting revisions as
incomplete. Issues can open or close between requests, so completion means
the source exhausted the visible results during the recorded interval.
It cannot guarantee membership at a single instant.

Run requests and checks serially. Stop discovery on an HTTP error, including
a rate limit, or after 100 requests or 90 seconds including capture writes.
If GitHub reports zero remaining requests, finish the current page and mark
discovery incomplete only if another page is needed. Check saved captures.
Give the batch five minutes including discovery. At the deadline,
stop launching checks and report unfinished work as incomplete.

Save `batch.json` with the repository and filters, discovery interval, errors,
completion flag and resource count. Each entry records the URL, ID, revision
digest, capture manifest digest or save error, and original exit status.
Entry positions start at one and name the capture directories.
`replay-batch DIR` shall verify the capture manifests, identities and artifact
hashes and apply the supplied policy offline without changing the original
report. Keep discovery gaps and continue past missing or damaged captures.

Report discovery completeness separately from the fraction of discovered
resources checked. A successful empty query passes. Unknown membership or
any incomplete check exits 2 even when other checks found violations.
Otherwise return the highest individual exit status.

### Which design choices we adopted and rejected

- Follow [Ansible dynamic inventory](https://docs.ansible.com/projects/ansible/latest/dev_guide/developing_inventory.html)
  by separating discovery from execution. Reject a bare URL list as proof of
  coverage. It cannot distinguish an empty backlog from a failed query.
  Keep discovery in the source and pass the runner observations and errors.
  Repository workers can opt into the same model. A fetcher that only
  handles single resources has no obligation to list them.
- Follow [Cloud Custodian's query and augmentation steps](https://github.com/cloud-custodian/cloud-custodian/blob/master/c7n/query.py).
  Fetch details only when the list lacks evidence. The GitHub fixture makes
  two list requests, including a page of pull requests, and no issue requests.
  Fetching every issue again would cost another request per issue and could
  mix revisions. The Notion fixture makes three calls for one page because
  discovery returns only its identity and URL. The page and its children
  require separate reads.
- Follow [Notion's query status](https://developers.notion.com/reference/query-a-data-source)
  when assessing coverage. Reject a shared rule that treats the last page
  as proof of success. At the query limit, Notion can return
  `has_more: false` with an incomplete status. The
  [fixture](../../javascript/tests/remote.test.mjs) preserves that gap even
  when the page check succeeds. Only GitHub exposes a collection command.

## Resource-aware policies

A feature request and a bug report can have identical Markdown bodies.
A path override sees `body.md` in both. The [API host](../../javascript/src/remote-cli.mjs)
shall let the project use the issue's labels to choose an additional
configuration for its body. This works on the initial capture and on
`replay` without another request to the source.

### Selecting checks

With `--lint` and `--config`, the host shall accept `--resource-policy FILE`.
The file contains a nonempty JSON array. Validate its entries before
retrieval, including entries for other sources. Reject unknown keys, duplicate
IDs and invalid selectors. Each entry has the following fields.

| Field                            | Contract                                                                                                                                                                                  |
| -------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `id`                             | Unique nonempty name using ASCII letters, digits, underscores, hyphens and dots.                                                                                                          |
| `source`                         | Exact capture source, one of `github`, `notion` or a qualified repository fetcher.                                                                                                        |
| `when.artifact`                  | Exact JSON filename allowed for that source.                                                                                                                                              |
| `when.pointer`                   | Nonempty [JSON Pointer](https://www.rfc-editor.org/rfc/rfc6901) starting with `/`. Decode `~1` as a slash and `~0` as a tilde. Follow only the object's own properties or array elements. |
| `when.equals` or `when.contains` | Supply exactly one. Compare a string or boolean for equality, or look for an exact string in an array of strings. Comparisons are case sensitive and preserve types.                      |
| `target`                         | Exact artifact filename allowed for that source. For Notion, `*.txt` selects all verified text blocks.                                                                                    |
| `config`                         | Nonblank path to a trusted CLI configuration, resolved relative to the policy file. The CLI loads it when selected.                                                                       |

The [selector](../../javascript/src/resource-policy.mjs) shall read condition
data from the same bytes that passed the capture hash check. Both the
condition and targets must belong to this capture. Never expand paths,
commands or configuration from resource values. Keep the policy and its
configurations under the same trust requirements as a local lint run.

Reject duplicate object keys after decoding JSON escapes in the policy
file or a condition artifact. A duplicate makes the whole JSON document
ambiguous. Keep the artifact available to base checks. When a Notion
capture reports potentially truncated title mentions, a condition on
`/title` is incomplete even if the saved prefix matches. Conditions on
observed checkbox properties remain available.

Run the base configuration on all verified inputs. For each entry with
the current source, in declaration order, report the policy ID, condition
location and target. Apply the following outcomes independently.

| Observation                                                                                     | Outcome                                                                                                 |
| ----------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------- |
| The condition matches and targets are available.                                                | Run the additional configuration once on the selected targets. Keep the CLI's locations in those files. |
| The condition has the expected type and does not match.                                         | Report a skip. An observed empty label array belongs here.                                              |
| The metadata failed verification, contains invalid JSON, lacks the field or has the wrong type. | Report an incomplete check. Never infer that an unreadable label list excludes a bug.                   |
| A match has no verified target.                                                                 | Report an incomplete check. An observed empty body is available and must still receive a heading check. |

A failed retrieval, verification or check leaves the run incomplete with
exit 2. Keep findings on available targets, including Notion blocks outside
a failed subtree. Otherwise exit 1 if any configuration reaches its severity
threshold, or 0. No entry can disable a base rule or cancel another entry.
The [examples](../../examples/resource-policies/README.md) use separate
configurations so a heading rule runs only once per bug.

### Resource policy comparisons

These design comparisons use documentation and published research.
The [tests](../../javascript/tests/remote.test.mjs) exercise the local host.

| Approach                                                                                                                                                                                                                                                                     | Decision for one captured resource                                                                                                                                                                            |
| ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [AWS Glue Data Quality](https://docs.aws.amazon.com/glue/latest/dg/dqdl.html) supports row evaluation and can mark filtered rows as skipped.                                                                                                                                 | Keep the decision local to one resource and show skips explicitly. Counting a filtered feature request as a successful heading check would exaggerate coverage.                                               |
| [Kyverno preconditions](https://release-1-17-0.kyverno.io/docs/policy-types/cluster-policy/preconditions/) narrow which matched resources receive a rule.                                                                                                                    | Select the source first, then inspect a field. Keep the selector small. Complex conditions and comparisons belong in rule code, consistent with [ADR 0042](../decisions/0042-managed-relationship-inputs.md). |
| [JSON Schema conditionals](https://json-schema.org/understanding-json-schema/reference/conditionals) select a subschema within a JSON instance.                                                                                                                              | Use the existing schema rule when the fields share one record. For a Markdown heading selected by JSON metadata, preserve the Markdown parser, original file and line number.                                 |
| [Bohannon et al., Conditional Functional Dependencies for Data Cleaning](https://www.pure.ed.ac.uk/ws/files/17664269/Bohannon_Fan_ET_AL_2007_Conditional_Functional_Dependencies_for_Data_Cleaning.pdf) restrict consistency requirements to records meeting value patterns. | A label or publication flag can limit where a requirement holds. This host has evidence for a single resource. It cannot establish uniqueness or consistency across a collection.                             |

## Comparisons and evidence

The research survey preceded this
implementation and covers accessibility, SEO, QA, and change monitoring.
[Screaming Frog's rendering controls](https://www.screamingfrog.co.uk/seo-spider/user-guide/configuration/)
motivate recording render readiness separately from response HTML.
[Pa11y actions](https://github.com/pa11y/pa11y) support waiting for element states;
our first host exposes one visible-selector wait.
[Playwright's page API](https://playwright.dev/docs/api/class-page) supplies the
capture operations and discourages network-idle as a readiness assertion.

[Lighthouse](https://developer.chrome.com/docs/lighthouse/overview) separates
collected browser data from audits. Our host similarly saves artifacts for
existing rules. It does not claim Lighthouse performance or accessibility
coverage. [Playwright visual comparisons](https://playwright.dev/docs/test-snapshots)
and [Percy rendering configuration](https://www.browserstack.com/docs/percy/references/config-options)
motivate explicit viewport and browser provenance. This host captures evidence
but does not compare pixels against an approved baseline.

[Capture implementation](../../javascript/src/website.mjs),
[CLI](../../javascript/src/website-cli.mjs), and
[real-browser tests](../../javascript/tests/website.test.mjs) cover redirects,
JavaScript content, image retrieval, screenshots, static mode, failures, output
reuse, and passing captured HTML to the Rust CLI.

## Batch checks of sitemap pages

Run the website CLI with `--sitemap URL --output NEW_DIR`, `--lint` and
`--config`. The [sitemap example](../../examples/live-website/README.md#audit-the-deployed-documentation)
checks the deployed documentation. Coverage extends only to listed pages.

### Sitemap discovery and coverage

Read a UTF-8 XML URL set or an index of URL sets. Fetch each child once.
Reject document type declarations, nested indexes and redirects on sitemap
requests. Require absolute HTTP(S) locations on the root sitemap's origin
without embedded credentials. Report invalid locations and continue with
valid entries. A failed or malformed sitemap leaves discovery incomplete.
A valid empty URL set completes with no pages.

Save the root URL, discovery interval and sitemap outcomes in `batch.json`.
Record each page's source sitemap, position and original location. Visit
each distinct URL once after URL parsing and fragment removal. Keep query
strings. Record the requested and final page URLs and the capture manifest
digest so distinct URLs remain traceable across redirects. The origin check
applies to listings. Page navigation and subresources follow the single-page
browser policy. Use trusted sitemaps.

Allow 32 sitemap requests including the root, 15 seconds per request,
8 MiB of decoded response bodies in total, 10,000 entries across all lists
and 100 distinct pages. Stop discovery after 90 seconds. Run one page at
a time with a five-minute deadline for the batch including discovery.
At the deadline stop the page check and its lint subprocesses. Retain any
completed capture for replay even if evaluation timed out. Omit URL queries
and fragments from source diagnostics. Report exhausted limits and mark
unfinished work incomplete. Model budgets
still apply per CLI invocation.

The [GitHub batch](#batch-checks-of-open-github-issues) can check issue bodies
from the listing itself. A sitemap gives the runner addresses. The website
host must plan checks before each static or rendered capture. Use the batch
runner to record outcomes and continue after independent failures.

Report discovery, capture and evaluation separately. If a child sitemap fails,
the number of undiscovered pages is unknown. If a listed page times out,
count it among discovered pages and identify the failed capture. Keep findings
from other pages in both cases. Exit 2 for any incomplete stage. Otherwise
apply the usual findings gate.

For [replay](#replay-of-saved-website-evidence), use `--replay-batch DIR`
with `--lint` and `--config`. Verify saved evidence and
preserve discovery gaps without fetching the sitemap or revisiting pages.
Report missing captures and rules that need a live browser. Continue checking
available evidence under the supplied policy.

### Sitemap design choices

- Follow [Pa11y CI](https://github.com/pa11y/pa11y-ci#sitemaps) in accepting
  one index and testing pages from its child sitemaps. Omit its URL rewriting
  option because a staging response cannot establish what visitors saw at
  the listed production URL.
- Follow [Scrapy](https://docs.scrapy.org/en/latest/topics/spiders.html#sitemapspider)
  in treating child sitemap selection separately from page processing. Skip
  its optional discovery through `robots.txt` and alternate language links.
  Either could expand the audit beyond the inventory the caller supplied.
- Follow [Screaming Frog's list mode](https://www.screamingfrog.co.uk/seo-spider/tutorials/how-to-audit-xml-sitemaps/)
  to keep the audit bounded by the listings. Leave out its comparison with
  a link crawl. Finding unlisted pages or proving that a page has no inbound
  links requires independent evidence about the site's links.

## Someday

Authenticated interaction steps, link crawling, accessibility-tree
extraction, screenshot comparisons, and scheduled change monitoring require further
contracts. [changedetection.io](https://changedetection.io/docs/api_v1/) offers
steps, filters, and history that illustrate those separate capabilities.

## Browser accessibility analysis

The optional `javascript/plugins/axe-core` package shall export rules through the
shared plugin manifest. The browser host itself shall depend only on Playwright;
axe-core is a pinned runtime dependency of the optional plugin and a development
dependency of the repository's browser tests. The Rust core shall not bundle axe.

```sh
node javascript/src/website-cli.mjs https://example.com --output capture \
  --lint ./target/debug/omnicaliber --config examples/live-website/website.json \
  --rule axe-core/button-name --rule axe-core/color-contrast
```

Each rule's `exclude` option shall contain CSS selectors excluded from that
check and retained in provenance. Unknown exports, version mismatches, and invalid
options shall fail policy resolution before navigation. Runtime engine failures
shall preserve successful sibling results. There is no implicit all-rules or
WCAG preset. Static mode shall reject live-page analyses before creating output.
Axe shall run in the same rendered Playwright page after readiness and saved
viewport observations, without another navigation or reconstruction from HTML.

The host shall save each successful engine result as `providers/axe-core/raw/accessibility-N.json`,
including violations, incomplete, passes, inapplicable, help links, impact,
node HTML, selectors, check data, and engine metadata. It shall save
`providers/axe-core/report.json` using the shared RunReport version 4 shape.
Each violation node shall produce an `axe-core/<rule-id>` diagnostic whose
source evidence addresses the exact node JSON in the retained analyzer result.
Those byte locations do not address page HTML or application templates.
Critical and serious impact shall map to error, moderate to warning, minor to
info, and absent or unknown impact to error. Confidence shall be null.

Incomplete judgments shall produce inconclusive target outcomes rather than
violations. Engine exceptions shall produce failures. Passes and inapplicable
results shall remain coverage data, without findings. A completed rule means
its engine invocation returned, including when its judgments need manual review.
The report shall retain successful findings alongside failures and uncertainty.

The manifest shall distinguish capture `complete` from provider `details.execution`,
`reviewComplete`, and `evidenceComplete`. The provider report shall retain
capture artifact hashes and start time, readiness settings, browser and engine
versions, selected rules, configuration, document URL, and scan interval.
These identify sequential observations, not an atomic page snapshot.

Analysis shall include the main document and accessible open shadow roots,
subject to each rule's applicability and visibility predicates. Child-frame
contents shall be excluded with `iframes: false`; their observed URLs shall be
retained. Closed roots, unvisited states, and caller-excluded regions shall be
explicit scope exclusions. Hidden content shall follow axe's rule-specific
behavior; successful execution does not establish that every hidden node was
checked. An iframe element itself can still be a main-document rule target.

Before saved observations, the host shall observe mutations in the main document
and then-discoverable open shadow roots. It shall discover additional open roots
when observed mutations occur. Observer availability, counts, and bounded change
summaries shall be retained. Changes, document replacement, or unavailable
observation shall create an inconclusive outcome. Changes can originate from the
analyzer itself: contrast measurement can temporarily alter input styles. The
host shall not silently classify these changes as harmless application state.
Observer silence cannot prove pixel stability, detect a newly attached root
without an observable mutation, or establish closed-root coverage.

For violation and incomplete nodes, DOM associations shall record whether one
selector resolves uniquely to matching saved, live, and analyzer HTML. Mismatch,
truncation, and frame/shadow selectors shall remain explicit unavailable
associations. A matching observation can name an `elements.json` index, but it
does not prove identity across intervening changes. Screenshots shall remain
viewport overview evidence with no defect-specific pixel association.
Unavailable associations shall make evidence coverage incomplete without erasing
raw evidence or turning an otherwise completed engine invocation into a failure.

The combined command shall exit 2 for capture failures, analyzer failures,
inconclusive judgments, or observed state changes; otherwise error-severity
violations shall exit 1 and warning/info findings shall not fail the gate.
No-violation runs shall never imply accessibility conformance. Rust lint may
still run when capture is complete but accessibility is incomplete. Existing
capture failures shall still prevent automatic HTML/image rule invocation, while retaining any
accessibility findings already captured.

Baselines, suppressions, automatic fixes, and SARIF rendering of browser-provider
reports are unsupported. The configuration controls rule selection, severity, and options. Exclusion is scope selection,
not acceptance of an existing finding. See the research and evaluation,
[implementation](../../javascript/plugins/axe-core/index.mjs), and
[browser acceptance tests](../../javascript/tests/accessibility.test.mjs).

The [worked examples](../../examples/live-website/README.md) combine accessibility
checks with native prose and HTML rules on a locally served website.

## Semantic image-alt correspondence

`omnicaliber/image-alt-decision-model` shall be an opt-in built-in rule, selected through ordinary
configuration and `--rule`, documented by `rule explain`, and exposed by `describe`.
Its declared analysis is `image-alt`, supplied by captured website occurrences.
The browser host shall resolve effective rule selections using the shared plugin plan and
capture these facts when selected rules require them. It shall not introduce a
rule-specific command or flag. Static mode cannot supply these inputs.

The native input adapter `--format website` shall load `image-alt-contexts.json`
and verify its neighboring manifest and pixels. The ordinary async runner shall
execute `omnicaliber/image-alt-decision-model` with the same provider, configuration, budget,
accounting, and severity handling as other model rules. Callers can re-evaluate
saved captures without navigation. Standalone HTML/images and synchronous SDKs
shall reject this rule because they lack its required input or execution capability.

The policy is to flag a nonempty alternative that clearly contradicts the
pictured content or refers to unrelated content, considering the image's
function. A red notebook described as a lighthouse is a violation. A concise
notebook description is acceptable; "View notebook details" can be appropriate
on a linked product image. Omitted visual detail alone is not a violation.
This check does not assess every requirement for a useful alternative.

For each visible main-document light-DOM `img`, the host shall retain its alt
attribute, selected URL, serialized element, title, first `h1`, figure or parent
rendered text, and containing link destination. It shall capture that element's
displayed pixels as PNG, including CSS cropping, and save the pair in
`image-alt-contexts.json`. These are independently timed observations, not source
spans in `rendered.html`. The manifest shall hash context and pixel artifacts.
The evaluator shall verify lengths and hashes and reject artifact paths outside
the capture directory before making model requests.

Missing and empty alternatives and invisible images shall be recorded as
omitted, without model requests. Select axe `image-alt` to check missing
alternatives; empty alternatives can be decorative and need purpose review.
Unloaded images, excessive context, capture errors, changed image/context,
observed DOM mutations during screenshot capture, and missing or modified
artifacts shall remain incomplete. A candidate exceeding 16000 context characters or 8 million displayed pixels
shall remain incomplete. Capture shall consider at most 100 images,
reporting a larger inventory as incomplete. Frames, shadow DOM, CSS background
images, and unloaded lazy images are excluded. Element screenshots can scroll to already-decoded images
after the main page observations. CSS-only changes and animation
are not frozen. Captured pixels remain the review evidence; silence from a DOM
observer does not establish visual stability.

The Rust library shall use the shared decision client to ask two questions:
whether the evidence is assessable and whether the alternative clearly
mismatches it. Supplied text and pixels shall be treated as untrusted content.
For provider input, the Rust check shall fit the image without distortion within
1568 pixels per side, then pad the right and bottom with white to at least
280 pixels per side. Original pixels shall remain unchanged in the capture.
The comparison API shall retain the sent PNG digest, canvas size, and content size; the
prompt shall explain the padding. This accommodates Jev's observed dimension
limits without changing the displayed-image evidence.
An assessability probability below 0.8 shall be inconclusive. With assessability
at least 0.8, mismatch at least 0.8 shall produce an error finding, mismatch at
most 0.2 shall be consistent, and intermediate values shall be inconclusive.
These provisional probabilities are not calibrated accuracy measurements.
Provider failures and planning shall never establish consistency. No eligible
pairs shall make no model calls, and omitted coverage shall remain visible.

Findings shall use the normal native text, JSON, or SARIF reporter and effective
severity policy. Their source evidence shall address captured context JSON, with
related image content identity, never fabricated application HTML positions.
Reported mismatches and inconclusive errors shall include both probabilities and
prepared-image identity. Consistent alternatives shall produce no lint finding;
the lower-level comparison API returns their full judgment and image preparation.
Omissions remain recorded in the capture inventory. Standard `--accounting-report`
shall expose shared model accounting; the browser wrapper shall save it as
`model-accounting.json` when a budget is supplied. The browser wrapper shall
forward `--budget` to every native invocation; the ceiling applies per invocation,
not across the whole browser command.

The rule shall make no fixes. Website capture baselines shall be rejected until
they can account for changed pixel dependencies, and inline suppressions are not
supported by this capture format. Valid findings shall survive independent
capture/model failures. Uncertainty and failures shall exit 2; error-severity
findings shall exit 1; a complete run without blocking findings shall exit 0.
Planning shall remain unevaluated. A consistent result is not an accessibility
conformance claim.

See [capture](../../javascript/src/image-alt.mjs),
[semantic comparison](../../rules-standard/src/image_alt_decision_model.rs),
[input loader](../../src/execution/run/website_inputs.rs),
[rule runner](../../src/execution/website.rs), and
[worked examples](../../examples/live-website/README.md).

## Accessibility design precedents and rejected approaches

These choices adapt documented product approaches. Only axe-core is reused as
an accessibility engine; the commercial products were not tested or integrated.

| Product or approach                                                                                                                    | What we adopted                                                                                                              | What we rejected or deferred, and why                                                                                                                                                                                                                                           |
| -------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Deque axe-core API](https://github.com/dequelabs/axe-core/blob/v4.14.1/doc/API.md)                                                    | Reuse selected browser rules and retain violations, incomplete, passes, and inapplicable separately, with raw node evidence. | Reimplementing browser semantics in Rust would duplicate a maintained engine and require independent validation. An axe pass cannot prove conformance or semantic alt accuracy.                                                                                                 |
| [Pa11y axe runner](https://github.com/pa11y/pa11y/blob/main/lib/runners/axe.js)                                                        | Adapt the distinction between impact severity and results needing human review.                                              | A second Puppeteer session could inspect a different page state. Flattened issue text would lose structured selectors and check evidence. We use the existing Playwright page.                                                                                                  |
| [Lighthouse accessibility scoring](https://developer.chrome.com/docs/lighthouse/accessibility/scoring)                                 | Retain the separation between collected observations and audits.                                                             | A weighted score omits manual checks and can obscure incomplete coverage. This integration reports individual findings and uncertainty instead of a conformance percentage. The broader Lighthouse pipeline is outside scope.                                                   |
| [Siteimprove Contextual Image Analysis](https://help.siteimprove.com/support/solutions/articles/80001188246-contextual-image-analysis) | Adapt the opt-in comparison of existing image-alt pairs, extending our captured evidence with local page context.            | Its documented descriptive/not-descriptive presentation is insufficient for our uncertainty contract. We retain an assessability judgment and an inconclusive state. This is a product-level precedent, not a reproduction of its undisclosed model or proof of equal accuracy. |
| [Deque axe Auditor manual testing](https://docs.deque.com/auditor/2.35/en/manual-testing/)                                             | Retain review-needed outcomes and screenshot evidence alongside automated results.                                           | We do not implement its audit assignments, full checkpoint workflow, or portfolio reporting. Automated coverage cannot substitute for human assessment.                                                                                                                         |
| [Playwright visual comparisons](https://playwright.dev/docs/test-snapshots)                                                            | Use browser screenshots with explicit capture provenance.                                                                    | Pixel differences identify change, not whether alt text describes an image. Screenshot baselines and change thresholds do not implement this semantic policy.                                                                                                                   |
| HTML-only presence and length heuristics                                                                                               | Keep presence checking as a cheap, separate rule.                                                                            | Nonempty text can still describe the wrong image; filenames, keywords, or length alone cannot establish correspondence. Conversely, functional alternatives need not list pictured objects.                                                                                     |
| Fetching image URLs during semantic evaluation                                                                                         | None; evaluation consumes retained pixels.                                                                                   | A later download can select different content, miss responsive selection or CSS cropping, and lose the association with the observed alternative.                                                                                                                               |

The research comparison records source
inspection, test results, and limits separately from these requirements.
