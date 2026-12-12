---
status: accepted
date: 2026-12-10
visibility: public
---

# 0050: Assemble project relationships from typed records and parsed references

## Context

A stale decision-record check needs facts from many files. It must know which
files are decision records, which record replaces which, and where a document
links a record. Rules see one document at a time. Rule locality is either
`Occurrence` or `Document`, and the CLI checks each input separately.

[ADR 0016](0016-relationship-overlay.md) chose the relationship overlay and
[ADR 0022](0022-relationship-check-contract.md) asked the host to resolve related
context before a rule runs. Neither said how a host learns those relationships
from a project's files. [ADR 0026](0026-conceptual-type-facet.md) defined
conceptual types with deterministic signals, but only rule gating used them.
[ADR 0042](0042-managed-relationship-inputs.md) supplies managed inputs to worker
plugins. Built-in rules cannot declare those inputs.

internal/467 proposed running a script that reads ADR front matter and scans
Markdown links. The script would write a JSON inventory for a collection rule.
That duplicates parsing the engine already owns. The script needed its own code
fence, code span, comment, and path handling, and it still missed link forms
that the Markdown parser handles. It also decided record membership from file
names instead of from the project's type configuration.

## Options

**An external inventory and a collection rule.** A script writes records that a
structured rule reads. It needs no engine change. Every project must maintain a
second Markdown reader, and its results can disagree with the parser that
reports other findings.

**A project-scope rule stage.** A new locality hands one rule every file in the
run. This is the most general shape. It changes per-file execution, incremental
reruns, watch cycles, and per-file baselines, and findings must be routed back
to the file they belong to.

**Host-assembled project relationships for each document.** The host builds the
project facts once and gives each referring document its own view. A finding
belongs to the document that contains the reference, so per-file execution,
suppressions, and baselines keep working.

## Decision

Use host-assembled project relationships.

- Project inputs declare the inventory, as they already do for `--references`.
  A configuration's `project` key names the file, so any run that finds the
  configuration gets the relationships. `--project FILE.json` replaces it
  without enabling the reference existence check. A project may set `gitignore: true` to leave out paths that
  `.gitignore` files inside its root ignore.
- An optional `supersession` section names a conceptual type, a front-matter
  field, and a reference type. The host assigns the type to each inventoried
  Markdown file with the configuration's deterministic facet signals:
  front-matter `type:`, path globs, and filenames. A model never decides
  membership. The configuration must have a signal that assigns the type.
- The host reads the field from each record. It resolves the value through the
  reference type's definitions to exactly one record of the same type, and adds
  a `core.supersedes` edge. A missing, ambiguous, foreign, or unreadable value
  becomes an error for that record.
- For each referring document, the host passes its project identity, its
  references from the Markdown parser and the configured reference types, the
  resolver, and the supersession edges as a `ProjectRelationships` service.
- A rule reads this service through the `ProjectRelationships` executor stage.
  The stage shares the document's suppressions. The service is an asynchronous
  host capability like model and URL services, declared with
  `requires_provider`. Synchronous entry points and the browser reject the rule,
  the LSP server drops it with the other asynchronous-service rules, and an
  asynchronous run without project inputs reports an error for it.
- The relationship overlay keeps the records, edges, and record errors as data.
  The rule in `rules-standard` builds the graph and the findings.
- `omnicaliber/stale-adr-reference` is the first such rule. It adds the
  document's reference edges to the supersession edges and runs
  `stale_adr_references`. A reference whose chain ends at a record with an
  error, or that is ambiguous among candidates including a record, becomes an
  evaluation error, not a finding or a pass. Self-links add no edge.

## Consequences

Projects describe record types and identifiers in configuration, not code.
The engine still embeds no ADR filename layout. The reference parser and the
stale check now agree on which links exist.

Loading a supersession declaration reads every inventoried Markdown file's front
matter once per run, or once per watch cycle. Membership is only as complete as
the deterministic signals. The rule documentation states this and the other
limits, including that a link's fragment does not change which record it names.

Worker plugins do not receive project relationships, and plugin runs do not
supply the service to built-in rules.

The ADR numbering check still reads a script-generated inventory. Moving it to
project relationships, and checking links between decision records by record
order, are follow-ups.

The [cross-artifact references specification](../requirements/references.md)
describes project inputs and the rule. The
[CLI specification](../requirements/cli.md) describes `--project`.
