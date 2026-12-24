import docxFile from '../../examples/embedded-images/pie-chart.docx?url&no-inline';
import chart from '../../examples/embedded-images/pie-chart.png?no-inline';
import suite from '../../examples/file-sets/rules.cases.json?raw';
import publicationPolicy from '../../examples/pdf/publication.json?raw';
import pdfFile from '../../examples/pdf/release-draft.pdf?url&no-inline';
import scannedPolicy from '../../examples/pdf/scanned.json?raw';
import scannedFile from '../../examples/pdf/scanned.pdf?url&no-inline';
import comparisonPolicy from '../../examples/plugins/compare-docx-pdf-policy.json?raw';
import bounds from '../../examples/structured/bounds.jsonl?raw';
import boundsFile from '../../examples/structured/bounds.jsonl?url&no-inline';
import boundsPolicy from '../../examples/structured-bounds.json?raw';
import worldTodos from '../../examples/todo-conditions/compat-notes.md?raw';

export const documentation = '../';
// Keep on one line: export rewrites the URL, and the formatter must accept
// both spellings.
export const githubUrl = 'https://github.com/omnicaliber/omnicaliber';
export const repository = `${githubUrl}/blob/main/`;

const instructions =
  'Use `skill:release` to tag the build.\nRun `skill:deploy` to publish it.';
const links =
  '[Install](/guide/install/#setup)\n[Upgrade](/guide/upgrade/)\n[Old heading](/guide/install/#start)';
const local = { name: 'local', root: '.', revision: 'working-tree' };

function referenceCommand(
  input: string,
  source: string,
  setup: string,
  inventory: object,
) {
  return `(
  set -e
  dir=$(mktemp -d)
  cd "$dir"
  ${setup}
  cat > ${input} <<'MARKDOWN'
${source}
MARKDOWN
  cat > project.json <<'JSON'
${JSON.stringify(inventory, null, 2)}
JSON
  echo '{"rules":{"omnicaliber/references-exist":{}}}' > omnicaliber.json
  omnicaliber check --project project.json ${input}
)`;
}

