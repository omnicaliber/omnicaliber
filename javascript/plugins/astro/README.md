# Check prose in Astro components

Install this optional plugin with Node 22.12 or later. From the OmniCaliber
checkout, run `npm ci --prefix javascript/plugins/astro`. You can also copy
that directory to your project before installing. The CLI starts the worker
when a rule needs Astro prose. The worker parses the source without loading
your Astro configuration, running component code or building the site.

Add the following to your project configuration. Adjust the manifest path
relative to the configuration file. Choose only the options you need.

```json
{
  "plugins": [
    { "manifest": "javascript/plugins/astro/plugin.json", "version": "0.1.0" }
  ],
  "formats": {
    "astro": {
      "id": "astro/prose",
      "options": {
        "comments": true,
        "attributes": ["title", "alt"],
        "fields": ["cards[*].heading", "cards[*].description"]
      }
    }
  },
  "rules": {
    "omnicaliber/no-em-dash": {}
  }
}
```

Run `omnicaliber check src` from your project root. The configured extension
also works with `omnicaliber check --format astro -` on stdin.

## Which files contain the copy?

A Starlight site can keep all its articles in Markdown. Its Astro
components may contain only slots and translation calls. A clean
component check can therefore cover no article text. Run
`omnicaliber check src/content/docs` for the articles. After a static
build, check the HTML in `dist/` for text that layouts and components add.

## What gets checked?

With `"options": {}`, the worker checks literal template text, including
elements inside expressions. For example, it sees the words `Read more`
in `{ready && <a href={url}>Read more</a>}`. It can't determine whether
the link will appear. It skips scripts, styles, code samples,
HTML elements with a static `hidden` attribute and the other exclusions in
[the worker](index.mjs). It separates text across markup and dynamic
expressions with spaces. A decoded HTML entity points to its original
spelling.

The example enables additional checks.

- `comments` includes the compiler's JavaScript and TypeScript comments as
  prose, including comments in frontmatter. HTML comments stay out. The
  worker supplies neither code context nor suppression directives.
- `attributes` selects literal attribute and component prop values by
  exact name. It skips braced expressions such as `title={page.title}`.
- `fields` selects string literals in a top-level frontmatter array of
  objects. Each selector names a binding and a direct property. For
  example, the configuration above checks both sentences below and
  ignores the identifier.

```astro
---
const cards = [
  { id: "start", heading: "Get started", description: "Create your account." },
];
---
{cards.map(card => <Card {...card} />)}
```

Field selectors apply to every Astro file in the configuration. Use a
separate configuration for a directory if the same name has different
meanings elsewhere. Files without a selected binding still get template
checks. A selected binding declared by destructuring fails the check.
For a selected array, each item needs a single literal value for each
selected field. Calls, spreads, computed keys and missing fields make
that selection unreliable. The worker reports an error for the file,
as it does for syntax errors. Other files can still report findings.
An escaped string maps to its full contents between the quotes.

This plugin requires a host that runs configured programs. The editor
server and browser playground don't load it. To test the worker, run
`npm test --prefix javascript/plugins/astro` from the checkout.
