# `@@cookiecutter.__plugin_id@@`

The `@@cookiecutter.__plugin_id@@/no-todo` rule reports each `TODO` in Markdown prose.

Use Python 3.14 or later and uv. Match the worker version in `pyproject.toml` to your CLI.

```sh
uv sync
source .venv/bin/activate
```

Run the tests with the OmniCaliber CLI from this directory.

```sh
omnicaliber plugin test-suite rule.cases.json
```

Both cases should pass. Edit `worker.py` and add cases to `rule.cases.json`.
If you rename the rule, update `plugin.json`, `omnicaliber.json` and the cases too.