export const walkthroughs = {
  instructions: {
    label: 'Agent instructions',
    formats: 'AGENTS.md · SKILL.md',
    title: 'Catch a renamed skill in agent instructions.',
    description:
      'The team renamed deploy to release. A custom reference type matches each skill name in AGENTS.md to a skill directory.',
    example: 'AGENTS.md',
    source: instructions,
    observation:
      'Only skill:deploy is missing. Change it to skill:release and rerun the command.',
    evidence: [
      'The reference type and missing name',
      'The location of the stale instruction',
    ],
    requirement:
      'Run this example in a shell with omnicaliber on PATH. This creates a temporary project with one skill.',
    command: referenceCommand(
      'AGENTS.md',
      instructions,
      'mkdir -p .agents/skills/release\n  touch .agents/skills/release/SKILL.md',
      {
        projects: [local],
        reference_types: [
          {
            name: 'skill',
            references: 'skill:(?P<id>[a-z-]+)',
            definitions: '^[.]agents/skills/(?P<id>[a-z-]+)/SKILL[.]md$',
          },
        ],
      },
    ),
    path: 'docs/requirements/references.md',
  },
  links: {
    label: 'Documentation links',
    formats: 'Markdown · Published site routes',
    title: 'Check published links before you deploy.',
    description:
      'Map /guide/ to the docs directory so the CLI can check pages and headings in the checkout.',
    example: 'README.md',
    source: links,
    observation:
      'The first link resolves to the Setup heading in docs/install.md. The upgrade page is missing and the install page has no Start heading.',
    evidence: [
      'The original link location',
      'Separate findings for the missing page and heading',
    ],
    requirement:
      'Run this example in a shell with omnicaliber on PATH. This creates a temporary site with one page.',
    command: referenceCommand(
      'README.md',
      links,
      "mkdir docs\n  echo '# Setup' > docs/install.md",
      {
        projects: [
          {
            ...local,
            heading_anchors: 'gfm',
            site_routes: [{ prefix: '/guide/', source: 'docs' }],
          },
        ],
      },
    ),
    path: 'docs/requirements/references.md#published-site-routes',
  },
  suites: {
    label: 'Plugin tests',
    formats: 'JSON · YAML · Python',
    title: 'Test a custom rule across two workflows.',
    description:
      'One test suite checks action versions and feature flags. Each case selects its rule and supplies its own files.',
    example: 'The second case in rules.cases.json',
    source: JSON.stringify(
      (JSON.parse(suite) as { cases: unknown[] }).cases[1],
      null,
      2,
    ),
    observation:
      'The suite passes because the rule flags checkout@v4 in b.yml. Change the expected path to workflows/a.yml and rerun to see the mismatch.',
    evidence: [
      'The rule selected for each case',
      'The expected file and matching text',
    ],
    requirement:
      'Run from the repository root with Python 3.10 or later and the CLI on PATH.',
    command:
      'cd examples/file-sets && omnicaliber plugin test-suite rules.cases.json',
    path: 'examples/file-sets/rules.cases.json',
  },
  text: {
    label: 'Code and docs',
    formats: 'Rust · TypeScript · Python · Config · Markdown',
    title: 'Update both sides of a linked block.',
    description:
      'An omnicaliber-sync-begin block names the region that must change with it. Given a base revision, the check reports a block that changed while its target region did not.',
    example: 'An event list documented in Markdown',
    source:
      'server/events.py\n  # omnicaliber-sync-begin: /docs/events.md#event-list\n  EVENTS = ["created", "deleted", "archived"]\n  # omnicaliber-sync-end\n\ndocs/events.md\n  <!-- omnicaliber-label: event-list -->\n  - `created`\n  - `deleted`\n  <!-- omnicaliber-label-end -->\n\nRecorded output on a branch that added `archived`:\n\nserver/events.py:1:3: error: omnicaliber/sync: this block changed\n  since base `main` (27c73ad73f0d), but `docs/events.md#event-list` didn\'t',
    observation:
      'The block changed since the merge-base of HEAD and main, and the labeled list did not. Without --base, the check confirms that the target exists and records co-change as not run. Edits to the directive comments alone and blocks added since the base do not fire.',
    evidence: [
      'Block lines and the cited target region',
      'Base commit and each base file read',
      'Incomplete results for blocks Git cannot pair with the base',
    ],
    requirement:
      'Needs a Git checkout with the base revision fetched, so the browser does not run it. The browser examples run the existence and value checks.',
    command: 'omnicaliber check --base main server/events.py',
    path: 'docs/requirements/rules.md',
  },
  records: {
    label: 'Structured data',
    formats: 'JSON · JSONL · YAML · CSV',
    title: 'Check the fields. Keep the record.',
    description:
      'Apply schemas, exact numeric bounds, date intervals, and uniqueness checks to records. Run prose rules on selected text fields.',
    example: 'Two intervals, one invalid record',
    download: boundsFile,
    downloadLabel: 'Download sample JSONL',
    source: bounds,
    policy: boundsPolicy,
    observation:
      'The second record reverses both bounds. Its numbers differ by one beyond JavaScript’s safe integer range; the native check preserves their decimal values.',
    evidence: [
      'Record identity and field pointer',
      'Original source range, including JSON escapes',
      'Valid findings alongside invalid-field errors',
    ],
    requirement:
      'Local deterministic checks. No model or API key required. Python workers also expose strict date conversion; custom Rust rules can check records and collections.',
    command:
      'cargo run -p omnicaliber-cli -- check --config examples/structured-bounds.json examples/structured/bounds.jsonl',
    path: 'examples/structured/README.md',
  },
  documents: {
    label: 'Documents',
    formats: 'PDF · DOCX · HTML · Email',
    title: 'Review the document behind the text.',
    description:
      'Check publishing requirements in PDFs, extract DOCX prose, inspect HTML, and check email headers and MIME content. Each format keeps its own evidence.',
    example: 'A PDF prepared for publication',
    download: pdfFile,
    downloadLabel: 'Download sample PDF',
    source:
      'examples/pdf/release-draft.pdf\n\nThe repository fixture contains draft publishing defects.\nThe policy below selects the checks to apply.',
    policy: publicationPolicy,
    observation:
      'The release-draft example checks placeholders, repeated prose, and preferred terms. The same policy also detects retained text beneath a dark rectangle and unapplied redactions. Text extraction and rendered-page review are separate operations with their own coverage.',
    evidence: [
      'PDF page or document-level evidence',
      'DOCX part and node locations for extracted prose',
      'Extraction omissions retained in the result',
    ],
    requirement:
      'Runs in the native host. PDF text and page rendering use Poppler; DOCX prose needs a configured extractor. Model-based page review requires a provider and budget.',
    command:
      'cargo run -p omnicaliber-cli -- check --no-env-file --config examples/pdf/publication.json examples/pdf/release-draft.pdf',
    path: 'examples/pdf/README.md',
  },
  scans: {
    label: 'Scanned documents',
    formats: 'PDF page → image → text',
    title: 'Chain extractions to reach the words in a scan.',
    description:
      'A scanned page has no text to check. Render the page as an image, read the image with OCR, and run prose rules on the result. Each rule lists the extraction steps it uses.',
    example: 'A typed page and a scanned page',
    download: scannedFile,
    downloadLabel: 'Download sample PDF',
    source:
      'examples/pdf/scanned.pdf\n\nSelected fields from the JSON findings:\n\npage 1: Use "use" instead of "utilize".\n  derivations: ["pdf-rendered-pages", "image-ocr"]\npage 2: Use "use" instead of "utilize".\n  derivations: ["pdf-rendered-pages", "image-ocr"]\npage 2: This sentence repeats an earlier sentence. Review whether the repetition is needed.\n  derivations: ["pdf-rendered-pages", "image-ocr"]',
    policy: scannedPolicy,
    observation:
      'The CLI policy reads every page with OCR. The browser example uses OCR only on pages without native text, so its page 1 finding comes from pdf-text. Adding pdf-text to the policy also checks native text, and reports page 2 as incomplete on that route.',
    evidence: [
      'Extraction steps, in order, on each finding',
      'Page number and OCR word boxes on the rendered page',
      'OCR confidence for each word',
    ],
    requirement:
      'Runs locally with Poppler and Tesseract on PATH. No model or API key required.',
    command:
      'cargo run -p omnicaliber-cli -- check --no-env-file --config examples/pdf/scanned.json --output-format json examples/pdf/scanned.pdf',
    path: 'examples/pdf/README.md',
  },
  images: {
    label: 'Images & charts',
    formats: 'PNG · JPEG OCR · SVG · Embedded images',
    title: 'Inspect words and pixels separately.',
    description:
      'Use OCR for prose and visual checks for overlapping labels, clipped text, and anatomy defects. A separate rule flags pie and doughnut charts. Inspect images embedded in PDF and DOCX too.',
    example: 'An embedded pie chart',
    download: docxFile,
    downloadLabel: 'Download sample DOCX',
    image: chart,
    source: 'examples/embedded-images/pie-chart.png',
    observation:
      'This repository fixture demonstrates the pie-chart warning. Visual review reports a whole-image location and a model probability; it does not claim an exact defect box.',
    evidence: [
      'OCR word rectangles and extraction confidence',
      'Whole-image evidence for visual judgments',
      'Containing PDF page or DOCX image occurrence',
    ],
    requirement:
      'OCR uses a local Tesseract installation by default. Visual review sends PNG pixels to the configured provider. The command below plans the checks without making model calls.',
    command:
      'cargo run -p omnicaliber-cli -- check --config examples/conceptual-type-facet.json --rule omnicaliber/image-pie-chart-decision-model --plan --budget examples/budget.json5 examples/embedded-images/pie-chart.docx',
    path: 'examples/embedded-images/README.md',
  },
  audio: {
    label: 'Audio',
    formats: 'Metadata · Transcripts · Time intervals',
    title: 'Follow a finding back to the recording.',
    description:
      'Check audio metadata and transcript language. A transcript finding retains its time interval so a reviewer can locate the source in the recording.',
    example: 'Prose rules over a transcript',
    source:
      'audio.json configures two things:\n\nTranscript extractor\n  Run ./my-transcriber, your own command.\n\nPreferred terms\n  Find “you guys” and suggest “everyone”.',
    policy: `{
  "rules": {
    "omnicaliber/preferred-terms": {
      "options": {
        "terms": {
          "you guys": "everyone"
        }
      }
    }
  },
  "extractors": {
    "audio-transcript": {
      "backend": "command",
      "command": "./my-transcriber",
      "language": "en"
    }
  }
}\n`,
    observation:
      'The transcript is one extraction step, audio-transcript, and prose rules run on its text. If the command does not declare that it covered the whole recording, the run is incomplete and still reports its findings.',
    evidence: [
      'Original audio snapshot',
      'Transcript segment and time interval',
      'Explicit errors when a requested extraction fails',
    ],
    requirement:
      'Requires a transcript command that prints the documented JSON; none is bundled. Your command may use a hosted transcription service. Metadata checks use the Rust API and ffprobe; see examples/audio-lint.rs.',
    command:
      'cargo run -p omnicaliber-cli -- check --config audio.json /path/to/recording.wav',
    path: 'docs/requirements/audio.md',
  },
  relationships: {
    label: 'Across artifacts',
    formats: 'Comparisons · Dependencies · Coverage',
    title: 'Check a promise against its source.',
    description:
      'Compare a support article with approved terms, even when one is DOCX and the other is PDF. Custom rules request named inputs and attach evidence from both artifacts.',
    example: 'A refund promise and approved terms',
    source:
      'Illustrative comparison\n\nSupport article: “Refunds are available for 30 days.”\nApproved terms: “Refunds are available for 14 days.”',
    policy: comparisonPolicy,
    observation:
      'The worker reports a clear contradiction as a finding and leaves an ambiguous answer undetermined. If the reference is missing, the comparison is incomplete. A finding supported by available text can survive an unrelated extraction omission.',
    evidence: [
      'Primary and related captured passages',
      'Tracked dependencies, including clean results',
      'Target outcomes that preserve uncertainty',
    ],
    requirement:
      'Runs a Python worker rule. Extraction needs Xberg for DOCX and Poppler for PDF, and the comparison needs OPENROUTER_API_KEY. Set the paths in the configuration for your files. Native Rust rules can compare files too.',
    command:
      'omnicaliber check --config examples/plugins/compare-docx-pdf-policy.json --budget examples/budget.json5 /path/to/statement.docx',
    path: 'examples/plugins/compare-prose.md',
  },
  todos: {
    label: 'TODOs',
    formats: 'Code comments · Markdown HTML comments',
    title: 'Find the TODOs the world has caught up with.',
    description:
      'A TODO can wait on a release, a deprecation, or browser support. The local gate decides which conditions are public, checkable claims; a web-grounded verifier checks those and reports the ones that now hold.',
    example: 'Compatibility notes waiting on Safari, Bun, and a migration',
    source: `examples/todo-conditions/compat-notes.md\n\n${worldTodos}\nRecorded output, 2026-12-10, Parallel Decisions verifier (first cited source of ten each):\n\ncompat-notes.md:3:6: info: omnicaliber/todo-world-claim: This TODO waits on\n  "Safari supports the Popover API", and web evidence says that now holds\n  (10 source(s), verified on or after 2026-12-10); it's ready to do. (confidence 0.79)\n  cited source https://developer.mozilla.org/en-US/docs/Web/API/Popover_API\ncompat-notes.md:7:6: info: omnicaliber/todo-world-claim: This TODO waits on\n  "Bun ships HTTP/3", and web evidence says that now holds\n  (10 source(s), verified on or after 2026-12-10); it's ready to do. (confidence 0.74)\n  cited source https://bun.com/docs/runtime/http/server\n\nThe billing migration was withheld by the gate and never sent.`,
    observation:
      'The local gate withheld the internal billing migration, so it was never sent to the web. The gate model is never asked whether a condition already holds, because its training data is stale by design. A condition that does not hold yet reports nothing; unsettled evidence is reported as insufficient or ambiguous.',
    evidence: [
      'Web citations for each verdict',
      'The recheck window each verdict was requested for',
      'Not-checked errors when verification fails, finds no sources, or exceeds the budget',
    ],
    requirement:
      'Needs OPENROUTER_API_KEY for the local gate and PARALLEL_API_KEY for the web-grounded verifier. A verdict is reused for seven days by default. The browser example runs the gate only and lists verification as not run.',
    command:
      'omnicaliber check --config examples/todo-conditions/policy.json examples/todo-conditions/compat-notes.md',
    path: 'docs/requirements/todo-conditions.md',
  },
};
export type WalkthroughId = keyof typeof walkthroughs;
