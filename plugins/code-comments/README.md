# Code comment checks

The shared `omnicaliber-syntax` crate extracts TypeScript and TSX comments
with Oxc. It uses tree-sitter for Rust, JavaScript, JSX, and Python
([ADR 0051](../../docs/decisions/0051-shared-source-code-extraction.md)), so the
command line and the browser playground parse code the same way. The engine checks
comment prose, resolves references, grounds diagnostics in the original code file, and runs
semantic workers through its budgeted model service. This directory holds the
semantic comment workers, their calibration cases, and the project's Rustdoc
inventory script.

## Run

From the repository root:

```sh
cargo run -p omnicaliber-cli -- check \
  --config examples/plugins/code-comments-policy.json src/references.rs
```

Code extensions need no `formats` entry. A configuration that maps one of them to
a worker adapter uses that adapter instead.
`examples/plugins/code-comments-policy.json` is a minimal example. The project configuration,
`omnicaliber.json5`, enables `no-em-dash` and `repeated-sentence` at error
severity for Rust files. In the source repository, a required CI check runs those
rules against an accepted baseline, then checks references. The mirror omits
that check and its baseline.

The source scope is tracked and unignored Rust files under `src/`,
`rules-unslop/src/`, `rules-standard/src/`, `rules-engineering/src/`, `rules-contrib/src/`, `syntax/src/`,
`tools/rule-codegen/src/`, and `omnicaliber-cli/src/`. Tests, examples, bindings,
browser-crate sources, generated protocol bindings outside `src/`, and vendored
code are outside this adoption scope. Unit-test modules inside selected files
remain selected. Files containing intentional examples should live under the
excluded fixture directories.

In that check, the project baseline accepts existing findings. New error findings
exit 1. Extraction and evaluation failures exit 2. Baseline generation refuses incomplete runs and preserves the
existing file. Review new findings individually before regenerating the
baseline, then review and commit the baseline diff. Do not use regeneration to accept
reference failures or unknown resolution. Regenerate after fixing accepted prose
so stale entries cannot accept reintroduced violations.

Ordinary comments use source-relative file paths and the configured ADR inventory.
The project policy defines `.md` links in documentation comments as references
relative to the source file, resolved against the current checkout. Rustdoc symbol
links use the compiler's symbol table, generated with private items and
warnings denied and broken intra-doc links forbidden on pinned
`nightly-2026-01-22`. The inventory builds the CLI without its default Wasmtime
feature because that engine needs Rust 1.97. The ordinary CLI build and tests
include the engine. Source lint allowances cannot bypass the check.
The project runner verifies source
SHA-256 digests before using the inventory. The Rust grammar associates outer comments
with their following declaration, skipping attributes, and inner comments with
their enclosing module. The compiler declaration span must match that owner.
The inventory records original comment spans, which the runner verifies along
with unique body correspondence. Documentation supplied by another declaration's
`#[doc]` attribute cannot supply coverage. Repeated blank separators normalize;
ambiguous comment bodies remain incomplete. Missing or ambiguous
coverage stays incomplete, including references in declarations absent from the
current host's default Cargo configuration. Rustdoc validates shortcut links as
well as explicit symbol destinations. Bare symbol names in ordinary comments do
not receive Rustdoc semantics.

Links relative to rendered documentation, including page fragments, remain
incomplete unless Rustdoc resolves them as symbols. They are never guessed to be
source paths. Markdown-document links retain checkout-relative paths. Publishing those documents
alongside generated Rustdoc and rewriting their rendered paths is a separate
site-build task; this check does not certify generated HTML navigation. HTTP reachability is outside the deterministic comment gate; the project
inventory still checks bare ADR references against local files. No resolution
error is baselined.

The reusable `execution::comments::lint` runner accepts `CommentReferences`, with
an optional caller-owned `DocumentationReferences` resolver. Without that resolver,
explicit documentation links remain unavailable. The project adapter lives in
`examples/code_comment_docs/`, with inventory generation in
`plugins/code-comments/rustdoc_inventory.py`. The compiler JSON format is pinned to 57;
a compiler upgrade requires updating and validating that reader. Its Unicode
scalar columns are converted to original UTF-8 byte ranges.

To check external links, enable `url-reachability` in the selected prose config.
The example installs the ordinary HTTP fetcher. Markdown links and autolinks use
the existing status, cache, cancellation, and transport-failure policies.

## Semantic examples

`semantic-policy.json` selects two workers from `rules.json`:

- `what-not-why` flags comments that narrate visible operations. Documentation
  comments are exempt.
