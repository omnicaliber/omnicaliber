---
visibility: public
---

# Email snapshots and validation

## Input and decoding

`artifacts::email::Document::parse` shall accept a UTF-8 string containing a
rendered `.eml` message. The adapter shall parse MIME with mailparse, retain the
original source, and expose decoded top-level headers and a preorder inventory
of MIME parts. Header names and media types shall be case-insensitive. Header
order and duplicates shall remain available to rules.

Header values shall unfold continuations and decode RFC 2047 encoded words.
Inline `text/plain` and `text/html` bodies shall decode base64 or
quoted-printable transfer encoding and the declared charset. The adapter shall
also accept absent, 7bit, 8bit and binary transfer encodings for text parts.
Unknown transfer encodings on analyzed text parts shall fail explicitly.
Bare quoted addr-specs shall be validated and bracketed for address-list
parsing, including members of lists and groups. Original header evidence shall
remain unchanged. For parsed address lists, valid mailbox count
shall remain independent of whole-list validity: a bad mailbox shall not hide
valid recipients.

Charset fallback and malformed quoted-printable recovery follow mailparse;
this is not a strict MIME conformance validator.

A multipart container shall have a nonempty boundary, parsed subparts and a
closing boundary line. Missing or incomplete boundaries shall be input errors.
Parser, base64-decoding and HTML-mapping errors shall be input errors, not a
clean lint result. MIME nesting follows mailparse's recursion limit.

Text with attachment disposition, a filename disposition parameter or a name
content-type parameter shall not participate in body/prose checks. That
exclusion shall propagate to descendants. Content-IDs shall remain available
for attachments. `message/rfc822` contents shall not be recursively linted as
part of the outer message. Non-text attachments shall not be decoded.

The Rust CLI shall infer email from `.eml`, ignoring extension case, and accept
`--format email` for explicit selection and stdin. Raw non-UTF-8 message files
shall fail under the existing text-input contract. ASCII MIME containing encoded
legacy-charset bodies is supported; arbitrary binary `.eml` input is not.

## Source evidence and prose

The adapter shall implement `TextSource` with original UTF-8 bytes and the shared
one-based line and byte-column conventions. Missing fields shall anchor at byte
zero. Literal fields shall retain exact match spans; unfolded or decoded fields
shall use the original field envelope when a byte-for-byte mapping is unavailable.
Encoded MIME bodies shall use their complete original body envelope. Findings
shall identify the header or MIME path when needed to distinguish parts.
These spans supply evidence, not safe automatic edits.

The shared prose view shall include subjects and all inline text alternatives,
separated at field boundaries. HTML body prose shall use the existing HTML
adapter's eligibility rules. Literal MIME HTML shall preserve that adapter's
entity and inline-markup mappings; encoded MIME HTML shall fall back to the
body envelope. Plain-text bodies shall include literal code and quoted history.
No heuristic reply-history stripping shall occur.

`omnicaliber/no-em-dash`, `omnicaliber/em-dash-frequency` and `omnicaliber/repeated-sentence` shall run through the
shared synchronous prose runner. Word counts include each eligible alternative.
Email comment text shall not supply inline suppression directives, because
encoded MIME lines need not correspond to decoded HTML lines. Configuration,
path overrides and baselines shall remain available.

## Core rules

All email rules shall be opt-in, accept no options, deduplicate repeated
selection, and sort findings by original source offset then rule ID.
To list the rules in the [example profile](../../examples/email.json), run
`jq -r '.rules | keys[]' examples/email.json` from the repository root.
The rules evaluate final rendered messages. For template source and previews
awaiting personalization, use a profile without the unresolved-template rule.

