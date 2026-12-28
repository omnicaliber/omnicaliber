# `@@cookiecutter.__plugin_id@@`

The `@@cookiecutter.__plugin_id@@/no-todo` rule reports each `TODO` in Markdown prose.

Build the worker with Cargo after each change. The manifest uses the default debug output directory.

```sh
cargo build
```

Run the tests with the OmniCaliber CLI from this directory.

```sh
omnicaliber plugin test-suite rule.cases.json
```

Both cases should pass. Edit `src/main.rs` and add cases to `rule.cases.json`.
If you rename the rule, update `plugin.json`, `omnicaliber.json` and the cases too.
