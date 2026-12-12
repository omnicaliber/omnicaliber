# Ownership adapters

These adapters exercise the shared code-extraction contract with three tools:

| Tool                      | Facts                        | Dogfood check                                    |
| ------------------------- | ---------------------------- | ------------------------------------------------ |
| Grimp 3.20                | Python module imports        | Worker SDK must not reach the native wrapper     |
| dependency-cruiser 18.9.0 | JS/TS imports and re-exports | Worker SDK must not reach native wrapper modules |
| Cargo-pup 0.1.9           | Named ownership diagnostics  | Library import restrictions in `pup.ron`         |

The source repository's `arch`, `ownership`, and `ownership-tests` recipes run
all three adapters against its own sources and the existing Rust boundary
fixtures. The mirror omits those recipes, their scripts, and `pup.ron`. Cargo-pup requires the installed
binary, nightly-2026-01-22, and dependencies available in Cargo's local cache.
The scanner runs Cargo with `--offline --locked --lib`.

The dogfood script generates a fresh inventory so additions enter the next run.
The checked-in Python and TypeScript configurations are small runnable examples.
A code inventory maps virtual paths to named `sources` in the configuration. The host
captures each source, stages those contents for the adapter that `adapters` selects,
and validates returned identities, file accounting, nodes, and byte spans.
The worker protocol carries facts and outcomes; workers apply ownership policy.

## Scope and uncertainty

Grimp accepts regular Python packages with captured initializers. It handles
static imports, relative imports, aliases, and re-exports at module granularity.
Known `TYPE_CHECKING` guards mark type-only edges; their `else` branches remain
runtime edges. Rebound guards are treated conservatively. Star imports, detected
dynamic loaders, missing modules, and parse errors retain incomplete outcomes.
Local `from` imports require a captured submodule or an unconditional symbol
binding in its source. Ambiguous re-export chains remain incomplete. It does not
execute inspected Python or implement a full symbol resolver.

The TypeScript adapter installs its own TypeScript 5.9.3 parser. Dependency-cruiser
18.9.0 does not support the repository's TypeScript 7.0.2 parser; silently omitting
TypeScript dependencies would make an ownership check unsound. Parser availability
and captured-file accounting are checked explicitly. Syntax newer than this parser
produces an incomplete evaluation. A captured `tsconfig` may supply path aliases;
external config inheritance and project references are rejected. Package exports
use import, require, node, and default conditions. This is one static resolution
configuration, not every possible runtime environment.

Dependency facts include runtime and type-only edges, original source evidence,
producer metadata, and outcomes. Standard-library modules and explicit terminal
boundaries end traversal. Unknown external dependencies remain unresolved.
The boundary worker follows runtime edges and reports the dependency path. A
clean result applies only to declared roots, captures, and terminal boundaries.
Arbitrary reflection and runtime-generated imports are outside static analysis.

Cargo-pup emits `code-diagnostics@1`, not `code-dependencies@1`. Its adapter checks
the installed version and captures manifests, lockfile, source, and `pup.ron`.
Diagnostics retain original byte spans and named policy messages. Compiler errors,
timeouts, and missing build completion remain failures. Cargo may execute build
scripts and procedural macros, as in the existing architecture check. These are
trusted local tools, not a sandbox for untrusted projects.

The local ownership check retains compiler intermediates under `target/ownership`
through `CARGO_BUILD_BUILD_DIR`. Cargo-pup overrides `CARGO_TARGET_DIR`, so that
variable alone does not retain its dependency builds. Each worktree owns its
cache, and compiler failures remain visible.

Every run recaptures sources. Capture snapshots, inventory membership, producer,
and adapter options contribute to evaluation metadata. There is no persistent
incremental graph cache. The host bounds source memory, graphs, and fact payloads;
extractor processes still use the external tools' own memory behavior.
