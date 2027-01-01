# Local checks for contributors. `just check` runs the static checks from
# .github/workflows/ci.yml; `just test` runs the test suites.

set shell := ["bash", "-euo", "pipefail", "-c"]

rust_packages := "--package omnicaliber-core --package omnicaliber-syntax --package omnicaliber-cli --package rules-unslop --package rules-standard --package rules-engineering --package rules-contrib --package rule-codegen --package omnicaliber-python --package omnicaliber-javascript --package omnicaliber-browser"

# List available recipes.
default:
    @just --list

# Formatting, lints, type checks, and generated-code drift.
check: fmt clippy py js schema doc rule-drift

# Validate the configuration schema and examples.
schema:
    cargo test --locked --package omnicaliber-core --test config_schema

# Rustdoc with warnings denied.
doc:
    RUSTDOCFLAGS="-D warnings" cargo doc --locked --package omnicaliber-core --package omnicaliber-cli --package rules-standard --package rules-engineering --package rules-contrib --package rules-unslop --package rule-codegen --no-deps

# Rust formatting check.
fmt:
    cargo fmt {{rust_packages}} --check

# Rewrite Rust formatting in place.
fmt-fix:
    cargo fmt {{rust_packages}}

# Clippy with warnings denied.
clippy:
    cargo clippy --locked {{rust_packages}} --all-targets --no-deps -- -D warnings

# Python lint, format check, and type check.
py:
    uv run --locked --only-group dev ruff check .
    uv run --locked --only-group dev ruff format --check .
    uv run --locked --only-group dev ty check

# Fix Python lint findings and formatting in place.
py-fix:
    uv run --locked --only-group dev ruff check --fix .
    uv run --locked --only-group dev ruff format .

# JavaScript lint and type check.
js: javascript-build
    npm --prefix javascript run lint
    npm --prefix javascript run check

# Regenerate rule registrations, catalogs, schemas, and docs-site/src/content/docs/reference/rules.md.
rules-generate:
    bash tools/rule-codegen/generate.sh

# Fail if the generated worker-protocol bindings are stale.
protocol-drift:
    npm --prefix schemas/worker-protocol ci
    cargo install cargo-typify --version 0.4.3 --locked
    bash schemas/worker-protocol/generate.sh
    git diff --exit-code -- \
        schemas/worker-protocol/worker-protocol-v2.json \
        schemas/worker-protocol/python \
        python/omnicaliber_worker/_limits.py \
        schemas/worker-protocol/typescript \
        src/plugins/protocol.rs

# Fail on missing or stale generated rule outputs.
rule-drift:
    cargo test --locked --package rule-codegen
    bash tools/rule-codegen/generate.sh --check

# Rust, Python, and TypeScript tests, plus the browser tests.
test: test-rust test-python test-ts browser-test

# Rust unit tests and doctests.
test-rust: javascript-deps
    PYTHONPATH="{{justfile_directory()}}/python" cargo test --locked --workspace
    uv run --locked --only-group dev python -m unittest discover -s scripts/approvals -v
    uv run --locked --only-group dev cargo test --locked --package omnicaliber-cli --test docs_examples -- --ignored

# Python binding tests on the pinned Python, then on 3.14 with the built wheel.
test-python:
    uv build --clear --config-setting=build-args="--profile dev"
    python3 scripts/build_worker.py
    uv sync --locked
    uv run --locked --with dist/worker/*.whl python -m unittest discover -s python/tests -v
    uv run --isolated --python 3.14 --locked --only-group dev --with dist/*.whl --with dist/worker/*.whl python -m unittest discover -s python/tests -v

# TypeScript tests under Node and Bun.
test-ts: javascript-build
    npm --prefix javascript test
    npm --prefix javascript run test:bun

# Playwright website test; installs a browser and builds the CLI.
test-website: javascript-build
    npx --prefix javascript playwright install --with-deps chromium
    cargo build --locked --package omnicaliber-cli --bin omnicaliber
    OMNICALIBER_BIN="{{justfile_directory()}}/target/debug/omnicaliber" npm --prefix javascript run test:website

# Browser build and static checks, including the docs site and Obsidian plugin.
browser-check: docs-site-check javascript-deps playground-deps obsidian-deps
    cargo fmt --package omnicaliber-browser --check
    cargo clippy --locked --package omnicaliber-browser --all-targets --no-deps -- -D warnings
    bash -c 'source scripts/wasm-c-toolchain.sh && cargo clippy --locked --package omnicaliber-core --package omnicaliber-syntax --package omnicaliber-browser --target wasm32-unknown-unknown --no-deps -- -D warnings'
    bash playground/build.sh
    npm --prefix playground run check
    npm --prefix obsidian run build
    npm --prefix obsidian run check

# Browser tests; install Chromium with `npx --prefix playground playwright install chromium`.
browser-test: playground-deps obsidian-deps
    bash playground/build.sh
    npm --prefix obsidian run build
    cargo run --locked -p omnicaliber-browser --example parity > playground/tests/native-results.json
    npm --prefix playground test
    npm --prefix playground run test:docs
    npx --prefix obsidian playwright install chromium
    npm --prefix obsidian test

# Build and verify the installable Obsidian plugin, including bundled Wasm tests.
obsidian-check: obsidian-deps
    npm --prefix obsidian run build
    npm --prefix obsidian run check
    npx --prefix obsidian playwright install chromium
    npm --prefix obsidian test

# Build and type-check the documentation site.
docs-site-check: docs-site-deps
    npm --prefix docs-site run check
    npm --prefix docs-site run build

# Type-check and test the semantic comment rules and Rustdoc inventory in their own environment.
comment-plugin-check:
    uv sync --project plugins/code-comments --locked
    PYTHONPATH="{{justfile_directory()}}/python" uv run --locked --only-group dev ty check plugins/code-comments --extra-search-path plugins/code-comments --project plugins/code-comments --python plugins/code-comments/.venv/bin/python
    PYTHONPATH="{{justfile_directory()}}/python" uv run --project plugins/code-comments --locked python -m unittest discover -s plugins/code-comments -v

# Opt-in semantic comment checks on a sample or explicit files; $0.10 cap.
code-comments-semantic *files:
    mkdir -p target
    PYTHONPATH="{{justfile_directory()}}/python" cargo run --locked --quiet --package omnicaliber-cli --bin omnicaliber -- check \
      --config plugins/code-comments/semantic-policy.json \
      --budget plugins/code-comments/budget.json \
      --accounting-report target/comment-semantic-accounting.json \
      --output-format json -- {{ if files == "" { "src/plugins/facts.rs src/execution/plugins.rs" } else { files } }}

# Live labeled calibration with a shared spending cap.
code-comments-calibrate:
    uv run --project plugins/code-comments --locked python plugins/code-comments/evaluate.py

# Live labeled calibration of omnicaliber/sync-consistency.
sync-consistency-calibrate:
    python3 examples/sync-consistency/evaluate.py

# Check approved-record examples through the real host without paid model calls.
document-consistency:
    cargo test --locked --test record_projection
    PYTHONPATH=python python3 -m unittest discover -s python/tests -p test_proposal_review.py
    cargo test --locked -p omnicaliber-core --test worker_models document_consistency

javascript-deps:
    npm --prefix javascript ci

javascript-build: javascript-deps
    npm --prefix javascript run build

playground-deps:
    npm --prefix playground ci

obsidian-deps:
    npm --prefix obsidian ci

docs-site-deps:
    npm --prefix docs-site ci
