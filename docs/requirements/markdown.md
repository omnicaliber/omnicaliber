---
visibility: public
---

# Markdown document snapshots

## Why parse tables in the snapshot?

Like [mdast-util-gfm-table](https://github.com/syntax-tree/mdast-util-gfm-table),
we keep rows and cells in the tree. A distinct header kind lets callers
recognize column labels without counting rows. Splitting prose on pipes
would misread escaped pipes and leave syntax consumers with a paragraph.
The parser already knows which pipes separate cells and where links start.
Bindings expose the same containers. Paragraph-only operations such as
rewrite suggestions and citation checks no longer treat a table as a
paragraph. Cell links still appear in link traversal.

## Contract

- When given UTF-8 Markdown, `Document::parse` shall expose CommonMark block and
  inline structure, plus GFM footnotes and tables. Other extensions stay off.
- A table shall contain a `TableHead` row followed by `TableRow` nodes.
  Each row contains `TableCell` nodes with inline children. The delimiter
  belongs to the table span and contributes no text. Under the
  [GFM table rules](https://github.github.com/gfm/#tables-extension-),
  short rows get empty cells and excess cells stay outside the rendered
  content. The original source retains them. Comment extraction also reads
  HTML comments immediately after the final body cell's closing pipe. This
  lets a directive suppress the row or resume checking from that line. Other
  excess content contributes no directives. MDX keeps its own grammar.
- A footnote definition shall be a container of blocks, and a reference to a
  defined footnote an inline node. Both shall expose the label. A footnote is not
  a reference definition. `[^x]` without a definition is ordinary text.
- A document shall retain the original immutable source. Node IDs shall belong
  to that snapshot. Callers can traverse parents and children and inspect nodes
  in preorder, including the document root.
- Nodes shall expose their kind and half-open UTF-8 byte span in the original
  input. Container spans include syntax delimiters and may contain gaps or
  list/quote prefixes. They are source envelopes, not decoded-text edit maps.
- Text shall expose decoded entities and escapes. Links and images shall expose
  resolved destinations, titles, labels, and link syntax kinds. Collapsed
  references include the final `[]` in the link or image span. The
  [worker tree](rules.md#markdown-tree-input) uses these same spans. Fenced code
  shall expose its decoded info string.
- Effective reference definitions shall appear in source order. Duplicate
  definitions shall use the first definition, while source text retains all
  definitions.
- When a caller requests a valid source slice, the document shall return the
  exact original spelling. Invalid ranges or UTF-8 boundaries shall return
  `None` from the Rust source-slicing API.
- `position` shall return one-based lines and UTF-8 byte columns, recognizing LF,
  CRLF, and CR. EOF is valid. Out-of-range offsets and offsets inside a UTF-8
  character shall return `None`. Columns are neither display widths nor UTF-16
  units.
- `location` shall validate the original span and return exact spelling, its
  position, the starting line without its trailing line ending, and the prefix
  up to the span start. It shall reuse the document's lazy source index. Invalid
  spans shall return `None`.
- Parsing shall require no file access or network access.

## Section bodies

For [required sections](rules.md#required-sections), use the original bytes
between top-level headings. Ignore Unicode whitespace, parsed HTML comments
in Markdown and MDX expressions that contain only whitespace, line comments
or block comments. Skip the markers of parsed list items. A marker alone
or followed only by a comment leaves the section empty. Count other source,
including a populated list or a literal marker inside a code example.
[CommonMark](https://spec.commonmark.org/0.31.2/#list-items) allows empty
items. We use its distinction between the marker and the contents because
a list template can supply the marker before the author answers.
The [template comparison](rules.md#required-sections) gives no evidence
that a marker alone answers a question. A quoted heading belongs to the quote.
It cannot end the surrounding section.

[Research on book segmentation](https://aclanthology.org/D17-1077/) assigns
structural labels to pages. We keep structure separate from content quality
but use the explicit heading ranks in Markdown. Page classification gives
no evidence that a subsection title alone answers a template question.
Ignoring comments lets authors leave instructions in an empty section.
Removing comment syntax from raw text would also hide literal examples.

## Acceptance cases

For `Café`, EOF has byte offset 5 and column 6; an offset inside the two-byte
`é` is invalid. For an entity, decoded text and source spelling can differ in
length. A caller must use the original span to quote the input.

## Evidence

[Document API](../../src/lib.rs), [parser](../../src/artifacts/markdown/parser.rs),
[source positions](../../src/artifacts/markdown/source.rs), and
[CommonMark tests](../../tests/commonmark.rs) cover these contracts, including
CommonMark specification examples, deep nesting, references, and line endings.

## MDX

`Document::parse_mdx` shall read [MDX 3](https://mdxjs.com/docs/what-is-mdx/) into
the same tree as Markdown, so prose, heading, link, frontmatter, and
documentation rules read both. `syntax()` shall say which language a document
used. `.mdx` files and `--format mdx` shall select it.

- MDX has no indented code, autolinks such as `<https://example.com>`, HTML, or
  HTML comments. A `<` or `{` in text needs a backslash.
- JSX elements, expressions, and import or export blocks shall have their own
  node kinds. A JSX node shall give its element name, and the element's children
  shall be its child nodes.
- GFM footnotes shall be on, as in Markdown.
- A leading YAML block shall always be frontmatter. MDX would otherwise read its
  `{` and `<` as JavaScript and JSX.
- Every span shall hold original bytes, including after entities, escapes, tabs,
  CRLF, and quote or list prefixes.

Malformed MDX shall fail the file, with a message that gives a line and column. A report
shall give that message once, and not for each rule. Other files shall still report. The file shall not be read as Markdown instead,
because Markdown would treat nested text as code and leave it out. Where the cause
is a common Markdown habit, such as an HTML comment or an autolink, the message
shall say what to write in MDX.

JavaScript is checked for syntax, only to find where each block or expression
ends. When it is invalid, the message shall point at the block or expression where
the error starts. If the same text appears more than once, the message can point
at the end of the file instead. A file shall also fail when finding the end of its
JavaScript takes too many tries. That limits the time spent on malformed input. A
valid file can reach the limit only if it has very long JavaScript with an
unmatched bracket in a comment, template, regular expression, or JSX text.

Some frameworks add syntax that MDX itself rejects, such as a `{#id}` after a
heading or `$\frac{a}{b}$` math. Those files fail here too, as they do in the
official parser without the framework.

Rules that read comments, such as `omnicaliber/sync` and `omnicaliber/todo-date`, shall
read the JavaScript comments in an MDX file's expressions and in its import and
export blocks. Exported constants shall be declarations that a
[sync directive](rules.md#synced-values) can compare. Comments inside component props
aren't read. `omnicaliber/references-exist` shall check the
[references in these comments](references.md#comments-in-mdx).

Some malformed input makes the parser panic. Native builds shall report that as a
failure of the file. WebAssembly can't catch a panic, so in the browser it stops the
module.

### Comments in comparable tools

These were checked on 2026-12-12 by running the tools on small test files, and by reading
the source or documentation that each row links. The versions are eslint-mdx 3.10.2 with ESLint 9.39.5, remark-lint
10.0.1 with remark-mdx 3.1.1, textlint 16.1.4 with textlint-plugin-mdx 1.1.0, Vale
3.31.0, Prettier 3.10.2, CSpell 10.7.0, Oxlint 1.97.0, eslint-plugin-import 2.32.0,
and Buf 1.76.0.

**Which comments a rule reads.** ESLint's `no-warning-comments` is the closest match to
our TODO rules.

| Tool                                                                                                          | What we follow                                                                                                                                         | What we reject, and why                                                                                                |
| ------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------- |
| [eslint-mdx](https://github.com/mdx-js/eslint-mdx/blob/eslint-mdx%403.10.2/packages/eslint-mdx/src/worker.ts) | It reads comments in import and export blocks, in comment-only expressions, and beside other code in an expression. It doesn't read comments in props. | Nothing. Like us, it says nothing about the comments that it leaves out, so our rule reference names them.             |
| ESLint and Oxlint on `.jsx`                                                                                   | Nothing yet.                                                                                                                                           | They also read comments in props. Our MDX tree gives a component's name but not the positions of its props.            |
| [CSpell](https://github.com/streetsidesoftware/cspell)                                                        | Nothing.                                                                                                                                               | It checks the whole file as plain text, so it reads every comment, but it can't tell a comment from prose or a string. |

**What a suppression in JavaScript affects.** Every tool below accepts a suppression in
a comment-only expression. They differ on `/* tool-disable */` in an import or export
block, and on `{value /* tool-disable */}`.

| Tool                                                                                                                                                                                                                                                             | What we follow                               | What we reject, and why                                                                                                                 |
| ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------- |
| [Vale](https://github.com/vale-cli/vale/blob/v3.31.0/internal/lint/mdx.go), [remark-lint](https://github.com/syntax-tree/mdast-comment-marker/blob/3.0.0/lib/index.js), and [textlint](https://github.com/textlint/textlint-plugin-mdx/blob/v1.1.0/src/parse.ts) | Neither place affects prose rules.           | Nothing. These tools have no rules that read JavaScript comments.                                                                       |
| [eslint-mdx](https://github.com/mdx-js/eslint-mdx/blob/eslint-mdx%403.10.2/packages/eslint-mdx/src/worker.ts)                                                                                                                                                    | Both places affect rules that read comments. | Both places also turn off its Markdown rules. A comment about code at the top of a page would then hide findings in the prose below it. |

**A `--format` that disagrees with the extension.** The named format decides a file's
comment syntax as well as its prose, so `--format markdown page.mdx` reads `<!-- -->`
comments and treats `{/* */}` as text.

| Tool                                                | What we follow                                                                                                                                                                                 | What we reject, and why                                                                                                                                      |
| --------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| [Prettier](https://prettier.io/docs/options#parser) | `--parser` overrides the extension for prose and comments. With `--parser markdown`, `<!-- prettier-ignore -->` works and `{/* prettier-ignore */}` is text.                                   | With `--parser mdx`, it also obeys HTML comments. MDX has none, so we [fail the file](#mdx) and say what to write.                                           |
| [Vale](https://docs.vale.sh/topics/.vale.ini)       | `[formats]` does the same. With `mdx = md`, it obeys `<!-- vale off -->` and ignores `{/* vale off */}`. The mapping covers every file with the extension, so one file is never read two ways. | It also obeys HTML comments in MDX, as above. We have no setting for this yet, only [a Someday entry](cli.md#someday-map-an-extension-to-a-built-in-format). |
| ESLint `--parser` and remark `--use`                | The parser or plugin that the user picks decides prose and comments together. Without remark-mdx, remark reads `{/* lint disable */}` as text.                                                 | The user names a package. Our formats are built in, so a format name is enough.                                                                              |

Neither Prettier nor Vale reads linked files or base revisions, so the rule for those is
ours. `--format markdown` or `--format mdx` shall also apply to the Markdown and MDX
files that a checked file links, and to base revisions. Linked code and data files shall
keep their own syntax, because the user named a format for documents.

We first planned to skip the comment rules on a conflict and report them as skipped. We
rejected that. It left directives unchecked in a file whose format the user had already
named.

**Malformed MDX.**

| Tool                                                                                                          | What we follow                                                          | What we reject, and why                                                                                        |
| ------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------- |
| eslint-mdx, remark-lint, and textlint                                                                         | A file with an unclosed component fails.                                | Nothing. textlint gives no position or cause, and we give both.                                                |
| Vale, Prettier, and CSpell                                                                                    | Nothing.                                                                | They accept an unclosed `<Note>`. Prettier reports that the file passes. Vale and CSpell still check the text. |
| [eslint-plugin-import](https://github.com/import-js/eslint-plugin-import/blob/v2.32.0/src/rules/namespace.js) | When a linked file doesn't parse, the file that links it gets an error. | Nothing.                                                                                                       |
| [Buf](https://buf.build/docs/breaking/)                                                                       | `buf breaking` fails when the revision it compares with doesn't parse.  | Nothing.                                                                                                       |

**One reader for each file.** eslint-mdx, remark-lint, textlint, and Vale read both the
prose and the comments of a file as MDX. The browser engine shall do the same.

### Choice of MDX parser

These were checked on 2026-12-12 from each project's source and registry page.

| Parser                                                                                                                          | What we follow                                                                                                                                                                           | What we reject, and why                                                                                                                                                                                                                           |
| ------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [`markdown` 1.0.0](https://docs.rs/crate/markdown/1.0.0) (2025-04-23)                                                           | We use it. It is a Rust port of micromark, the parser in the official MDX compiler. It gives byte offsets for each node, has one small dependency, and lets the caller check JavaScript. | It stops at the first error, so a malformed file has no partial result. Some malformed input [makes it panic](https://github.com/wooorm/markdown-rs/issues/225). We report that as a failure of the file. It has had no release since April 2025. |
| [`mdxjs` 1.0.4](https://docs.rs/crate/mdxjs/1.0.4) (2025-06-12)                                                                 | Nothing.                                                                                                                                                                                 | It compiles MDX to JavaScript with the same parser, and adds the SWC compiler, which we don't need.                                                                                                                                               |
| [`satteri-pulldown-cmark` 0.6.7](https://docs.rs/crate/satteri-pulldown-cmark/0.6.7) (2026-11-07)                               | Nothing.                                                                                                                                                                                 | It discards MDX errors from its first pass, so a malformed file could look clean.                                                                                                                                                                 |
| [`biome_markdown_parser` 0.7.3](https://docs.rs/crate/biome_markdown_parser/0.7.3) (2026-11-18)                                 | It recovers from errors and keeps a full tree. That makes it the one to check again later.                                                                                               | Biome keeps its MDX support [out of release builds](https://github.com/biomejs/biome/blob/main/crates/biome_markdown_parser/Cargo.toml).                                                                                                          |
| [`pulldown-cmark` 0.13.6](https://docs.rs/crate/pulldown-cmark/0.13.6) and [`comrak` 1.4.0](https://docs.rs/crate/comrak/1.4.0) | We keep `pulldown-cmark` for Markdown.                                                                                                                                                   | Neither reads MDX.                                                                                                                                                                                                                                |

The `markdown` crate needs a JavaScript parser from its caller. We use the
tree-sitter grammar that already reads JavaScript comments. The official compiler
uses [acorn](https://github.com/micromark/micromark-extension-mdxjs-esm/blob/main/dev/lib/syntax.js),
which also rejects some errors that the grammar accepts, so a file that we read
can still fail to compile.

We compared the tree with remark-mdx 3.1.1 on 5,602 MDX files from the
documentation of Astro, Docusaurus, MDX, Next.js, shadcn/ui, and Tailwind CSS. All
but three files gave the same result, and one of the others failed in both. Two translated Astro pages failed here
because a list item overlaps a component, which remark-mdx accepts. One Docusaurus
page that acorn rejects passed.

Evidence: [MDX reader](../../src/artifacts/markdown/mdx.rs),
[JavaScript checks](../../syntax/src/embedded.rs), and [tests](../../tests/mdx.rs).

## Email addresses

The [email address facts](rules.md#email-addresses) of a Markdown document shall
come from:

- Email autolinks, inline links, and reference links.
- Prose, as a reader sees it, so `a&#64;example.com` gives `a@example.com`.
- Inline code and code blocks, with the `code` label.
- `href` attributes and text in raw HTML. A `code`, `pre`, `kbd`, or `samp` element
  in an HTML block gives the `code` label.
- In MDX, an `href` that is a string, and the JavaScript in expressions, imports,
  and exports. The JavaScript has the `code` label.

A link's evidence is the whole link, an HTML attribute, or, in MDX, the whole
element. Text gives only the address itself.

In MDX, these shall be reported as not read:

- An `href` that builds a `mailto:` URL in JavaScript.
- A prop that holds an address inside JSX.
- JavaScript whose JSX builds a `mailto:` URL from parts, percent-encodes a recipient,
  or writes the `@` as a character reference.

These shall give no addresses, and nothing shall report them:

- Image destinations, link titles, and reference definitions that no link uses.
- Comments, hidden elements in HTML blocks, and the
  [elements that HTML leaves out](html.md#email-addresses).
- An address that an inline HTML tag splits, such as `a@<b>example</b>.com`.
- HTML attributes and MDX props other than `href`, unless a prop holds an address
  inside JSX.
- An MDX `href` whose JavaScript doesn't contain `mailto:`.
- Frontmatter outside the [prose fields](#prose-in-frontmatter) when the
  parser recognizes it. The worker email address
  input uses plain CommonMark for Markdown, so it can include other fields too.

## YAML frontmatter

The CLI and browser shall recognize YAML frontmatter in Markdown regardless of
which rules run. Rust callers can use `Document::parse_with_front_matter` for
the same behavior. `Document::parse` and the SDKs' plain Markdown parsers treat
the entire source as CommonMark.

The frontmatter parser recognizes an opening `---` line at the start of the source,
with an optional UTF-8 BOM. A `---` or `...` line closes the block. Delimiters may
have trailing spaces or tabs. LF, CRLF, and CR line endings retain their original
spelling. An opening delimiter without a closing delimiter is an error.

Saphyr parses the enclosed YAML. The root must be a mapping or null for an empty
block. Mapping keys must be strings. Values may be strings, integers, floats,
booleans, nulls, sequences, or nested mappings. Duplicate keys, malformed YAML,
unsupported values such as custom tags, and nesting beyond 128 levels fail with
an error carrying an original UTF-8 byte location. Its message gives the line and
byte column.

`front_matter()` exposes the block and its decoded values. `get` selects a
case-sensitive mapping key. Sequence items have individual locations. String
values retain YAML decoding, including escapes and folded or literal blocks;
`as_str` does not coerce other scalar types. Rules can count decoded characters
without counting quotes or delimiters.

Scalar spans use original-document UTF-8 bytes. They are source envelopes, not
maps from each decoded character to its source spelling. Collection spans are
empty ranges at their starting locations; their children supply scalar spans.
The block span includes its delimiters and closing line ending.

YAML aliases resolve through Saphyr. An alias node points to the alias spelling;
children of aliased collections retain locations in the anchor definition.

The Markdown tree, reference definitions, and body prose exclude the metadata.
Their spans still index the full original source. The optional
[`omnicaliber/front-matter-schema` rule](rules.md#front-matter-schema-validation) checks
metadata against a configured schema.

### Prose in frontmatter

Markdown and MDX prose shall cover only the body by default. Adding a rule
that reads YAML shall never change the text a prose rule sees. To check titles
and summaries too, put this in `omnicaliber.json` and run
`omnicaliber check post.md`:

```json
{
  "structured": { "front_matter_fields": ["Title", "Summary"] },
  "rules": { "omnicaliber/no-em-dash": {} }
}
```

- Names match top-level YAML keys exactly. Use `title` for a lowercase key.
  A path override can replace the [selection](structured.md#configuration-and-selection).
  Rust callers can use `Document::with_front_matter_fields` on a document
  parsed with frontmatter. `suggest` uses the same selection for the original
  and each candidate. It reports findings in YAML but only proposes edits to
  paragraphs and headings.
- Built-in prose rules and workers that request `prose` shall read each selected
  string once, in source order, as a separate plain-text block before the body.
  This includes rules that send prose to a model. Keys and comments stay out.
  Missing fields add no text. Use a schema to require them. A selected value
  of another type shall appear as [unread](prose.md#text-that-isnt-read).
- Literal contents of plain and quoted strings map byte for byte. If YAML
  decoding changes the text, findings cite the scalar's source span. A broken
  block fails the document check and leaves coverage incomplete. Reading it
  as CommonMark could turn a title into a heading or count keys as prose.

[Vale](https://vale.sh/features/markup) skips frontmatter until a rule asks
for a field. We follow that default so adding a metadata check can't expose
internal fields to prose rules. We select fields once per file because the same
prose policy should apply across rules.
[Smartling](https://help.smartling.com/hc/en-us/articles/360012489774-Markdown)
also makes YAML translation optional, then lets translators exclude paths.
We list the fields to include so a new internal field stays private by default.
A worker can request [decoded fields](rules.md#frontmatter-input) for nested
values.

[Barbaresi's Trafilatura study](https://aclanthology.org/2021.acl-demo.15/)
separates metadata from main text in web pages. We keep that distinction in
the syntax tree. The study doesn't establish which fields a Markdown template
renders, so the prose view uses explicit names.

[Front-matter tests](../../tests/front_matter.rs) cover decoding, Unicode offsets,
line endings, errors, and body locations.

Shared heading extraction and original heading evidence follow the
[omnicaliber/heading-increment contract](rules.md#heading-increment).
