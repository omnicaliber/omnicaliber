---
documentation-type: tutorial
title: Check your first document
description: Find and remove a problem in the browser playground.
---

In this lesson, you will check an example document. Then you will change its text
and see the result.

A browser is necessary. This lesson uses deterministic checks. No API key or
repository access is necessary.

## Check the example

1. Open the [browser playground](/omnicaliber/playground/) in a new tab. <!-- omnicaliber-disable-line omnicaliber/references-exist: Pages copies the playground from a separate build. -->
2. In "Example", select "Explore the overlay".
3. Select "Reset example".
4. Select "Findings".

The example has two findings from `omnicaliber/no-em-dash`. This rule identifies an em dash in
prose. The example also has an em dash in code. The rule does not give a finding for that
character.

## Find the source

1. Select the last finding.
2. Examine "Source evidence".

The source shows `&mdash;`. Markdown converts this text to an em dash. The finding
points to the source text.

## Change the document

1. Replace all text in "Document source" with this sentence:

   ```text
   The document is ready.
   ```

2. Wait for the check to complete.

The status shows "Completed · clean". The selected rules give no findings.
This result applies only to those rules.

The lesson is completed. [Check results and their limits](/omnicaliber/explanation/check-results/)
explains what the result means.
