# Axe browser rules

This optional plugin runs the actual pinned axe-core engine inside the website
host's existing Playwright page. It is not bundled in Rust core or a runtime
dependency of the browser host. The repository installs axe as a development
dependency to run its browser tests; the plugin declares its own runtime pin.

For a standalone plugin installation, run `npm ci` in this directory. List
`plugin.json` under `plugins` in your configuration with version `0.1.0`, and enable
qualified exports such as `axe-core/button-name` and `axe-core/image-alt`.
Each rule's `options` accept `exclude`, an array of CSS selectors specific to that rule.

The [worked website example](../../../examples/live-website/README.md) combines
axe and native rules. The [contract](../../../docs/requirements/websites.md)
documents retained evidence, frame/shadow limits, incomplete judgments, and exit
status. `image-alt` checks for alternatives; `omnicaliber/image-alt-decision-model` separately
compares a captured image with its alternative and local page context.

`plugin.json` enumerates this engine version's exports. When updating axe,
update that inventory and its version pins together and run the browser suite.
