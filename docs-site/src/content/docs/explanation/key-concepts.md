---
documentation-type: explanation
title: Key concepts
description: How rules use different views of a file, semantic overlays, and relationships between files to check a project.
---

A specification refers to an old decision. The link works. What can a linter find?

One rule checks that the decision exists. A second rule checks whether
a new decision replaces it. The second rule uses information from files
that the specification does not refer to.

In OmniCaliber, a rule can use information from a related document,
an image in the file, or a plugin that reads a set of files.

## Relationships between documents

In this example, the project uses architecture decision records (ADRs).
The specification refers to ADR-0001. Each time the team replaces a
decision, it adds the number of the new record to the old one.

```text
Specification   refers to     ADR-0001
ADR-0001        replaced by   ADR-0002
ADR-0002        replaced by   ADR-0003
```

In the **graph** above, each document is a node.
Each relationship is an edge with a type and a direction.
The type tells the rule if one decision replaces a second decision
or only refers to it.

With the [project configuration for ADRs](/how-to/spec-driven-development/),
`omnicaliber/references-exist` finds the target.
`omnicaliber/stale-adr-reference` follows the replacements to ADR-0003.
The finding points to the reference in the specification.

If ADR-0003 names ADR-0001 as its replacement, there is a cycle.
The rule cannot identify a current decision. OmniCaliber gives an
execution failure for that reference.

[Checkov connection policies](https://www.checkov.io/3.Custom%20Policies/YAML%20Custom%20Policies.html#connection-state-block)
informed this design. Checkov can check whether a load balancer has a
connection to a security group. The ADR rule follows a sequence of connections.

## Views and derivations

What if the word you want to check appears only in a diagram in a PDF?
The word can be in the pixels of an embedded image and absent from
the PDF text. A prose rule uses a **view** of the words as text.
To get that text, you can select two **derivations** for the rule.
Each derivation makes a new artifact from its input.

| Derivation            | Input      | Output                                        |
| --------------------- | ---------- | --------------------------------------------- |
| `pdf-embedded-images` | PDF        | Images from the PDF                           |
| `image-ocr`           | Each image | Text from optical character recognition (OCR) |

The rule can now check the words in the diagram. A finding records the two
steps. When locations are available, you can see which part of the image
contains the word. You can then check whether the error is in the diagram
or in the OCR result.

Rules can use the same images for different checks. For example, one
rule can check the pixels while a prose rule checks the text.
OmniCaliber gets the images from the PDF only once per file in a run.

The [Apache UIMA developer guide](https://github.com/apache/uima-uimaj/blob/main/uimaj-documentation/src/docs/asciidoc/tug/tug.multi_views.adoc)
gives a related example. One component makes an English transcript from
audio. A second component uses the transcript to make a German translation.

## Semantic overlays

A view gives a rule data to read. An **overlay** records what parts of
that data mean. For example, a diagram can contain the sentence
"Sales in May were twice the sales in April."
The claim overlay identifies this sentence as a possible claim.
You can check the wording against the image. To check the claim itself,
you can compare the sales figures for April and May.

The [fact check rule](/reference/rules/#omnicaliberfact-check)
can compare a public claim with evidence from the web.
For this check, OmniCaliber sends selected claims to an external provider.
Requests can cost money even when the result is inconclusive.

Open the [browser playground](/playground/) and select "Explore the overlay". <!-- omnicaliber-disable-line omnicaliber/references-exist: Pages copies the playground from a separate build. -->
**Semantic overlay** shows possible claims and document structure.
Select a claim to see its source.

The graph of decisions is also an overlay. It records relationships
between documents without changes to the source files.
The same reference can pass the first check and cause a finding in the second.

In [Apache UIMA](https://github.com/apache/uima-uimaj/blob/main/uimaj-core/src/main/java/org/apache/uima/cas/CAS.java),
a view gives access to the text and its annotations. In OmniCaliber,
the overlay keeps the claim with its source locations. Rules decide
what to do with that evidence.

## Workers and rules over file sets

Your team wants to check that each feature flag in TypeScript code
has an entry in a JSON file.
You can write a rule for this requirement in a plugin.
A **worker** is a program that runs the plugin in its own process.
One worker can receive requests for many files.

A file-set rule can name two sets of files for this check.
For each `collect` request, the worker gives the flag names from one
source file or the entries from the JSON file. The worker compares
the two lists in one `compare` request. Even if you check only one
source file in the set, the rule uses all members of the two sets.

If OmniCaliber cannot read the JSON file, the rule cannot show that a
flag has no entry. The rule author can use `requires_complete` to specify
that all entries are necessary for this finding.
If the file is unavailable, the report does not include this finding.
It includes the failure and other findings that have sufficient evidence.

[Check results and their limits](/explanation/check-results/)
explains how to read a partial result.

[ESLint plugins](https://eslint.org/docs/latest/use/configure/plugins)
informed how you select plugin rules by name.
[HashiCorp go-plugin](https://github.com/hashicorp/go-plugin) also runs
plugins in child processes. A worker runs with your permissions.
Use only workers you trust.

OmniCaliber is experimental. The worker protocol can change.
For examples of individual rules, see the guides for
[Python](/how-to/python-rule/) and
[JavaScript](/how-to/javascript-rule/).