| Rule                                       | Contract                                                                                                                                                                                                                                                                                                                                                                 |
| ------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `omnicaliber/email-subject-required`       | Report an absent Subject and each whitespace-only decoded Subject.                                                                                                                                                                                                                                                                                                       |
| `omnicaliber/email-sender-required`        | Report an absent From and each whitespace-only decoded From. Address syntax is a separate rule.                                                                                                                                                                                                                                                                          |
| `omnicaliber/email-recipient-required`     | Require at least one valid mailbox in To, Cc or Bcc. Empty groups do not supply a recipient. Disable for workflows that provide recipients only through the SMTP envelope.                                                                                                                                                                                               |
| `omnicaliber/email-address-valid`          | Parse From, Sender, To, Cc, Bcc and Reply-To lists with mailparse and validate each mailbox with email_address. From and Reply-To must contain mailboxes; Sender must contain exactly one. Empty recipient lists are allowed by this rule. No DNS, mailbox existence or delivery checks occur.                                                                           |
| `omnicaliber/email-unique-headers`         | Report each additional top-level Subject, From, Sender, Reply-To, To, Cc, Bcc, Date, Message-ID, MIME-Version, Content-Type or Content-Transfer-Encoding. Repeated trace and unlisted headers are allowed.                                                                                                                                                               |
| `omnicaliber/email-body-required`          | Require non-whitespace inline plain text, eligible HTML prose, or an HTML image without an inherited hidden attribute. Attachments, comments, script content and hidden prose alone do not satisfy the rule. This is a static content check, not a rendered visibility guarantee.                                                                                        |
| `omnicaliber/email-plain-text-alternative` | For each inline HTML body, require a nonempty inline text/plain body within a shared multipart/alternative ancestor. Plain text elsewhere in multipart/mixed does not suffice. Content equivalence is not checked.                                                                                                                                                       |
| `omnicaliber/email-unresolved-template`    | Report double/triple curly-brace tokens with nonempty content and no nested braces/newlines, and Mailchimp-style tokens whose names start with an ASCII letter and continue with letters, digits, underscores, colons, periods or hyphens. Inspect Subject and address headers, inline plain text, decoded HTML body descendant text, and alt/title/href/src attributes. |
| `omnicaliber/email-broken-cid`             | Report src/href destinations with a case-insensitive cid: scheme whose percent-decoded identifier is empty, malformed or absent from the message-wide Content-ID inventory. Identifier matching is case-sensitive. No HTTP requests occur.                                                                                                                               |
| `omnicaliber/email-placeholder-link`       | Report HTML anchors whose decoded href trims to empty or exactly #. Missing href and nonempty fragments pass.                                                                                                                                                                                                                                                            |
| `omnicaliber/email-img-alt`                | Report HTML images without alt, allowing empty alt for decoration.                                                                                                                                                                                                                                                                                                       |

HTML structural checks include hidden elements and code examples. The HTML
adapter excludes template contents from structural traversal. Unresolved-field
checks include hidden preheaders and quoted/literal body text; they cannot
infer whether a token is intentional. Body descendant text may have a coarse
source envelope when markup splits text. Plain-text alternatives retain
separate findings for repeated tokens. The matcher does not recognize every
ESP dialect, free-form bracket placeholders, or missing values rendered blank.

CID checks use a message-wide inventory, not multipart/related resource scopes.
They do not check CSS URLs, srcset, duplicate Content-IDs, attachment integrity,
or whether bytes match a declared image type. The plain-text alternative and
image-alt policies are profile choices, not universal delivery requirements.

## Hosts and evidence

Configuration, selection, path overrides, `--list-rules`, text reporting and
baselines shall recognize the email rule IDs. Other formats shall reject email
rules explicitly. Email shall reject HTML/SVG-specific rules, schemas, remote
judgments and reference checks. Existing Python and JavaScript document
constructors remain Markdown-only; this addition exposes the Rust adapter and
CLI path.

[Adapter](../../src/artifacts/email.rs),
[rule runner](../../src/execution/markup.rs),
[email tests](../../tests/email.rs), and
[CLI tests](../../omnicaliber-cli/tests/cli.rs) cover MIME decoding, required fields, mailbox
syntax, alternatives, attachments, HTML attributes, CID references, evidence,
configuration and baselines. See email research
for the broader survey and support QA research
for the separate conversation-review domain.

## Grounded evidence

Grounding shall identify the original UTF-8 message snapshot. Evidence overlapping
a decoded header, body, or HTML field shall retain its full source envelope and
coarse precision. Literal source fragments keep their original byte coordinates.
See [evidence provenance](evidence.md), the
[adapter](../../src/artifacts/email.rs), and
[provenance tests](../../tests/evidence.rs).
