---
status: proposed
date: 2026-12-11
visibility: public
---

# 0058: Run worker plugins through the main command and configuration

## Context

`omnicaliber FILES` runs built-in rules from `omnicaliber.json`.
`omnicaliber plugins --config POLICY FILES` runs local rule, adapter, and
reporter workers from a separate policy file, and can run some built-in rules
too. [ADR 0008](0008-worker-plugins.md) introduced the split and left combining
the two policies out of protocol version 1.

The maintainer decided to merge the two commands in
internal/549.
That also answers step 4 of
internal/523.
This record settles how.

The split has three costs:

- One custom rule needs a second configuration, command, report, and baseline.
  This project's own checks already run twice for that reason.
- The two runners drift. They differ in supported formats, watch loops,
  renderers, flags, glob rules, and override merging.
- The separate command protects little. `omnicaliber.json` can already name
  executables through `extractors`
  ([ADR 0056](0056-configured-extractors-and-rule-derivations.md)). Before step
  1 below, the MCP server's `lint` tool ran a script that a repository's
  `image-ocr` entry named, without asking.

## Comparable tools

Checked against each tool's documentation on 2026-12-11.

| Tool                                                                                         | How custom rules are declared                                                                                        | Command                                                                                                                                                                                                                                  |
| -------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Biome](https://biomejs.dev/linter/plugins/)                                                 | Top-level `plugins` list in `biome.json`                                                                             | Same: "Plugins run as part of `biome lint` and `biome check`"                                                                                                                                                                            |
| [TFLint](https://github.com/terraform-linters/tflint/blob/master/docs/user-guide/plugins.md) | `plugin` block in the config file                                                                                    | Same run. Plugins are "launched by TFLint as subprocesses and communicate over gRPC" ([architecture](https://github.com/terraform-linters/tflint/blob/master/docs/developer-guide/architecture.md)). `tflint --init` only installs them. |
| [Oxlint](https://oxc.rs/docs/guide/usage/linter/js-plugins)                                  | `jsPlugins` in `.oxlintrc.json`, with rules under the shared `rules` key. Alpha.                                     | No separate command mentioned                                                                                                                                                                                                            |
| [ESLint](https://eslint.org/docs/latest/use/configure/plugins)                               | `plugins` key in `eslint.config.js`, with rules in the same file                                                     | No separate command mentioned                                                                                                                                                                                                            |
| [Vale](https://docs.vale.sh/topics/styles)                                                   | Styles under `StylesPath`, enabled by `BasedOnStyles`. [Script rules](https://docs.vale.sh/checks/script) use Tengo. | No separate command mentioned                                                                                                                                                                                                            |
| [golangci-lint](https://golangci-lint.run/docs/plugins/module-plugins/)                      | `linters.settings.custom` in `.golangci.yml`                                                                         | Separate build step: `golangci-lint custom` compiles a binary that then does the linting                                                                                                                                                 |

None of these pages describes a separate command for linting with plugin rules.

### What we follow

| Precedent                     | What we take from it                                                                                                                                                                            |
| ----------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| TFLint                        | The overall shape: child-process plugins declared in the main configuration and run by the main command. It's the closest match, because our workers are child processes too.                   |
| ESLint and Oxlint             | Plugin rules go under the same `rules` key as built-in ones, with a namespaced ID and the same severities.                                                                                      |
| ESLint, for directives        | Its disable comments ["also work for plugin rules"](https://eslint.org/docs/latest/use/configure/rules). Ours will too.                                                                         |
| ESLint, for accepted findings | [Bulk suppressions](https://eslint.org/docs/latest/use/suppressions) are recorded per file and rule. We take the per-rule scope, so changing one rule leaves another's accepted findings alone. |
| VS Code Workspace Trust       | The user trusts a folder, and that can cover its subfolders. The repository doesn't decide. Other features stay available, some of them limited. See [trust](#trust).                           |
| Claude Code                   | It [lists a project's unapproved MCP servers](https://code.claude.com/docs/en/mcp) as pending approval without connecting to them. We also name what was blocked instead of hiding it.          |

### What we don't follow

| Precedent                                               | Why not                                                                                                                                                                                                                                                                            |
| ------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| TFLint's `--init` download and signature check          | Our manifests are local files, so there's nothing to fetch or verify. This becomes relevant if we add plugin distribution. TFLint pins versions only for downloaded plugins. We keep ADR 0008's pin on local ones, so moving to a new version is an explicit configuration change. |
| TFLint's `rule` blocks and rules that are on by default | We already have one rule format. A pinned plugin enables nothing, so a version bump can't add findings from a rule that nobody selected.                                                                                                                                           |
| Biome's plugin-level settings                           | Its page documents severity as the plugin's choice and puts file limits on the plugin entry. We let users set severity and paths for each rule, as they do for built-in rules.                                                                                                     |
| Vale's `BasedOnStyles`                                  | It turns on every rule in a style. That suits a style guide written as one unit. Our plugins can hold unrelated rules, and some spend a model budget.                                                                                                                              |
| Vale's embedded Tengo scripts                           | An embedded language limits what a rule can import, which makes it safer. It would also rule out the Python, TypeScript, and Rust workers that we support. [ADR 0010](0010-sandboxed-plugin-tier.md) covers sandboxed rules separately.                                            |
| golangci-lint's custom binary                           | Rule authors would need a Rust toolchain and a rebuild for each change. Child processes need neither.                                                                                                                                                                              |
| ESLint and Oxlint's in-process JavaScript               | Our core is Rust and workers use several languages. Separate processes also keep a crash or timeout inside one rule, at the cost of process startup.                                                                                                                               |
| VS Code's trust prompt and stored list                  | Our servers have no interface for asking or revoking. A launch flag names the folder instead, in the client's own configuration.                                                                                                                                                   |

## Options

**Keep both commands as thin front ends over shared code.** Starting a worker
stays an explicit command, and no configuration changes. Users still keep two
configurations, reports, and baselines, which is the cost that prompted this
record.

**Keep both commands and share one configuration file.** This removes the second
file but not the second run. A rule listed in `omnicaliber.json` would be skipped
by one of the commands, so a clean result from either would cover only part of
the configuration.

**Merge the configuration and the run.** One command evaluates every rule that
the configuration enables. Reading a repository's configuration can now start
its workers, so each host needs a rule for when that's allowed.

## Decision

Merge the configuration and the run. `omnicaliber plugins` stops linting, and
the policy file format is deleted without a compatibility reader. The worker
process model and the Plugin Communication Protocol don't change.

### Configuration

`omnicaliber.json` gains a top-level `plugins` list of manifest paths and exact
version pins. Manifest paths resolve against the configuration's directory. A
pinned plugin enables nothing by itself.

| Policy field                                                | In `omnicaliber.json`                                                                                                                         |
| ----------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------- |
| `protocol`                                                  | Removed. Each manifest declares its own protocol, and the host negotiates with it.                                                            |
| `plugins`                                                   | Top-level `plugins`.                                                                                                                          |
| `timeout_ms`                                                | `timeout_seconds` on each `plugins` entry, default 30, matching `extractors`.                                                                 |
| `rules`, `overrides`, `structured`, `extractors`            | The existing keys, with the existing meaning.                                                                                                 |
| `projections`                                               | `projections` on the worker rule's own entry, so no second map is keyed by rule ID.                                                           |
| `formats`                                                   | Top-level `formats`, keyed by file extension.                                                                                                 |
| `code_extractor`                                            | Top-level `adapters`, keyed by capability. This avoids confusion with `extractors`, and one configuration can provide both code capabilities. |
| `sources`, `relationship_declarations`, `source_memory_mib` | Top-level keys with the same meaning.                                                                                                         |
| `reporter`                                                  | Top-level `reporter`. An explicit `--output-format` overrides it.                                                                             |
| `jobs`                                                      | Removed. `--jobs` bounds file workers for the whole run.                                                                                      |

One test decides between configuration and flags. A setting that can change
whether a check completes, such as a deadline or a memory limit, belongs in
configuration, so the same configuration gives the same result on every machine.
A setting that changes only speed is a flag.

### Rule format

Worker rules use the same entry as built-in rules: `enabled`, `severity`, and
`options`. The bare-options form and `null` to disable are gone. Override `files`
is always a list, and globs, exclusions, and merging follow the
[existing override contract](../requirements/rules.md#path-scoped-overrides).

This changes two behaviors for existing policies. `*` no longer crosses `/`.
An override that omits `options` inherits them.

### Trust

The CLI runs what the configuration declares. Running `omnicaliber` in a checkout
therefore executes code from that checkout, as running its tests would.

The MCP and language servers start no executable that a configuration names
unless the user launched them with `--allow-config-commands DIR` and both the
configuration file and the workspace are in `DIR` or below it. `DIR` must be an
absolute path, and the
flag can be repeated. The configuration can come from a parent of the workspace,
so the directory where the search found it must be in `DIR` too. The
[MCP spec](../requirements/mcp.md#executables-named-by-configuration) gives the
full rule. The Python and
JavaScript bindings apply the same rule to configured extractors in `check_file`
and `checkFile`, through an `allow_config_commands` argument that defaults to
false, because an application may pass them a configuration from a repository it
doesn't trust. Across these hosts, the rule covers workers, adapters, and any
`extractors` entry that sets `command`. It doesn't cover extractors that use
their usual tool, such as `pdftotext` from `PATH`, because the repository didn't
choose that program.

Configured extractors follow the same rule as workers because the risk is the
same. A gate on workers alone would leave the route that we confirmed above.

The opt-in is a launch flag because configuration can't grant its own trust. It
names a folder because these settings often live at user level, where an on/off
flag would trust every repository the user opens, including one just cloned. `.`
is rejected for the same reason: it would mean whichever repository is open.

We compared how other tools scope this, from their documentation on 2026-12-11:

| Tool                                                                             | What we follow                                                                                                                                             | What we don't follow, and why                                                                                                           |
| -------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------- |
| [VS Code](https://code.visualstudio.com/docs/editing/workspaces/workspace-trust) | Trust belongs to a folder. Trusting a parent covers its subfolders.                                                                                        | The prompt and stored list, because a stdio server can't ask. The global off switch, because it trusts everything.                      |
| [direnv](https://direnv.net/man/direnv.toml.1.html)                              | Its whitelist `prefix` trusts every `.envrc` under a path, whatever the content. We compare whole folder names, so trusting `app` doesn't trust `app-old`. | `direnv allow` for one file. It needs a stored record and a command to revoke it.                                                       |
| [mise](https://mise.jdx.dev/cli/trust.html)                                      | Trust set by the user and tied to a path. Like its automatic trust for commands typed in a terminal, our CLI needs no flag.                                | Trust tied to file contents, which is its paranoid mode. A digest of the configuration misses the scripts that it runs.                 |
| [Claude Code](https://code.claude.com/docs/en/mcp)                               | A project's own committed settings can't approve its servers while the folder is untrusted.                                                                | Approval per named server. A configuration can name many programs, and a rename would block them again.                                 |
| [Deno](https://docs.deno.com/runtime/fundamentals/security/)                     | A launch flag grants permission, and it takes a scope.                                                                                                     | Scoping by program, as in `--allow-run=git`. Allowing `python3` would allow any script in any repository.                               |
| [rust-analyzer](https://rust-analyzer.github.io/book/security.html)              | Nothing                                                                                                                                                    | It "assumes that all code is trusted" and runs build scripts by default. Our servers open repositories that the user may not have read. |
| [Biome](https://biomejs.dev/linter/plugins/)                                     | Nothing                                                                                                                                                    | Its plugin and VS Code pages describe no check before plugins run in the editor.                                                        |

A blocked rule is reported as not run, with the flag's name, so the result never
looks clean. A built-in rule is blocked too when its input comes from a blocked
adapter or extractor.

The flag has limits that its help text must state:

- **It gives an agent a way to run code.** The MCP server reads the configuration
  on every call. An agent that can write files can add a worker and start it
  through `lint`, without its client's approval for shell commands. With the
  flag, the server can't promise to be read-only, and its tool descriptions must
  say so.
- **It covers everything below the folder.** Trusting `~/work` trusts each
  repository cloned there later. Name one project to avoid that.
- **A repository may ship the launch configuration.** It would have to guess the
  absolute path of its checkout, or name a broad one such as `/`. The client's own
  approval prompt is then the safeguard.

Absolute paths have a cost: a team can't check in one launch configuration that
works on every machine.

We rejected five variants:

- **Require the flag on the CLI too.** Every CI job and hook that uses a custom
  rule would pass it, so it would stop informing anyone.
- **Use one on/off flag.** It's simpler to set up, but it's unsafe at user level.
- **Store trust decisions, as VS Code does.** That needs storage, a
  prompt, and revocation in servers that have no interface of their own.
- **Ask the MCP client to approve each call.** The server can't verify that a
  person answered.
- **Pin the programs' digests at launch.** A digest covers the program and the
  scripts named in its command, but not the modules they import. An agent could
  edit one of those, so the pin would promise more than it does.

### One run

Each file is captured once. Built-in and worker rules read the same snapshot and
report into one run report with one gate, one baseline, and one exit status.

- **Suppressions.** The host applies inline directives to worker findings before
  it looks for unused ones. Today it doesn't, so a bare
  `omnicaliber-disable-next-line` above a worker finding leaves the finding in
  place and is then reported as unused.
- **Evaluation identity.** Identity moves from the file to the rule. Today,
  enabling one more built-in rule changes the file's identity and returns its
  accepted findings to the report. With workers in the same run, an edit to one
  worker script would do that to every rule's findings. Programs named by path
  count by digest. Programs found on `PATH` count by name, so a baseline recorded
  on one machine still works on another.
- **Models.** Built-in and worker rules share one provider, account, cache, and
  spending limit. Worker rules that call models still need `--budget`, because
  their number of requests can't be known in advance.
- **Concurrency.** A file's worker calls run one at a time, so `--jobs` also
  bounds worker processes. Captured worker inputs keep the `source_memory_mib`
  limit from [ADR 0036](0036-multi-artifact-worker-sources.md).

### Custom formats

A `formats` entry registers a format whose native views come from a worker
adapter. Under [ADR 0055](0055-core-owned-format-views.md), a native view reads a
file's own bytes, and a derivation produces another artifact. An adapter returns
fragments mapped to the original file, so it's a native view. Rules can't list
it in `derivations`, and findings don't record one.

An adapter that provides prose supplies the mapped-prose view. Built-in prose
rules then run on custom formats with no adapter-specific code. Adapters that
provide comments or declarations supply those views. A `formats` entry can
replace the bundled reader for a source-code extension, but not for a document,
data, or media format. TOML is the exception, because
only its declaration reader is bundled. The policy loader today rejects only
Markdown and HTML entries, so an adapter can take over other text formats, such as
JSON and YAML. That goes away, because built-in rules in the same run need the
native view.

### Author tools

`omnicaliber plugins` keeps the tools that aren't linting, as subcommands:

- `plugins test SUITE...` replaces `--test`.
- `plugins browser-plan` replaces `--browser-plan`.

The website host calls `plugins` twice: once for the browser plan, and once to
lint the captured page with worker rules. The second call moves to the main
command.

A rule that needs a live page is skipped for a file and reported, under
[ADR 0057](0057-hosts-skip-inapplicable-rules.md). It no longer needs a separate
configuration for the website host.

`--inspect` is removed. `omnicaliber describe` reports worker rules next to
built-in ones, without starting a worker.

## Implementation order

1. Add `--allow-config-commands DIR` to the MCP server and the matching argument
   to the bindings. Each host passes its decision as a required argument to the
   code that turns configuration into programs. That covers configured
   extractors now, and the code that loads adapters and workers must take the
   same argument. This closes an existing gap
   and must land before any server can reach a worker. The language server runs
   no configured programs until step 5 and gets its flag then.
2. Move evaluation identity from the file to the rule.
3. Merge the configuration formats and delete the policy format. Until step 5,
   `plugins` reads `omnicaliber.json` and gains `--jobs`. The main command rejects
   enabled worker rules and each new key that it can't honor yet.
4. Finish moving code comments into core views, and register custom formats.
5. Run worker rules from the shared file entry point, with suppressions, fixes,
   planning, `describe`, and the server opt-in.
6. Merge the watch loops and renderers from internal/523.
7. Remove linting from `plugins`, move the author tools, and fold this project's
   second self-check into its main configuration and baseline.

Each step updates its callers, examples, tests, and specs. Implementation isn't
part of internal/549.

## Consequences

A custom rule needs one manifest entry and one rule entry, and its findings
appear in the usual report. Every host that reads `omnicaliber.json` now has to
account for worker rules. The bindings and browser engine have no worker host,
so they can't run workers or adapters. They report each enabled worker rule, and
each built-in rule that needs an adapter's view, as unavailable. The browser
engine can't read manifests, so it treats any rule ID outside the `omnicaliber`
scope as a worker rule.

Anyone who lints an untrusted checkout with the CLI must isolate it.
The sandboxed tier in [ADR 0010](0010-sandboxed-plugin-tier.md) could later run
without the flag, because its guests have no ambient access.

Existing policies need rewriting, and existing baselines need regenerating. The
project is experimental, so no migration tool is planned.

A worker rule enabled for every file now meets every discovered format.
[ADR 0057](0057-hosts-skip-inapplicable-rules.md) covers it: the host skips a
worker rule for a file that it can't check, and reports the skip. A blocked
program, a failed adapter, or a host that can't run workers isn't a skip. The
rule applies there, so it fails by name.

This record supersedes the separate subcommand and policy file in ADR 0008, and
its statement that combined policies are out of scope. It also supersedes the
policy-level protocol declaration in
[ADR 0015](0015-protocol-version-negotiation.md) and the policy `jobs` setting
in ADR 0036. It refines the command syntax in
[ADR 0012](0012-rule-testing-harness.md) for `plugins --test` and in
[ADR 0019](0019-fix-application-and-validation.md) for `plugins --fix`, and the
scope of `semantics` in [ADR 0040](0040-revision-correspondence-and-acceptance.md).
The rest of those records stays in force, including worker processes, manifests,
version pins, and protocol negotiation.

Specs:
[configuration](../requirements/rules.md#worker-plugins),
[CLI](../requirements/cli.md#worker-rules-in-the-main-command),
[suppressions and baselines](../requirements/finding-management.md#directives-and-worker-rules),
[MCP](../requirements/mcp.md#executables-named-by-configuration),
[bindings](../requirements/bindings.md#programs-named-by-configuration),
and [LSP](../requirements/lsp.md#executables-named-by-configuration). The
implementation sketch maps the
decision to code.
