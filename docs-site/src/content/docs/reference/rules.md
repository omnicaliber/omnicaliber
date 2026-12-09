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

Default severity: `warning`. Required analysis: `prose`.

## `omnicaliber/date-interval`

A selected YYYY-MM-DD interval starts after its end, or on an exclusive end date.

Calendar-valid dates can still describe a reversed or disallowed empty interval.

Correct the start and end dates or the inclusive boundary policy.

Default severity: `error`. Required analysis: `structured`.

## `omnicaliber/documentation`

Check scoped Markdown sentence and paragraph limits, punctuation, vocabulary spelling, and structure under Issue 9.

Declared deterministic checks cannot establish approved meanings or page purpose.

Correct the source or supply a narrowly justified exception. Review omitted checks before claiming conformance.

Default severity: `warning`. Required analysis: `markdown-structure`.

## `omnicaliber/documentation-jev`

Opt-in judgments of page purpose, required content, instruction voice, vocabulary usage, and uncertainty language.

Missing dictionaries, uncertain judgments, and provider failures remain incomplete checks.

Review retained source evidence and uncalibrated scores. Supply missing context or correct the prose.

Default severity: `warning`. Required analysis: `markdown-structure`.

## `omnicaliber/em-dash-frequency`

Em dashes exceed the configured rate per 1,000 prose words. One finding per document.

An occasional em dash may be fine while a high density signals machine-generated or over-punctuated prose.

Reduce em-dash usage below the configured rate, or raise the limit if the density is intended.

Default severity: `info`. Required analysis: `prose`.

## `omnicaliber/email-address-valid`

An address header (From, Sender, To, Cc, Bcc, or Reply-To) contains a syntactically invalid mailbox.

Malformed addresses bounce or are silently dropped; catching the syntax before send avoids a failed delivery.

Correct the address syntax. This rule performs no DNS or mailbox-existence check.

Default severity: `error`. Required analysis: `email`.

## `omnicaliber/email-body-required`

The message has no visible plain text, HTML prose, or image content.

An empty body reads as a mistake or a broken template to the recipient.

Add inline text, HTML prose, or an image to the body. This is a static content check, not a rendered-visibility guarantee.

Default severity: `error`. Required analysis: `email`.

## `omnicaliber/email-broken-cid`

A cid: link names an identifier that is empty, malformed, or absent from the message's Content-ID inventory.

A broken content-ID reference shows the recipient a missing inline image.

Reference an existing Content-ID, or embed the part the link names.

Default severity: `error`. Required analysis: `email`.

## `omnicaliber/email-img-alt`

An HTML image has no alt attribute.

Alt text is what screen-reader users and clients that block images see in place of the image.

Add an alt attribute; use empty alt for a purely decorative image.

Default severity: `warning`. Required analysis: `email`.

## `omnicaliber/email-placeholder-link`

An HTML anchor's href trims to empty or to exactly '#'.

A placeholder link does nothing when clicked, a sign an unfinished draft was sent.

Point the anchor at a real destination, or remove it.

Default severity: `error`. Required analysis: `email`.

## `omnicaliber/email-plain-text-alternative`

An HTML body has no plain-text alternative within the same multipart/alternative part.

Clients that will not render HTML fall back to plain text; without it they show the recipient nothing.

Add a nonempty text/plain alternative alongside the HTML body in a shared multipart/alternative part.

Default severity: `warning`. Required analysis: `email`.

## `omnicaliber/email-recipient-required`

No valid mailbox appears in the To, Cc, or Bcc headers.

A message whose header carries no recipient has nowhere to go unless the SMTP envelope supplies one.

Add at least one valid recipient, or disable this rule when recipients come only from the envelope.

Default severity: `error`. Required analysis: `email`.

## `omnicaliber/email-sender-required`

The message has no From header, or the From value is whitespace only.

A message with no sender is ambiguous to recipients and likely to be filtered or rejected.

Add a From header. Address syntax is checked separately by omnicaliber/email-address-valid.

Default severity: `error`. Required analysis: `email`.

## `omnicaliber/email-subject-required`

The message has no Subject header, or the subject is whitespace only.

A blank subject hurts deliverability and gives recipients nothing to scan, so the message is easy to ignore.

Add a nonblank Subject header.

Default severity: `error`. Required analysis: `email`.

## `omnicaliber/email-unique-headers`

A header that should appear once (such as Subject, From, or Date) is repeated.

Duplicate singleton headers are ambiguous and are resolved inconsistently across mail clients.

Keep a single instance of each singleton header.

Default severity: `error`. Required analysis: `email`.

## `omnicaliber/email-unresolved-template`

A template placeholder (curly-brace or merge token) remains in a header, body text, or link attribute.

An unrendered placeholder means a personalization step was skipped, so recipients see raw tokens.

Render or remove the placeholders before sending; use a profile without this rule for template previews.

Default severity: `error`. Required analysis: `email`.

## `omnicaliber/fact-check`

Extracts verifiable claims, withholds any that reference internal information, and reports a verdict (supported, contradicted, insufficient, or ambiguous) for each remaining claim, checked against the model's training data (Jev) or live web evidence with citations (Parallel).