- `consistent-with-code` flags concrete contradictions between a comment and
  its supplied code context.

```sh
cargo run -p omnicaliber-cli -- check \
  --config plugins/code-comments/semantic-policy.json \
  --budget plugins/code-comments/budget.json --plan src/references.rs
# Requires configured provider credentials and a budget with current prices:
cargo run -p omnicaliber-cli -- check \
  --config plugins/code-comments/semantic-policy.json \
  --budget plugins/code-comments/budget.json --output-format json src/references.rs
```

The bundled budget caps a run at $0.10 using dated price assumptions.
Verify those assumptions before paid use.

The workers request `omnicaliber/code-comments@1` facts and
`omnicaliber/decisions@1`. The host owns requests, credentials, accounting, and
model failures. Both comment and code context anchor a semantic finding.
The [project calibration](cases/README.md) records labeled cases, prompt choices,
and the limits of the measured results.
Missing or truncated context, uncertain judgments, and model failures make the
check incomplete. Other findings remain reportable. Tests inject model responses;
they establish transport and result handling, not judgment quality.

## Extraction scope

Each extraction reads one immutable UTF-8 snapshot; the file extension selects
the grammar. The parser identifies comments; strings containing comment-like
text are excluded.
Adjacent standalone line comments of the same documentation kind form one Markdown body.
Block comments strip their delimiters and conventional leading stars. Every
emitted text fragment must equal its original byte slice. The host rejects
invalid UTF-8 ranges, mismatched snapshots, overlapping comments, and invented
text, for first-party extraction and worker adapters alike.

Context is the following declaration or enclosing function when available,
otherwise the following syntax node. It is a syntactic association, not a claim
of semantic ownership. Context defaults to 8000 UTF-8 bytes and never cuts a
code point. Truncation is explicit. The extractor does not follow imports, infer
types, or establish behavior outside the supplied context. Parse errors retain
usable comments and make the run incomplete, including when a worker omits them
from its returned errors.

Prose checks run independently per comment body. Markdown code samples are
excluded by the existing Markdown rules. Comment directives do not suppress
neighboring comments. Built-in fixes are diagnostic-only. Custom prose workers retain the existing
worker fix contract. Heading, metadata, structured,
and fact-check overlays are unsupported. Bare source-code identifiers and
ordinary string literals are outside the prose selection.

## Dogfood results

The initial 2026-12-06 audit covered 137 Rust files and found 43 em dashes,
35 file-reference candidates, and 37 unresolved explicit Rustdoc symbols. The
prose baseline accepts those 43 em dashes. Repository-document paths resolve against their source files in the current
checkout; compiler inventories resolve Rustdoc symbols. No
reference finding or execution failure is accepted in the baseline.

Baseline probes verified unchanged acceptance, transfer after inserting a blank
line above unique evidence, a new violation exiting 1, and parse failures exiting
2 without replacing the baseline. An incomplete parse also prevents acceptance
transfer. The existing Markdown and structured-data baseline regenerated without
changes before this rollout.

Semantic checks remain opt-in and informational:

```sh
just code-comments-semantic > target/comment-semantic-report.json
just code-comments-semantic src/references.rs
just code-comments-calibrate
```

The semantic command defaults to `src/plugins/facts.rs` and
`src/execution/plugins.rs`; explicit files replace that sample. It emits the
complete JSON report and writes `target/comment-semantic-accounting.json`.
The calibration command compares both rules against six labeled files in one
host run and writes findings, failures, label comparisons, and accounting under
`target/comment-calibration*`. Each command caps spending at $0.10. Exit 2 still
means incomplete; informational status does not turn it into a clean check.
It is deliberately outside the required gate. See the calibration record for
the workflow to refine rules from project use and reviewer feedback.

## Verification

```sh
cargo test -p omnicaliber-syntax
cargo test -p omnicaliber-browser --test code
just comment-plugin-check
cargo test --test code_comments --test worker_facts --test worker_models --test worker_protocol
```

Extractor tests in `syntax/` cover Unicode, CRLF, comment-like strings, grouped
doc comments, TSX, nested Rust comments, parse errors, context truncation, and
Rustdoc item association. The browser tests run the same extractor through the
playground engine. Host tests cover
original evidence, retained findings after parse errors, ADR/file resolution,
URL reachability, and host-managed semantic decisions.

Semantic comment workers use the `omnicaliber_worker` SDK in this repository, so
they need no setup. The local check script sets `PYTHONPATH` for its unit tests,
which import the SDK directly.
