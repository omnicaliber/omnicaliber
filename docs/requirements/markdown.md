---
visibility: public
---

# Markdown document snapshots

## Contract

- When given UTF-8 Markdown, `Document::parse` shall expose CommonMark block and
  inline structure, plus GFM footnotes. All other extensions shall be disabled.
  GFM tables, task lists, and strikethrough have no extension semantics.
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
  resolved destinations, titles, labels, and link syntax kinds. Fenced code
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

## Acceptance cases

For `Café`, EOF has byte offset 5 and column 6; an offset inside the two-byte
`é` is invalid. For an entity, decoded text and source spelling can differ in
length. A caller must use the original span to quote the input.

## Evidence

[Document API](../../src/lib.rs), [parser](../../src/artifacts/markdown/parser.rs),
[source positions](../../src/artifacts/markdown/source.rs), and
[CommonMark tests](../../tests/commonmark.rs) cover these contracts, including
CommonMark specification examples, deep nesting, references, and line endings.

## YAML front matter

Rust callers may opt into `Document::parse_with_front_matter`. `Document::parse`
continues to parse the body alone. The SDKs use that default. The CLI enables front-matter parsing when the
`omnicaliber/front-matter-schema` rule is selected.

The opt-in parser recognizes an opening `---` line at the start of the source,
with an optional UTF-8 BOM. A `---` or `...` line closes the block. Delimiters may
have trailing spaces or tabs. LF, CRLF, and CR line endings retain their original
spelling. An opening delimiter without a closing delimiter is an error.

Saphyr parses the enclosed YAML. The root must be a mapping or null for an empty
block. Mapping keys must be strings. Values may be strings, integers, floats,
booleans, nulls, sequences, or nested mappings. Duplicate keys, malformed YAML,
unsupported values such as custom tags, and nesting beyond 128 levels fail with
an error carrying an original UTF-8 byte location.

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
metadata against a configured schema. Selection of metadata fields for semantic
checks remains separate work.

[Front-matter tests](../../tests/front_matter.rs) cover decoding, Unicode offsets,
line endings, errors, and body locations.

Shared heading extraction and original heading evidence follow the
[omnicaliber/heading-increment contract](rules.md#heading-increment).