A document can state confident facts that are wrong or unverifiable; checking them catches errors a style or schema rule never could, while the local egress gate keeps internal content off the external verifier.

Correct or remove a contradicted claim, or cite a source. Raise salience_floor to check fewer, higher-value claims; a withheld claim was judged internal and never sent.

Default severity: `info`. Required analysis: `prose`.

## `omnicaliber/front-matter-schema`

A Markdown document's YAML frontmatter does not satisfy the configured JSON Schema.

Frontmatter drives downstream tooling; schema drift produces silent breakage far from the file.

Correct the frontmatter to satisfy the schema, or update the schema.

Default severity: `error`. Required analysis: `markdown-metadata`.

## `omnicaliber/heading-increment`

A heading increases by more than one level from the previous heading in its scope.

Skipped levels obscure the hierarchy of a document.

Review the outline and adjust heading levels manually. The first level is unrestricted.

Default severity: `warning`. Required analysis: `headings`.

## `omnicaliber/html-description-length`

The meta description is longer than the configured max_chars.

An overlong description is truncated in search snippets and share cards.

Shorten the description below the configured limit.

Default severity: `warning`. Required analysis: `html`.

## `omnicaliber/html-description-required`

The page has no meta description, or its content is empty.

The meta description is the summary many search engines and share cards display.

Add a meta description with nonblank content.

Default severity: `warning`. Required analysis: `html`.

## `omnicaliber/html-description-single`

The page has more than one meta description element.

Multiple descriptions are ambiguous about which one applies.

Keep a single description meta element.

Default severity: `warning`. Required analysis: `html`.

## `omnicaliber/html-img-alt`

An HTML image has no alt attribute. Empty alt passes.

Alt text is the accessible and fallback representation of an image.

Add an alt attribute; use empty alt for a decorative image.

Default severity: `warning`. Required analysis: `html`.

## `omnicaliber/html-placeholder-link`

An HTML anchor's href trims to empty or to exactly '#'.

A placeholder link does nothing when clicked, a sign of unfinished markup.

Point the anchor at a real destination, or remove it.

Default severity: `warning`. Required analysis: `html`.

## `omnicaliber/html-title-length`

The title is longer than the configured max_chars.

An overlong title is truncated in tabs and search snippets, hiding its end.

Shorten the title below the configured limit.

Default severity: `warning`. Required analysis: `html`.

## `omnicaliber/html-title-required`

The HTML head has no title, or the title text is whitespace only.

The title is the page's primary label in browser tabs, bookmarks, and search results.

Add a nonblank title element as a direct child of the head.

Default severity: `warning`. Required analysis: `html`.

## `omnicaliber/html-title-single`

The HTML head contains more than one title element.

Multiple titles are ambiguous and are handled inconsistently by browsers and crawlers.

Keep a single title element.

Default severity: `warning`. Required analysis: `html`.

## `omnicaliber/image-alt-jev`

A nonempty image alternative contradicts the displayed image or its page function.

Presence checks cannot detect an alternative that describes an unrelated image. Captured pixels and local page context supply the required evidence.

Review the captured image and its purpose, then correct the alternative. Uncertain comparisons require human review; no automatic rewrite is supplied.

Default severity: `error`. Required analysis: `image-alt`.

## `omnicaliber/image-visual-jev`

A decision model reviews PNG pixels for overlapping text, clipped text, or malformed anatomy.

These are visible defects in generated or captured images that OCR and markup checks cannot see.

Regenerate or edit the image to remove the flagged defect. This is an experimental review threshold.

Default severity: `warning`. Required analysis: `image-pixels`.

## `omnicaliber/json-schema`

A structured document (JSON, JSONL, or YAML) does not satisfy the configured JSON Schema.

Schema validation catches malformed or out-of-contract data before it reaches a consumer.

Correct the data to satisfy the schema, or update the schema.

Default severity: `error`. Required analysis: `structured`.

## `omnicaliber/no-em-dash`

An em dash appears in prose. Numeric ranges such as '10-20' are exempt.

The em dash is a common AI-writing tell and a house-style choice many teams ban; the rule name alone does not convey that intent.

Replace the em dash with a hyphen, comma, parentheses, or a reworded sentence.

Default severity: `warning`. Required analysis: `prose`.

## `omnicaliber/numeric-bound`

A selected numeric lower bound exceeds its upper bound, or equals an exclusive upper bound.

Individually valid numbers can form an invalid interval; exact comparison avoids rounding boundary values.

Correct the selected bounds. Enable numeric_strings explicitly for CSV or other numeric text.

Default severity: `error`. Required analysis: `structured`.

## `omnicaliber/pdf-covered-text`

An opaque rectangle fully covers earlier text glyphs, the shape of a visual-only redaction.

A box drawn over text hides it on screen but leaves the original characters in the file, leaking the data the redaction was meant to remove.

Apply a true content redaction that deletes the underlying glyphs instead of overlaying a shape.

Default severity: `error`. Required analysis: `pdf`.

## `omnicaliber/pdf-no-embedded-files`

The PDF carries an embedded file stream or a file-attachment annotation.

