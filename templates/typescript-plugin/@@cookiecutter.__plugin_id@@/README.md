# `@@cookiecutter.__plugin_id@@`

The `@@cookiecutter.__plugin_id@@/no-todo` rule reports each `TODO` in Markdown prose.

Use Node.js 24.12 or later. Check out the OmniCaliber tag that matches your CLI.
Replace the path below with the path to that checkout. Keep the checkout in place because npm links to it.

```sh
npm install /path/to/omnicaliber/javascript
```

Run the tests with the OmniCaliber CLI from this directory.

```sh
omnicaliber plugin test-suite rule.cases.json
```

Both cases should pass. Edit `worker.ts` and add cases to `rule.cases.json`.
If you rename the rule, update `plugin.json`, `omnicaliber.json` and the cases too.
