---
documentation-type: reference
title: Rules
description: First-party rules, their default severity, and their required analysis.
---

<!-- Generated from rule definitions by `bash tools/rule-codegen/generate.sh`. Do not edit. -->

## `omnicaliber/acronym-expansion`

An acronym is used before its expansion, is never expanded, or is expanded more than once.

A reader who meets an unexplained acronym must guess or search for its meaning. A second expansion suggests the first was missed or the passage was copied.

Write the long form followed by the acronym in parentheses at its first use, and use the acronym alone afterward. List acronyms that need no expansion in the known option.

Limitations:

- In Markdown, prose rules don't check Markdown code, HTML attributes such as \`alt\`, or hidden and code elements in HTML blocks. An indented admonition body after a blank line is code in CommonMark, so it isn't checked either, but the report lists it as unread. In MDX, prose rules also leave out component props such as \`title\`, and JavaScript in imports, exports, and expressions. The report lists JavaScript as unread when it holds JSX with text or is only a string.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `warning`. Required analysis: `prose`. Locality: `document`.

## `omnicaliber/ai-generated-image`

Pangram estimates whether AI generated or edited a PNG.

A publication policy may require a reviewer to check how contributors created the work.

Ask the contributor for source material. A detector score cannot establish authorship.

Limitations:

- Requires the Pangram provider and a budget. Detection can misclassify human work.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `warning`. Required analysis: `image-pixels`. Locality: `document`.

## `omnicaliber/ai-generated-prose`

Pangram scores passages of decoded prose for signs of AI generation.

A publication policy may require a reviewer to check how contributors created the work.

Ask the contributor for source material. A detector score cannot establish authorship.

Limitations:

- Requires the Pangram provider and a budget. Detection can misclassify human work.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `warning`. Required analysis: `prose`. Locality: `document`.

## `omnicaliber/date-interval`

A selected YYYY-MM-DD interval starts after its end, or on an exclusive end date.

Calendar-valid dates can still describe a reversed or disallowed empty interval.

Correct the start and end dates or the inclusive boundary policy.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `error`. Required analysis: `structured`. Locality: `document`.

## `omnicaliber/documentation`

Check scoped Markdown sentence and paragraph limits, punctuation, vocabulary spelling, and structure under Issue 9.

Declared deterministic checks cannot establish approved meanings or page purpose.

Correct the source or supply a narrowly justified exception. Review omitted checks before claiming conformance.

Limitations:

- Doesn't check text inside HTML blocks, such as \`\<details>\`, or an indented admonition body after a blank line, which is code in CommonMark.
- In MDX, doesn't check component props, or JavaScript in imports, exports, and expressions.

Suite: `contrib`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `warning`. Required analysis: `markdown-structure`. Locality: `document`.

## `omnicaliber/documentation-decision-model`

Opt-in judgments of page purpose, required content, instruction voice, vocabulary usage, and uncertainty language.

Missing dictionaries, uncertain judgments, and provider failures remain incomplete checks.

Review retained source evidence and uncalibrated scores. Supply missing context or correct the prose.

Suite: `contrib`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `warning`. Required analysis: `markdown-structure`. Locality: `document`.

## `omnicaliber/em-dash-frequency`

Em dashes exceed the configured rate per 1,000 prose words. One finding per document.

An occasional em dash may be fine while a high density signals machine-generated or over-punctuated prose.

Reduce em-dash usage below the configured rate, or raise the limit if the density is intended.

Limitations:

- In Markdown, prose rules don't check Markdown code, HTML attributes such as \`alt\`, or hidden and code elements in HTML blocks. An indented admonition body after a blank line is code in CommonMark, so it isn't checked either, but the report lists it as unread. In MDX, prose rules also leave out component props such as \`title\`, and JavaScript in imports, exports, and expressions. The report lists JavaScript as unread when it holds JSX with text or is only a string.

Suite: `unslop`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `info`. Required analysis: `prose`. Locality: `document`.

## `omnicaliber/email-address-policy`

An email address matches the \`denylist\`, or an \`allowlist\` is set and the address doesn't match it.

A personal, retired, or mistyped address sends readers to the wrong place, or to nobody.

Replace the address with one that the policy allows, or add it to the \`allowlist\`.

Limitations:

- An address that matches both lists is reported. The \`denylist\` always wins.
- \`acme.com\` doesn't match subdomains, and \`\*.acme.com\` doesn't match \`acme.com\`. List both to cover both.
- Addresses in code are skipped unless \`include_code\` is true.
- The rule doesn't check that a mailbox or domain exists.
- These aren't found: an address spelled out in words, such as \`name at example.com\`; one with characters outside ASCII, unless a link points to it; and one inside another URL.
- Addresses in hidden HTML, comments, link titles, and HTML attributes or component props other than \`href\` aren't checked. Neither are those in HTML elements such as \`title\`, \`textarea\`, \`iframe\`, and \`noscript\`.
- In Markdown and MDX, the rule checks only the frontmatter strings selected by \`structured.front_matter_fields\`. The default selection is empty.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `error`. Required analysis: `email-addresses`. Locality: `document`.

## `omnicaliber/email-address-valid`

An address header (From, Sender, To, Cc, Bcc, or Reply-To) contains a syntactically invalid mailbox.

Malformed addresses bounce or are silently dropped; catching the syntax before send avoids a failed delivery.

Correct the address syntax. This rule performs no DNS or mailbox-existence check.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `error`. Required analysis: `email`. Locality: `document`.

## `omnicaliber/email-body-required`

The message has no visible plain text, HTML prose, or image content.

An empty body reads as a mistake or a broken template to the recipient.

Add inline text, HTML prose, or an image to the body. This is a static content check, not a rendered-visibility guarantee.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `error`. Required analysis: `email`. Locality: `document`.

## `omnicaliber/email-broken-cid`

A cid: link names an identifier that is empty, malformed, or absent from the message's Content-ID inventory.

A broken content-ID reference shows the recipient a missing inline image.

Reference an existing Content-ID, or embed the part the link names.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `error`. Required analysis: `email`. Locality: `document`.

## `omnicaliber/email-img-alt`

An HTML image has no alt attribute.

Alt text is what screen-reader users and clients that block images see in place of the image.

Add an alt attribute; use empty alt for a purely decorative image.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `warning`. Required analysis: `email`. Locality: `document`.

## `omnicaliber/email-placeholder-link`

An HTML anchor's href trims to empty or to exactly '#'.

A placeholder link does nothing when clicked, a sign an unfinished draft was sent.

Point the anchor at a real destination, or remove it.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `error`. Required analysis: `email`. Locality: `document`.

## `omnicaliber/email-plain-text-alternative`

An HTML body has no plain-text alternative within the same multipart/alternative part.

Clients that will not render HTML fall back to plain text; without it they show the recipient nothing.

Add a nonempty text/plain alternative alongside the HTML body in a shared multipart/alternative part.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `warning`. Required analysis: `email`. Locality: `document`.

## `omnicaliber/email-recipient-required`

No valid mailbox appears in the To, Cc, or Bcc headers.

A message whose header carries no recipient has nowhere to go unless the SMTP envelope supplies one.

Add at least one valid recipient, or disable this rule when recipients come only from the envelope.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `error`. Required analysis: `email`. Locality: `document`.

## `omnicaliber/email-sender-required`

The message has no From header, or the From value is whitespace only.

A message with no sender is ambiguous to recipients and likely to be filtered or rejected.

Add a From header. Address syntax is checked separately by omnicaliber/email-address-valid.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `error`. Required analysis: `email`. Locality: `document`.

## `omnicaliber/email-subject-required`

The message has no Subject header, or the subject is whitespace only.

A blank subject hurts deliverability and gives recipients nothing to scan, so the message is easy to ignore.

Add a nonblank Subject header.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `error`. Required analysis: `email`. Locality: `document`.

## `omnicaliber/email-unique-headers`

A header that should appear once (such as Subject, From, or Date) is repeated.

Duplicate singleton headers are ambiguous and are resolved inconsistently across mail clients.

Keep a single instance of each singleton header.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `error`. Required analysis: `email`. Locality: `document`.

## `omnicaliber/email-unresolved-template`

A template placeholder (curly-brace or merge token) remains in a header, body text, or link attribute.

An unrendered placeholder means a personalization step was skipped, so recipients see raw tokens.

Render or remove the placeholders before sending; use a profile without this rule for template previews.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `error`. Required analysis: `email`. Locality: `document`.

## `omnicaliber/fact-check`

Extracts verifiable claims, withholds any that reference internal information, and reports a verdict (supported, contradicted, insufficient, or ambiguous) for each remaining claim, checked against the model's training data (Jev) or live web evidence with citations (Parallel).

A document can state confident facts that are wrong or unverifiable; checking them catches errors a style or schema rule never could, while the local egress gate keeps internal content off the external verifier.

Correct or remove a contradicted claim, or cite a source. Raise salience_floor to check fewer, higher-value claims; a withheld claim was judged internal and never sent.

Limitations:

- Use \`fact_check.salience_context\` to tell the selection model which decisions readers make. For example, developers planning an upgrade need to know which defaults changed. The verifier receives only the claim.
- In Markdown, prose rules don't check Markdown code, HTML attributes such as \`alt\`, or hidden and code elements in HTML blocks. An indented admonition body after a blank line is code in CommonMark, so it isn't checked either, but the report lists it as unread. In MDX, prose rules also leave out component props such as \`title\`, and JavaScript in imports, exports, and expressions. The report lists JavaScript as unread when it holds JSX with text or is only a string.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `info`. Required analysis: `prose`. Locality: `document`.

## `omnicaliber/fact-check-with-approved-sources`

Reports claims that contradict approved documents and flags disagreements among the references.

A proposal can promise a service that its contract limits to a different plan or time of day.

Compare the cited passages, check the scope and correct the promise or the approved policy.

Limitations:

- Select Markdown or plain text files and name each reference relative to the checkout root. Only selected sentences are checked. An unresolved comparison is not a contradiction.
- Use \`salience_context\` to describe what matters to readers. Only the selection model receives this context. The linter ranks passages in approved documents locally, without a model request.
- Requires a budget for OpenRouter decisions and GPT-4.1 Mini. Use \`--plan\` to estimate selection before sending content. Executed JSON reports include approved text.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `error`. Required analysis: `linked-source`. Locality: `project`.

## `omnicaliber/front-matter-schema`

A Markdown document's YAML frontmatter does not satisfy the configured JSON Schema.

Frontmatter drives downstream tooling; schema drift produces silent breakage far from the file.

Correct the frontmatter to satisfy the schema, or update the schema.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `error`. Required analysis: `markdown-metadata`. Locality: `document`.

## `omnicaliber/front-matter-truncated-value`

YAML treats the end of an unquoted frontmatter value as a comment.

A description can lose instructions even when the shortened text passes schema validation.

Quote the entire value to keep the text, or move an intentional comment to its own line.

Limitations:

- Also reports intentional comments after short values.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

On by default. Default severity: `warning`. Required analysis: `markdown-metadata`. Locality: `document`.

## `omnicaliber/heading-increment`

A heading increases by more than one level from the previous heading in its scope.

Skipped levels obscure the hierarchy of a document.

Review the outline and adjust heading levels manually. The first level is unrestricted.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `warning`. Required analysis: `headings`. Locality: `document`.

## `omnicaliber/html-description-length`

The meta description is longer than the configured max_chars.

An overlong description is truncated in search snippets and share cards.

Shorten the description below the configured limit.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `warning`. Required analysis: `html`. Locality: `document`.

## `omnicaliber/html-description-required`

The page has no meta description, or its content is empty.

The meta description is the summary many search engines and share cards display.

Add a meta description with nonblank content.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `warning`. Required analysis: `html`. Locality: `document`.

## `omnicaliber/html-description-single`

The page has more than one meta description element.

Multiple descriptions are ambiguous about which one applies.

Keep a single description meta element.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `warning`. Required analysis: `html`. Locality: `document`.

## `omnicaliber/html-img-alt`

An HTML image has no alt attribute. Empty alt passes.

Alt text is the accessible and fallback representation of an image.

Add an alt attribute; use empty alt for a decorative image.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `warning`. Required analysis: `html`. Locality: `document`.

## `omnicaliber/html-placeholder-link`

An HTML anchor's href trims to empty or to exactly '#'.

A placeholder link does nothing when clicked, a sign of unfinished markup.

Point the anchor at a real destination, or remove it.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `warning`. Required analysis: `html`. Locality: `document`.

## `omnicaliber/html-title-length`

The title is longer than the configured max_chars.

An overlong title is truncated in tabs and search snippets, hiding its end.

Shorten the title below the configured limit.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `warning`. Required analysis: `html`. Locality: `document`.

## `omnicaliber/html-title-required`

The HTML head has no title, or the title text is whitespace only.

The title is the page's primary label in browser tabs, bookmarks, and search results.

Add a nonblank title element as a direct child of the head.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `warning`. Required analysis: `html`. Locality: `document`.

## `omnicaliber/html-title-single`

The HTML head contains more than one title element.

Multiple titles are ambiguous and are handled inconsistently by browsers and crawlers.

Keep a single title element.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `warning`. Required analysis: `html`. Locality: `document`.

## `omnicaliber/image-alt-decision-model`

A nonempty image alternative contradicts the displayed image or its page function.

Presence checks cannot detect an alternative that describes an unrelated image. Captured pixels and local page context supply the required evidence.

Review the captured image and its purpose, then correct the alternative. Uncertain comparisons require human review; no automatic rewrite is supplied.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `error`. Required analysis: `image-alt`. Locality: `project`.

## `omnicaliber/image-pie-chart-decision-model`

A decision model warns when the PNG primarily shows a pie or doughnut chart.

Readers can compare values more precisely when bars share a baseline.

Consider a bar chart for precise comparisons. A pie chart can suit a simple part-to-whole comparison.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `warning`. Required analysis: `image-pixels`. Locality: `document`.

## `omnicaliber/image-visual-decision-model`

A decision model reviews PNG pixels for overlapping text, clipped text, or malformed anatomy.

These are visible defects in generated or captured images that OCR and markup checks cannot see.

Regenerate or edit the image to remove the flagged defect. This is an experimental review threshold.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `warning`. Required analysis: `image-pixels`. Locality: `document`.

## `omnicaliber/json-schema`

A structured document (JSON, JSONL, or YAML) does not satisfy the configured JSON Schema.

Schema validation catches malformed or out-of-contract data before it reaches a consumer.

Correct the data to satisfy the schema, or update the schema.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `error`. Required analysis: `structured`. Locality: `document`.

## `omnicaliber/link-text-matches-destination`

Check that identifiers in local Markdown link text agree with the destination path.

After renumbering, a citation can name one decision and open another even when both exist.

Correct the identifier in the link text or point the link to the file for that identifier.

Limitations:

- Set patterns to named pairs of label and destination regular expressions. Each needs an id capture. Every captured label ID must match the ID in the resolved project path, including case and leading zeros.
- Requires project inputs. Enable omnicaliber/references-exist to check missing files, fragments and ambiguous symbolic definitions. This rule checks file identity independently of fragments.
- External links, images and raw HTML are outside the check. Matching IDs cannot detect reuse of a historical number.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `error`. Required analysis: `markdown-structure`. Locality: `project`.

## `omnicaliber/max-lines`

A text file has more lines than the configured max. Every line counts, including blank lines, comments, and frontmatter.

A long file is hard to read and review. An agent also loads a whole instruction or skill file into its context, which leaves less room for the task.

Remove what readers don't need, or split the file. Raise max if the length is intended.

Limitations:

- Counts lines, not words or tokens, so a file with a few very long lines passes.
- Reads only text files, and skips PDF, DOCX, images, audio, and website captures.
- A baseline that accepts the finding doesn't limit later growth. To limit a file that is already too long, give its path a higher max.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `warning`. Required analysis: `source-text`. Locality: `document`.

## `omnicaliber/member-names`

A public Rust member or a Boolean JSON Schema property has a name that obscures its role.

Readers can tell what a method does from its verb. An affirmative flag avoids double negatives such as \`case_insensitive: false\`.

Use \`save_report\` for an action, \`reports\` for a collection and \`case_sensitive\` for the flag. Invert values and defaults when reversing polarity.

Limitations:

- Checks explicit \`pub\` struct fields and inherent methods with a receiver in Rust. Accessors and predicates may describe data or state.
- In JSON Schema files, checks only properties explicitly typed as Boolean. It does not follow references.
- The decision model sees names with field types, method signatures and Rustdoc summaries, or Boolean descriptions and defaults. Review suggestions before renaming an API.

Suite: `engineering`. Maturity: `preview`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `info`. Required analysis: `linked-source`. Locality: `document`.

## `omnicaliber/name-sets`

A name in one file is missing from the selected section or declaration in another.

A registry and its documentation can drift even when they list names in different orders.

Update either list or allow a deliberate extra on the side where it occurs.

Limitations:

- Check any member to compare both sets. A path such as \`specs/\*.md\` combines all matching files in that directory. Each ASCII digit range before the star requires one leading digit. Findings cite the file where the name occurs. Set \`options.max_files\` from 1 to 64 (default 32) to bound each group and the distinct peers across comparisons for one checked file.
- Use \`equal\`, \`subset\` or \`superset\` from left to right. Names match exactly by default. Set \`case_sensitive\` to false on a comparison to ignore ASCII case in every component, including exceptions. For mixed case rules, supply one Boolean per capture in order. Give a comparison an \`id\` to select it in a policy case. On each side, \`allow_extra\` accepts strings, arrays of captures or objects with \`name\` and \`reason\`.
- An exact path with a pattern and no section can read plain UTF-8 text, including .env.example or an extensionless inventory. Name either file explicitly to start the comparison when discovery skips it.
- Compare all regex captures in order per match, optionally under a unique Markdown heading. Use \`items_at\` or \`keys_at\` with a JSON Pointer in YAML or JSON. Use \`keys\` for a named JavaScript, TypeScript or TSX object or Python dictionary. Later writes through a simple alias can make the registry ambiguous. Unresolved keys prevent claims of absence on that side.

Suite: `engineering`. Maturity: `preview`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `error`. Required analysis: `linked-source`. Locality: `project`.

## `omnicaliber/no-em-dash`

An em dash appears in prose. Numeric ranges such as '10-20' are exempt.

The em dash is a common AI-writing tell and a house-style choice many teams ban; the rule name alone does not convey that intent.

Replace the em dash with a hyphen, comma, parentheses, or a reworded sentence.

Limitations:

- In Markdown, prose rules don't check Markdown code, HTML attributes such as \`alt\`, or hidden and code elements in HTML blocks. An indented admonition body after a blank line is code in CommonMark, so it isn't checked either, but the report lists it as unread. In MDX, prose rules also leave out component props such as \`title\`, and JavaScript in imports, exports, and expressions. The report lists JavaScript as unread when it holds JSX with text or is only a string.

Suite: `unslop`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `warning`. Required analysis: `prose`. Locality: `occurrence`.

## `omnicaliber/numeric-bound`

A selected numeric lower bound exceeds its upper bound, or equals an exclusive upper bound.

Individually valid numbers can form an invalid interval; exact comparison avoids rounding boundary values.

Correct the selected bounds. Enable numeric_strings explicitly for CSV or other numeric text.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `error`. Required analysis: `structured`. Locality: `document`.

## `omnicaliber/pdf-covered-text`

An opaque rectangle fully covers earlier text glyphs, the shape of a visual-only redaction.

A box drawn over text hides it on screen but leaves the original characters in the file, leaking the data the redaction was meant to remove.

Apply a true content redaction that deletes the underlying glyphs instead of overlaying a shape.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `error`. Required analysis: `pdf`. Locality: `document`.

## `omnicaliber/pdf-no-embedded-files`

The PDF carries an embedded file stream or a file-attachment annotation.

Embedded files travel with the document and can carry stale or unexpected payloads a published PDF should not ship.

Remove the embedded attachments, or disable this rule where attachments are intended.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `warning`. Required analysis: `pdf`. Locality: `document`.

## `omnicaliber/pdf-title-required`

The document Info metadata has no nonblank title.

The title labels the document for accessibility tools, window tabs, and search results; a missing one degrades all three.

Set a nonblank title in the document Info metadata. An XMP-only title does not satisfy this rule.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `info`. Required analysis: `pdf`. Locality: `document`.

## `omnicaliber/pdf-unapplied-redaction`

A redaction annotation is still marked on a page rather than applied.

Marking a region for redaction does not remove anything; the sensitive content stays in the file until the redaction is applied.

Apply (burn in) every redaction before publishing so the marked content is actually removed.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `error`. Required analysis: `pdf`. Locality: `document`.

## `omnicaliber/preferred-terms`

Prose contains a configured disallowed term.

Explicit terminology mappings keep project wording consistent.

Use the configured preferred wording. Exact source replacements require unsafe-fixes.

Limitations:

- In Markdown, prose rules don't check Markdown code, HTML attributes such as \`alt\`, or hidden and code elements in HTML blocks. An indented admonition body after a blank line is code in CommonMark, so it isn't checked either, but the report lists it as unread. In MDX, prose rules also leave out component props such as \`title\`, and JavaScript in imports, exports, and expressions. The report lists JavaScript as unread when it holds JSX with text or is only a string.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `warning`. Required analysis: `prose`. Locality: `document`.

## `omnicaliber/prose-placeholder`

An unresolved placeholder token (a {{mustache}}, \*|merge|\*, or %percent% tag) remains in prose.

A placeholder left in finished prose means a personalization or templating step was skipped, so the reader sees a raw token. Gating it on the email genre (ADR 0026) keeps it off documents where braces are legitimate syntax.

Render or remove the placeholder, or target this rule only at the conceptual types where templating applies.

Limitations:

- In Markdown, prose rules don't check Markdown code, HTML attributes such as \`alt\`, or hidden and code elements in HTML blocks. An indented admonition body after a blank line is code in CommonMark, so it isn't checked either, but the report lists it as unread. In MDX, prose rules also leave out component props such as \`title\`, and JavaScript in imports, exports, and expressions. The report lists JavaScript as unread when it holds JSX with text or is only a string.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `warning`. Required analysis: `prose`. Locality: `document`.

## `omnicaliber/references-exist`

A local link or configured reference names a file or identifier that the project inventory does not contain, or that several of its files define, or a link's fragment names nothing in its file.

A reference to a missing or renamed file or record sends readers nowhere. An identifier that several files define leaves readers to guess which one was meant. A link to a renamed heading opens the file at the top.

Point the reference at a file or identifier that exists, or create the target. For an ambiguous identifier, rename one of the definitions so each identifier names one file. For a fragment, use the anchor of an existing heading.

Limitations:

- The rule needs project inputs that contain the checked document: the configuration's project key or --project. Without them it reports an execution failure rather than passing. Editor (LSP) diagnostics skip it, like other rules that need an asynchronous host service.
- References are what the Markdown parser and configured reference types find in Markdown documents and in code comment bodies: inline, reference-style, and image links, and text or inline code that a reference type matches. A reference type that sets code_blocks also matches each line of a code block. In MDX, JavaScript comments in expressions and in import and export blocks are read too, but comments in component props are not. Links written as raw HTML, and references in other formats, are not extracted.
- Remote URLs are outside the check; omnicaliber/url-reachability covers them.
- With site_routes, an extensionless link under a configured URL prefix needs a unique source file among the configured pages and directory indexes. Otherwise a link to a directory passes when the inventory has a file or symlink in it. A directory that is empty is missing, and so is one that holds only ignored files when the project sets gitignore to true. An image that names a directory is a finding. GitHub shows a page for a directory, but a published site might not serve that URL.
- Link fragments are checked only where the project inputs enable them. heading_anchors checks headings and explicit anchors in .md and .markdown files, in GitHub's style. line_links checks line fragments such as #L10 in files that GitHub shows as source. Other fragments are execution failures.
- Links follow symlinks to files and directories inside the project root. A link through a symlink that is broken or leaves the root is an execution failure. GitHub doesn't follow directory symlinks, so a link through one passes here and returns 404 there.
- File paths in inline code and code blocks are checked only with a reference type that sets paths_from. Its pattern decides which code is a path, and whether to leave out a suffix such as :42. For these paths, the rule never checks that a line or an anchor in the file exists. A path in a link label is not checked, because the link destination names the file.
- A project that the inventory does not declare, or declares incomplete, cannot prove that a target is missing, so such references are execution failures.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `error`. Required analysis: `markdown-structure`. Locality: `project`.

## `omnicaliber/repeated-sentence`

A sentence of at least eight words repeats an earlier sentence verbatim.

Verbatim repetition is usually an editing or generation artifact that wastes the reader's time.

Remove or reword the duplicate sentence.

Limitations:

- In Markdown, prose rules don't check Markdown code, HTML attributes such as \`alt\`, or hidden and code elements in HTML blocks. An indented admonition body after a blank line is code in CommonMark, so it isn't checked either, but the report lists it as unread. In MDX, prose rules also leave out component props such as \`title\`, and JavaScript in imports, exports, and expressions. The report lists JavaScript as unread when it holds JSX with text or is only a string.

Suite: `unslop`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `warning`. Required analysis: `prose`. Locality: `document`.

## `omnicaliber/required-sections`

A required section is missing or lacks required content.

A title and valid metadata can hide missing sections in a specification.

Check the heading spelling, case and level. Add content when require_body is enabled.

Limitations:

- Allows extra and repeated sections in any order. Heading checks ignore Markdown containers. Only Markdown and MDX support require_body. Subsection content counts.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `warning`. Required analysis: `headings`. Locality: `document`.

## `omnicaliber/stale-adr-reference`

A link or symbolic reference names a record that another record wholly supersedes.

A reference to a superseded decision sends readers to a choice the project no longer follows.

Link the current record that the finding names. Records and their replacement field are declared in the project inputs' supersession section and assigned a type by deterministic facet signals.

Limitations:

- Only whole supersession counts. A record is superseded only when its declared replacement field names another record, so a reference to a record that another replaced in part, as stated in prose, passes.
- Records are the Markdown files that deterministic facet signals (front-matter type, path, or filename) assign the declared type. Model classification is never consulted, so a record those signals miss is not checked.
- The rule needs project inputs that declare supersession and contain the checked document: the configuration's project key or --project. Without them it reports an execution failure rather than passing. Editor (LSP) diagnostics skip it, like other rules that need an asynchronous host service.
- A replacement field that does not name exactly one record of the type is an execution failure for every reference that reaches that record, and goes unreported while nothing references it. A reference that could name several targets, one of them a record, is also an execution failure. A supersession cycle or fork is reported as a malformed chain.
- A superseding record usually links the record it replaces, and an index lists every record. Those links are reported like any other, so a project that keeps them disables the rule for those files; this repository disables it for docs/decisions/.
- References are what the Markdown parser and configured reference types find: inline, reference-style, and image links, and symbolic references. In MDX, references in JavaScript comments are not checked. Links written as raw HTML are not checked, a link's fragment does not change which record it names, and a document's links to itself are never stale.

Suite: `engineering`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `error`. Required analysis: `markdown-structure`. Locality: `project`.

## `omnicaliber/suppression-reason`

An omnicaliber-disable directive gives no reason.

A suppression is a decision not to follow a policy. The reason lets a reviewer judge that decision, and lets a later reader see when it no longer applies.

Fix the finding and remove the directive, or write the reason after a colon: omnicaliber-disable-line omnicaliber/no-em-dash: quoted from the source.

Limitations:

- Checks that a reason is present, not that it is a good one.
- Doesn't check directives in email bodies or in the fields of structured records. A file that has one fails this rule.
- Doesn't check rules that the configuration disables or findings that a baseline accepts. Explain those in a configuration comment or in the pull request.
- No directive hides this finding. To exempt files, use a path override.

Suite: `core`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

On by default. Default severity: `error`. Required analysis: `source-text`. Locality: `document`.

## `omnicaliber/svg-aspect-ratio`

A preserveAspectRatio value is invalid, or a same-element viewBox it requires is missing.

A malformed aspect-ratio setting distorts or mis-fits the drawing in its viewport.

Use a valid preserveAspectRatio value and supply the viewBox it requires.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `error`. Required analysis: `svg`. Locality: `document`.

## `omnicaliber/svg-pie-chart-decision-model`

A decision model warns when the rendered SVG primarily shows a pie or doughnut chart.

Readers can compare values more precisely when bars share a baseline.

Consider a bar chart for precise comparisons. A pie chart can suit a simple part-to-whole comparison.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `warning`. Required analysis: `svg-pixels`. Locality: `document`.

## `omnicaliber/svg-unique-ids`

An id attribute repeats a value used earlier in the document.

Duplicate ids break the references, styling, and scripting that assume a unique target.

Make every id unique within the document.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `error`. Required analysis: `svg`. Locality: `document`.

## `omnicaliber/svg-viewbox`

The SVG has no root viewBox, or a viewBox is not four finite numbers with positive width and height.

Without a valid viewBox an SVG does not scale predictably across sizes and viewers.

Add a valid root viewBox with positive width and height.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `warning`. Required analysis: `svg`. Locality: `document`.

## `omnicaliber/svg-visual-decision-model`

A decision model reviews the rendered SVG and reports overlapping or clipped text.

Overlapping or cut-off labels are legibility defects that markup-only checks cannot see.

Adjust layout, sizing, or the viewport so text is neither overlapped nor clipped. This is an experimental review threshold.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `warning`. Required analysis: `svg-pixels`. Locality: `document`.

## `omnicaliber/sync`

A constant marked with an \`omnicaliber-sync: path#name\` comment differs from the declaration that the comment links, a block between \`omnicaliber-sync-begin\` and \`omnicaliber-sync-end\` changed without its target, or the link is broken.

Values duplicated across files and languages drift apart when one side changes and the other is forgotten.

Change one side so both values match, update the block's target alongside the block, or point the directive at the right declaration or label. When one generator can produce both files, generate them instead of linking them.

Limitations:

- The directive must be a comment directly above a declaration, with no blank line between. A target starting with \`/\` is relative to the checkout root; any other path is relative to the file. Without \`#name\`, the target name is the declaration's own name.
- Values compare by type and meaning: \`10_000_000\`, \`1e7\`, and \`10000000.0\` are equal, \`'a'\` equals \`"a"\`, and \`1000\` differs from \`"1000"\`. TypeScript can refer to an earlier, unique scalar \`const\` in the same file. Unsupported expressions give \`not-literal\`.
- Compare TypeScript arrays with Python lists or tuples of scalar literals in order. Write \`omnicaliber-sync: unordered settings.py#CHANNELS\` to ignore order and keep duplicate counts. For TypeScript \`new Set\` with an array literal or a Python set literal, ignore order and count each distinct set member once. Select static entries with \`.url -> settings.py#SERVER.url\`. A spread or dynamic key can prevent comparison.
- A block is the lines between \`omnicaliber-sync-begin: path#label\` and \`omnicaliber-sync-end\`. Its target is the whole file, or the lines between \`omnicaliber-label: label\` and \`omnicaliber-label-end\` in that file. Without a base revision, only the target's existence is checked.
- With \`omnicaliber check --base \<ref>\`, a block whose lines changed since the merge-base of HEAD and \`\<ref>\` is reported when its target region didn't change. Directive-only edits and blocks or labels added since the base don't fire. A block that can't be paired with the base, such as one in a file that may have moved from a deleted file, leaves co-change incomplete. Without \`--base\`, co-change is recorded as not run.
- Only files with a first-party provider are read: Rust, JavaScript, TypeScript, TSX, Python, JSON, YAML, TOML, Markdown, and MDX. Markdown holds blocks and labels in HTML comments but no declarations. MDX holds directives in \`{/\* \*/}\` comments and in import and export blocks, and its exported constants are declarations. Comments in component props are not read. Directives in other files are not read. A target with another extension is an execution failure, even when a worker adapter supports it.
- A link is checked only from the file that holds the directive. Annotate both sides to report the mismatch in both files.
- Each checked file may link at most 32 other files inside the checkout, each at most 4 MiB. The browser playground resolves targets among the files loaded with the checked file.
- \`unused-suppression\` reports a stale suppression of this rule in an HTML comment in Markdown or a \`{/\* \*/}\` comment in MDX. It never reports one on a block, because co-change findings depend on the base revision. Other comments aren't judged. Editing a target un-accepts baselined findings that cite it.

Suite: `engineering`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `error`. Required analysis: `linked-source`. Locality: `project`.

## `omnicaliber/sync-consistency`

A decision model judges that a block between \`omnicaliber-sync-begin\` and \`omnicaliber-sync-end\` disagrees with the target region it links.

Linked blocks with no single literal to compare, such as an enum and the documentation that lists its values, drift when one side is updated alone.

Update whichever side is out of date so both regions agree.

Limitations:

- Opt-in and model-backed. It judges the current block and target region, so it needs no base revision. \`omnicaliber/sync\` checks that the target exists and, with \`--base\`, that both sides changed together.
- A finding needs a violation score of at least 0.9 and an evidence sufficiency of at least 0.9. A violation score above 0.1 but below 0.9, or insufficient evidence, leaves the check incomplete for that block, as the \`consistent-with-code\` comment rule does.
- A block whose target can't be found, an unpaired or malformed block comment, or a region larger than 8 KiB isn't judged; the check is incomplete for it. Region text is untrusted evidence and never instructions.

Suite: `engineering`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `warning`. Required analysis: `linked-source`. Locality: `project`.

## `omnicaliber/todo-date`

A TODO, FIXME, or HACK comment tagged with a date, such as \`TODO(2027-03-01)\`, is due: the date is today or earlier. A date-shaped tag that isn't a calendar date is also reported.

A dated TODO records a deadline, such as the end of a deprecation window, that passes silently unless something checks it.

Do the TODO and delete the comment, or set a new date with the reason it moved.

Limitations:

- Dates are \`YYYY-MM-DD\` in the tag directly after the marker and compare with the current UTC date. Set \`today\` to pin the date for reproducible runs.
- The rule is opt-in and reports warnings, so a passing date doesn't fail unrelated checks unless a policy raises its severity.
- Only comments are read, as for \`omnicaliber/todo-issue\`.

Suite: `engineering`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `warning`. Required analysis: `linked-source`. Locality: `document`.

## `omnicaliber/todo-issue`

A TODO, FIXME, or HACK comment names a GitHub issue or pull request that was closed as completed, merged, closed as not planned, closed as a duplicate, or moved, or its reference is malformed.

A TODO that waits on an upstream fix is forgotten once the fix lands. A blocker closed as not planned means the TODO needs a new plan, not more waiting.

Do the TODO and delete the comment, rethink it when its blocker won't be fixed, or point it at the issue that replaced its blocker.

Limitations:

- A reference is \`TODO(owner/repo#123)\`, or a \`https://github.com/owner/repo/issues/123\` or \`.../pull/123\` URL anywhere in the TODO's text. Same-repository references such as \`TODO(#N)\` are not checked.
- Only comments are read: code comments in Rust, JavaScript, TypeScript, TSX, and Python, \`#\` comments in YAML and TOML, HTML comments in Markdown, and, in MDX, the comments in expressions and in import and export blocks. In MDX, comments in component props aren't read. A marker must be uppercase and start its comment line. Standalone comment lines directly below a TODO continue it.
- A closed issue isn't a shipped release; the rule reports that the blocker closed, not that a fix is available to you.
- Lookups go to the GitHub REST API, authenticated with \`GITHUB_TOKEN\` when it is set, and are cached for 24 hours. A lookup GitHub doesn't answer, including a 404 for an issue that is deleted or private to the token, leaves that TODO not checked and the run incomplete. The browser playground looks issues up without credentials.

Suite: `engineering`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `warning`. Required analysis: `linked-source`. Locality: `document`.

## `omnicaliber/todo-world-claim`

A TODO, FIXME, or HACK comment waits on a public condition, such as \`TODO: drop this polyfill once Safari supports the Popover API\`, and web evidence says the condition now holds. Insufficient or ambiguous evidence is reported too, as an unknown condition.

A TODO that waits on the outside world stays in place long after the release, deprecation, or support change it waited for, because nothing tells the reader the condition changed.

Do the TODO and delete the comment. When the evidence is insufficient or ambiguous, reword the condition so it names a specific, checkable event.

Limitations:

- The condition is the clause after \`once\`, \`as soon as\`, or \`until\`, else after \`when\`, \`after\`, or \`if\`, else the whole TODO. Every other TODO costs one gate request on its first run. TODOs with an issue reference or a date tag item belong to \`omnicaliber/todo-issue\` and \`omnicaliber/todo-date\`.
- The local egress gate decides whether a condition is public and checkable; a condition about internal work is never sent to the web verifier. The gate model's background knowledge never settles a condition.
- Verification needs a web-grounded verifier. Without one, such as in the browser, cleared conditions are not checked. A verdict is reused for \`recheck_days\` days, then requested again.
- Only comments are read, as for \`omnicaliber/todo-issue\`.

Suite: `engineering`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `info`. Required analysis: `linked-source`. Locality: `document`.

## `omnicaliber/ubiquitous-language-decision-model`

A decision model judges prose against a configured glossary and flags misused project terminology.

Inconsistent terminology confuses readers and erodes the shared vocabulary a project's docs depend on.

Use the glossary's preferred term, or update the glossary if the usage is intended.

Limitations:

- A candidate filter can miss unexpected synonyms. A context limit can hide distant definitions.
- The model scores the decoded sentence. A separate source excerpt can include code the model never saw. The highlight marks its first source fragment. The model does not identify the exact word.
- In Markdown, prose rules don't check Markdown code, HTML attributes such as \`alt\`, or hidden and code elements in HTML blocks. An indented admonition body after a blank line is code in CommonMark, so it isn't checked either, but the report lists it as unread. In MDX, prose rules also leave out component props such as \`title\`, and JavaScript in imports, exports, and expressions. The report lists JavaScript as unread when it holds JSX with text or is only a string.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `warning`. Required analysis: `prose`. Locality: `document`.

## `omnicaliber/unique-values`

Find duplicate scalar keys across selected structured records.

Duplicate business keys can make joins and lookups ambiguous.

Correct duplicate values. Configure unique.key independently of structured.record_id; missing and null default to errors, with explicit skip available.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `error`. Required analysis: `structured`. Locality: `document`.

## `omnicaliber/unslop-decision-model`

A decision model judges selected sentences against the enabled unslop checks, flagging AI-writing patterns such as stacked nouns and hollow phrasing.

These patterns leave prose vague and padded; catching them tightens writing in ways a deterministic rule cannot judge.

Rewrite the flagged sentence. Each sub-check has its own stable ID to target.

Limitations:

- Substring filters can miss unlisted wording. Rates use all eligible words, including words in excluded sentences.
- In Markdown, prose rules don't check Markdown code, HTML attributes such as \`alt\`, or hidden and code elements in HTML blocks. An indented admonition body after a blank line is code in CommonMark, so it isn't checked either, but the report lists it as unread. In MDX, prose rules also leave out component props such as \`title\`, and JavaScript in imports, exports, and expressions. The report lists JavaScript as unread when it holds JSX with text or is only a string.

Suite: `unslop`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `info`. Required analysis: `prose`. Locality: `document`.

## `omnicaliber/unused-suppression`

An omnicaliber-disable directive (or a rule it names) suppressed no finding on this run.

A suppression that protects nothing is drift: the finding it was written for is gone, so the directive only hides future ones and misleads the next reader.

Remove the dead directive, or the dead rule id from it; --fix deletes a wholly dead directive.

Suite: `core`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

On by default. Default severity: `error`. Required analysis: `prose`. Locality: `project`.

## `omnicaliber/url-reachability`

A URL in a Markdown link, autolink, or image destination returns a failing HTTP status (by default 404 or 410) when fetched.

Dead links decay a document's credibility and strand readers; checking them before publication catches rot and typos a text rule cannot. Bot-wall statuses like 403 and 429 are tolerated by default because the built-in fetcher cannot distinguish a wall from a genuine block.

Point the link at a live destination, or remove it. Widen failed_status_codes for stricter checking; suppress a link a backend cannot reach without authentication.

Suite: `standard`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `warning`. Required analysis: `markdown-structure`. Locality: `document`.

## `omnicaliber/valid-adr-replacement`

A record declares an invalid replacement or belongs to a supersession cycle.

A missing or circular replacement can leave readers without a current decision even when no document cites the old record.

Set the replacement field to the identifier of one other record of the declared type. Follow the chain to make sure it ends.

Limitations:

- Configure supersession in the project inputs. Only selected Markdown records with a replacement field are checked. Use a front-matter schema to require the field for a given status.
- Run a full check after deleting or renaming records. A focused check reads the project inventory but reports only declarations in selected files.
- Incomplete inventory or unavailable resolution causes an execution failure.

Suite: `engineering`. Maturity: `stable`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `error`. Required analysis: `markdown-structure`. Locality: `project`.

## `omnicaliber/version-pins`

OmniCaliber release pins in one group disagree.

An update to the hook can leave a Python rule on an older worker.

Choose one release for the installer and worker. Example configuration for a hook and a Python script:

```json
{"rules": {"omnicaliber/version-pins": {"enabled": true, "options": {"groups": [[".pre-commit-config.yaml", "rules.py"]]}}}}
```

For a locked script, add \`rules.py.lock\` to the same group. Run \`uv lock --script rules.py\` and then \`omnicaliber check rules.py.lock\`.

Limitations:

- By default, only the root \`.pre-commit-config.yaml\` participates. List each required file in \`groups\`. The rule checks all dependency groups in project TOML. A malformed requirement leaves the check incomplete even when the pins agree.
- The check reads exact declarations and resolved worker versions in configured uv.lock and .py.lock files. It cannot establish installed versions or runtime compatibility.
- For commit pins, supply verified full hashes in \`revisions\`. Unknown revisions and ranges leave the check incomplete.

Suite: `engineering`. Maturity: `preview`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `error`. Required analysis: `linked-source`. Locality: `project`.

## `omnicaliber/workflow-pins`

A workflow action input differs from the project runtime pin.

One job can run an older runtime even when every other job agrees.

Set each selected input to the project version. To check Bun against .tool-versions, use

```json
{"rules":{"omnicaliber/workflow-pins":{"enabled":true,"options":{"pins":[{"action":"oven-sh/setup-bun","input":"bun-version","file":".tool-versions","tool":"bun"}]}}}}
```

Run \`omnicaliber check .github/workflows\` to check the workflows against the pin.

Limitations:

- Use one to three decimal components without leading zeros. Quote two-part YAML versions such as '3.10' because a number can lose the final zero.
- The rule does not interpret CalVer or full SemVer syntax. Zero-padded dates (26.04), dashed dates (2026-04), prereleases, build metadata and v prefixes leave the check incomplete.
- Only node-version for actions/setup-node and python-version for actions/setup-python allow narrower versions. For example, 24.12.0 satisfies 24. Other inputs require identical numeric declarations.
- The rule checks declarations. It cannot resolve expressions, ranges or moving aliases such as latest, or verify which release a runner installs.
- Select node-version-file or python-version-file to require the configured path and forbid literal overrides. File inputs need a single-version file without a tool selector. The rule checks both inputs when present.
- Each matching YAML step needs its input. Each action must appear across the selected YAML files unless you set require_match to false.

Suite: `engineering`. Maturity: `preview`. Maintainer: OmniCaliber. Attribution: OmniCaliber.

Default severity: `error`. Required analysis: `linked-source`. Locality: `project`.
