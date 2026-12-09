# Rule registration and catalog generation

From the repository root, run `bash tools/rule-codegen/generate.sh` after
adding or changing a rule definition. Run
`bash tools/rule-codegen/generate.sh --check` to check registrations, metadata,
schemas, and documentation without changing files. Both commands require Bash
and the pinned Rust toolchain and use unoptimized host builds. They work in a
fresh mirror checkout; no private tooling is needed. Commit all generated outputs
alongside the definition change.

Each suite module declares a rule with `rule_definition!(TypeName)`. The source
generator parses Rust with `syn`, follows module declarations, and writes
`generated_registry.rs` and `rule-inventory.json`. It separately scans every Rust
file under each suite root. A declaration in a file omitted from the module tree
fails generation. Malformed declarations and duplicate registrations also fail.

The exporter reads the assembled registry without preparing evaluators. It writes
native and browser catalogs, rule option schemas, the complete configuration
schema, and [rule documentation](../../docs-site/src/content/docs/reference/rules.md). Edit engine
configuration fields in
[`omnicaliber-base.schema.json`](../../schemas/omnicaliber-base.schema.json).
Rule option schemas come from their typed definitions.

The source generator has no dependency on core or rule crates, so it can repair
registrations before those crates compile. Neither tool executes a target binary
during cross-compilation.
