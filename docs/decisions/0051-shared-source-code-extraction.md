---
status: accepted
date: 2026-12-10
visibility: public
---

# 0051: Link first-party grammars into a shared extraction crate

## Context

Code comment extraction lived in a Python worker that loaded tree-sitter and
its grammars from a locked Python environment. The plugin README stated that
"The Rust library does not link them." That sentence described the first
implementation. No ADR decided it, and no record explains why parsing belonged
outside the engine.

Keeping extraction in a worker has three costs:

- The browser engine cannot run Python, so the playground could not check code.
  A browser port would need a second parser implementation that could drift
  from the first.
- The CLI depends on `uv` and a Python environment to check a Rust or
  TypeScript comment.
- Planned cross-file checks need declaration facts for constants
  (`omnicaliber/declarations@1`) in the CLI, the language server, and the
  browser alike. A second consumer of the same parse makes two implementations
  more expensive.

Vale, ast-grep, Semgrep, and Difftastic all parse in their core. Extensions add
languages through ast-grep custom languages, ESLint and Prettier parser plugins,
and Zed's Wasm grammars.

## Options

1. **Keep the Python worker** and add `web-tree-sitter` to the playground. Two
   implementations, in two languages, must agree on grouping, context, and
   delimiter stripping.
2. **Link the C grammars into a Rust crate** that compiles for native targets
   and for `wasm32-unknown-unknown`. One implementation serves every host.
3. **Load grammars compiled to Wasm through the `tree-sitter` crate's `wasm`
   feature.** Native hosts would embed Wasmtime to run grammar modules. That
   runtime cannot run inside the `wasm32-unknown-unknown` engine. The browser
   would still load `web-tree-sitter` and the grammar files from JavaScript,
   keeping a second implementation.

Measured on 2026-12-10 (Apple M1 Max, debug profile unless noted, the browser
engine after `wasm-bindgen`):

| Measure                                                      | Before                | Linked grammars             |
| ------------------------------------------------------------ | --------------------- | --------------------------- |
| Shipped playground engine (debug build, as deployed)         | 40.0 MB, 6.84 MB gzip | 44.9 MB, 7.40 MB gzip       |
| Release-profile engine                                       | 10.4 MB, 3.18 MB gzip | 15.0 MB, 3.68 MB gzip       |
| Clean compile of tree-sitter and four grammars, native debug | none                  | 4 s on 10 jobs, 17 s on one |

The four linked grammars add about 0.56 MB gzipped to the deployed engine and
0.51 MB to a release build.
For Wasm grammars, the prebuilt `web-tree-sitter` runtime and five grammar Wasm
files measured about 580 KB gzipped, before Wasmtime's cost in native builds.
The grammar C sources compile in parallel with the Rust dependency graph, so a
clean CI build grows by less than the serial 17 seconds, and cached builds
skip them.

## Decision

Link the grammars. The workspace crate `omnicaliber-syntax` links tree-sitter and
the Rust, JavaScript, TypeScript, and TSX grammars, with exact version pins.
It produces comment extractions in the `omnicaliber/code-comments@1` shape and
associates Rust documentation comments with their items. It will also produce
`omnicaliber/declarations@1`.

`omnicaliber-core` depends on the crate. The worker host extracts comments from
those extensions without a `formats` entry. An explicit `formats` entry still
selects a worker adapter, so third parties replace or add languages through
workers that provide the same capabilities. The browser engine uses the same
crate, and the playground checks code comments. `omnicaliber check`, the language
server, and MCP still read code files as Markdown; routing them through the crate
is follow-up work.

This change deletes the Python extractor. The Python semantic comment rules remain
workers and consume the same facts. The project's Rustdoc inventory binds
compiler declarations to comments through the shared crate.

For `wasm32-unknown-unknown`, the grammar C sources compile against
`tree-sitter-language`'s libc headers, and an LLVM archiver must index the
objects. `scripts/wasm-c-toolchain.sh` configures both, and the playground build
rejects an engine with unresolved C imports.

## Consequences

- Every build of `omnicaliber-core` compiles the grammar C sources, including
  builds that never read code.
- Each first-party language adds its grammar to every engine, including the
  browser bundle. Adding Python for declarations is the next instance.
- Grammar updates arrive through Cargo. Dependabot groups the tree-sitter crates
  because each grammar's ABI must stay within the runtime's supported range.
- Wasm builds need an LLVM archiver. `rust-toolchain.toml` installs the
  `llvm-tools` component for it. Apple's `ar` leaves wasm objects unindexed,
  which produces unresolved imports rather than a build error, so the
  playground build checks for them.
- First-party extraction has no implementation files to fingerprint. Its cache
  key names the built-in grammar, and the engine build identifies the producer.
- The comment specification is in
  [rules](../requirements/rules.md#code-comment-extraction), and the playground
  behavior is in [bindings](../requirements/bindings.md#browser-playground).
