# Check code inside a workflow and a guide

Run from the repository root with Rust and uv. The worker uses the checkout's
Python SDK and the Markdown parser in the development dependencies.

```sh
cargo build --locked -p omnicaliber-cli --bin omnicaliber
cargo build --locked --example snippet-syntax
uv run --locked --only-group dev target/debug/omnicaliber plugin test-suite examples/snippets/cases.json
uv run --locked --only-group dev target/debug/omnicaliber check --config examples/snippets/omnicaliber.json examples/snippets/ci.yml examples/snippets/guide.md
```

In [the workflow](ci.yml), delete `"matching-names"` from `hooks` and
mention it in another step's name. Run the last command again. The
finding points to the lint step's `run` field. The rule checks required
names from [the configuration](omnicaliber.json). Extra hooks are fine.

The [worker](snippets.py) reads decoded YAML, selects a single named step
in the `linter` job and accepts a single quoted Python heredoc. This
project assumes a Bourne shell by default. The provider rejects Actions
expressions inside the script. The comparison uses Python's AST to check
a literal list immediately before a loop over `hooks`. It reports duplicate
literal names even when a dynamic entry prevents checking omissions.
It cannot tell whether CI ran or what the loop did at runtime.

In [the guide](guide.md), break a declaration. The provider extracts
CommonMark fences tagged `python`, `rust`, `ts` or `typescript`. Other
labels and partial examples with additional fence metadata are outside
this policy. The [Rust helper](../snippet-syntax.rs) parses each snippet
with the syntax crate and returns diagnostics in order. A language outside
the crate produces an incomplete result for that snippet. Python's
`ast.parse` also checks indentation that Tree-sitter can accept during
recovery. A clean parse does not guarantee that a compiler will accept
the program or resolve its names. The comparison
points to the fence. Any coordinates in the message are relative to
the snippet. This checks syntax without compiling or executing examples.

Both roles publish `code/snippets@1` under the [manifest](plugin.json).
Each occurrence carries the language and source. The host retains the
original location. To adapt the example, change the provider's selection
and preparation of the text. If you supply a synthetic value to make a
fragment parse, ensure the consumer knows which conclusions depend on it.
Report incomplete coverage when you cannot preserve that distinction.
