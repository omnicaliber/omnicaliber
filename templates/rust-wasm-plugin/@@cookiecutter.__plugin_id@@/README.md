# `@@cookiecutter.__plugin_id@@`

This Rust plugin checks Markdown prose in the OmniCaliber WebAssembly sandbox.
The host sends decoded prose to `check` through the interface in `wit/world.wit`.
Change `no_todo` in `src/lib.rs` to edit the rule. Rust string matches give
the byte offsets that the host expects.

## Build the component

Use rustup, Python 3.11 or later and the OmniCaliber CLI.
Run these commands from the project directory after each change.

```sh
cargo build --target wasm32-wasip2
python3 package.py
```

Rustup reads `rust-toolchain.toml` to select the compiler and target.
The packaging script copies the component to `target/dist/guest.wasm`.
It writes the component digest, limits and rule declaration to
`target/dist/manifest.json`. The script runs on your machine outside the sandbox.

## Test the local build

If you use a host policy, it must permit local development.
The CLI labels this component as an unverified local build.

```sh
omnicaliber plugin test-component target/dist/manifest.json -- fixtures/clean.md
omnicaliber plugin test-component target/dist/manifest.json -- fixtures/violation.md
```

The first command exits 0 because the marker is in inline code.
The second exits 1 with two `@@cookiecutter.__plugin_id@@/no-todo` findings.
Exit 2 indicates an error.
