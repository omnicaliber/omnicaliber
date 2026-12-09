import docxFile from '../../examples/embedded-images/pie-chart.docx?url&no-inline';
import chart from '../../examples/embedded-images/pie-chart.png?no-inline';
import publicationPolicy from '../../examples/pdf/publication.json?raw';
import pdfFile from '../../examples/pdf/release-draft.pdf?url&no-inline';
import comparisonPolicy from '../../examples/plugins/compare-docx-pdf-policy.json?raw';
import bounds from '../../examples/structured/bounds.jsonl?raw';
import boundsFile from '../../examples/structured/bounds.jsonl?url&no-inline';
import boundsPolicy from '../../examples/structured-bounds.json?raw';

export const documentation = './docs/';
// Keep on one line: export rewrites the URL, and the formatter must accept
// both spellings.
export const githubUrl = 'https://github.com/omnicaliber/omnicaliber';
export const repository = `${githubUrl}/blob/main/`;

export const walkthroughs = {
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
      'cargo run -p omnicaliber-cli -- --config examples/structured-bounds.json examples/structured/bounds.jsonl',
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
      'cargo run --bin omnicaliber -- --no-env-file --config examples/pdf/publication.json examples/pdf/release-draft.pdf',
    path: 'examples/pdf/README.md',
  },
  images: {
    label: 'Images & charts',
    formats: 'PNG · JPEG OCR · SVG · Embedded images',
    title: 'Inspect words and pixels separately.',
    description:
      'Use OCR for prose checks and visual judgments for overlapping labels, clipped text, anatomy defects, and pie charts. Inspect images embedded in PDF and DOCX too.',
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
      'cargo run -p omnicaliber-cli -- --config examples/conceptual-type-facet.json --rule omnicaliber/image-visual-jev --plan --budget examples/budget.json5 examples/embedded-images/pie-chart.docx',
    path: 'examples/embedded-images/README.md',
  },
  audio: {
    label: 'Audio',
    formats: 'Metadata · Transcripts · Time intervals',
    title: 'Follow a finding back to the recording.',
    description:
      'Check audio metadata and transcript language. A transcript finding retains its time interval so a reviewer can locate the source in the recording.',
    example: 'Metadata and inclusive language',
    source:
      'examples/audio-lint.rs\n\nMetadata policy\n  Require a container title.\n  Accept 44100 or 48000 Hz sample rates.\n\nTranscript policy\n  Find “you guys” and suggest “everyone”.',
    observation:
      'The Rust example checks metadata locally and applies a custom prose rule when a transcript provider is supplied. Transcript text and audio locations remain distinct.',
    evidence: [
      'Original audio snapshot',
      'Transcript segment and time interval',
      'Explicit errors when a requested extraction fails',
    ],
    requirement:
      'Requires ffprobe and your own audio file. Transcript checks additionally require a transcript command. A configured command may use a hosted transcription service.',
    command: 'cargo run --example audio-lint -- /path/to/recording.wav',
    path: 'examples/audio-lint.rs',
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
      'The native comparison example demonstrates this contradiction. If the reference is missing, the comparison is incomplete. A finding supported by available text can survive an unrelated extraction omission.',
    evidence: [
      'Primary and related captured passages',
      'Tracked dependencies, including clean results',
      'Target outcomes that preserve uncertainty',
    ],
    requirement:
      'Available through native Rust rules and process workers. Bounded relationship inventories support coverage checks; worker watch mode reruns checks when dependencies change. Comparisons need configured extraction and model services.',
    command: 'cargo test --test native_prose',
    path: 'examples/native/README.md',
  },
};
export type WalkthroughId = keyof typeof walkthroughs;
