# Security policy

## Report a vulnerability

Report it [privately on GitHub](https://github.com/omnicaliber/omnicaliber/security/advisories/new).
Don't open a public issue or pull request. Only the maintainers and people they
invite can see your report. We'll reply there and credit you in the advisory,
unless you ask us not to.

Include the output of `omnicaliber --version`, your operating system, and the
smallest configuration and input that show the problem. Remove API keys and
private text first.

For a problem in omnicaliber-pre-commit,
[use its own form](https://github.com/omnicaliber/omnicaliber-pre-commit/security/advisories/new).

## Supported versions

OmniCaliber is alpha software. We fix vulnerabilities in a new release and don't
update older ones.

## What counts as a vulnerability

Examples include:

- The content of a checked document runs code or exposes an API key.
- The MCP server or the language server starts a program that a configuration names,
  without `--allow-config-commands` for that folder.
- A release archive contains something other than what its tag builds.

A sandboxed component that can read a file, open a socket, inherit credentials
or run an unapproved export also warrants a private report. Keep the host
policy, verification roots and cache outside the checkout. Pin the reviewed
lock digest in CI. Offline checks cannot detect remote revocation.

Command plugins and ordinary configuration require trust:

- When you check files from the command line, OmniCaliber runs the plugins and
  extractor commands that the configuration names, with your permissions and no
  sandbox.
- A configuration can choose the endpoint that receives document text and your API
  key. This also applies to the MCP server, and `--allow-config-commands` doesn't
  control it.

Review a project's configuration before you run OmniCaliber on code you don't trust,
and don't give OmniCaliber an API key there.