Embedded files travel with the document and can carry stale or unexpected payloads a published PDF should not ship.

Remove the embedded attachments, or disable this rule where attachments are intended.

Default severity: `warning`. Required analysis: `pdf`.

## `omnicaliber/pdf-title-required`

The document Info metadata has no nonblank title.

The title labels the document for accessibility tools, window tabs, and search results; a missing one degrades all three.

Set a nonblank title in the document Info metadata. An XMP-only title does not satisfy this rule.

Default severity: `info`. Required analysis: `pdf`.

## `omnicaliber/pdf-unapplied-redaction`

A redaction annotation is still marked on a page rather than applied.

Marking a region for redaction does not remove anything; the sensitive content stays in the file until the redaction is applied.

Apply (burn in) every redaction before publishing so the marked content is actually removed.

Default severity: `error`. Required analysis: `pdf`.

## `omnicaliber/preferred-terms`

Prose contains a configured disallowed term.

Explicit terminology mappings keep project wording consistent.

Use the configured preferred wording. Exact source replacements require unsafe-fixes.

Default severity: `warning`. Required analysis: `prose`.

## `omnicaliber/prose-placeholder`

An unresolved placeholder token (a {{mustache}}, \*|merge|\*, or %percent% tag) remains in prose.

A placeholder left in finished prose means a personalization or templating step was skipped, so the reader sees a raw token. Gating it on the email genre (ADR 0026) keeps it off documents where braces are legitimate syntax.

Render or remove the placeholder, or target this rule only at the conceptual types where templating applies.

Default severity: `warning`. Required analysis: `prose`.

## `omnicaliber/repeated-sentence`

A sentence of at least eight words repeats an earlier sentence verbatim.

Verbatim repetition is usually an editing or generation artifact that wastes the reader's time.

Remove or reword the duplicate sentence.

Default severity: `warning`. Required analysis: `prose`.

## `omnicaliber/svg-aspect-ratio`

A preserveAspectRatio value is invalid, or a same-element viewBox it requires is missing.

A malformed aspect-ratio setting distorts or mis-fits the drawing in its viewport.

Use a valid preserveAspectRatio value and supply the viewBox it requires.

Default severity: `error`. Required analysis: `svg`.

## `omnicaliber/svg-unique-ids`

An id attribute repeats a value used earlier in the document.

Duplicate ids break the references, styling, and scripting that assume a unique target.

Make every id unique within the document.

Default severity: `error`. Required analysis: `svg`.

## `omnicaliber/svg-viewbox`

The SVG has no root viewBox, or a viewBox is not four finite numbers with positive width and height.

Without a valid viewBox an SVG does not scale predictably across sizes and viewers.

Add a valid root viewBox with positive width and height.

Default severity: `warning`. Required analysis: `svg`.

## `omnicaliber/svg-visual-jev`

A decision model reviews the rendered SVG and reports overlapping or clipped text.

Overlapping or cut-off labels are legibility defects that markup-only checks cannot see.

Adjust layout, sizing, or the viewport so text is neither overlapped nor clipped. This is an experimental review threshold.

Default severity: `warning`. Required analysis: `svg-pixels`.

## `omnicaliber/ubiquitous-language-jev`

A decision model judges prose against a configured glossary and flags misused project terminology.

Inconsistent terminology confuses readers and erodes the shared vocabulary a project's docs depend on.

Use the glossary's preferred term, or update the glossary if the usage is intended.

Default severity: `warning`. Required analysis: `prose`.

## `omnicaliber/unique-values`

Find duplicate scalar keys across selected structured records.

Duplicate business keys can make joins and lookups ambiguous.

Correct duplicate values. Configure unique.key independently of structured.record_id; missing and null default to errors, with explicit skip available.

Default severity: `error`. Required analysis: `structured`.

## `omnicaliber/unslop-jev`

A decision model judges each sentence against the unslop checks, flagging AI-writing patterns such as stacked nouns and hollow phrasing.

These patterns leave prose vague and padded; catching them tightens writing in ways a deterministic rule cannot judge.

Rewrite the flagged sentence. Each sub-check has its own stable ID to target.

Default severity: `info`. Required analysis: `prose`.

## `omnicaliber/unused-suppression`

An omnicaliber-disable directive (or a rule it names) suppressed no finding on this run.

A suppression that protects nothing is drift: the finding it was written for is gone, so the directive only hides future ones and misleads the next reader.

Remove the dead directive, or the dead rule id from it; --fix deletes a wholly dead directive.

Default severity: `error`. Required analysis: `prose`.

## `omnicaliber/url-reachability`

A URL in a Markdown link, autolink, or image destination returns a failing HTTP status (by default 404 or 410) when fetched.

Dead links decay a document's credibility and strand readers; checking them before publication catches rot and typos a text rule cannot. Bot-wall statuses like 403 and 429 are tolerated by default because the built-in fetcher cannot distinguish a wall from a genuine block.

Point the link at a live destination, or remove it. Widen failed_status_codes for stricter checking; suppress a link a backend cannot reach without authentication.

Default severity: `warning`. Required analysis: `markdown-structure`.
