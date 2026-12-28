import adrPolicy from '../../examples/docs/adr-sections/omnicaliber.json';
import titlePolicy from '../../examples/docs/frontmatter/omnicaliber.json';
import titleSuite from '../../examples/docs/frontmatter/suite.json';
import docxSample from '../../examples/docx/sample.docx?url&no-inline';
import chartSample from '../../examples/embedded-images/pie-chart.png?no-inline';
import namePolicy from '../../examples/name-sets/omnicaliber.json';
import quickstart from '../../examples/name-sets/quick.md?raw';
import ruleList from '../../examples/name-sets/README.md?raw';
import optionReference from '../../examples/name-sets/reference.md?raw';
import pythonRules from '../../examples/name-sets/rules.py?raw';
import typescriptRules from '../../examples/name-sets/rules.ts?raw';
import worldTodos from '../../examples/todo-conditions/compat-notes.md?raw';
import {
  acronymOptions,
  documentPolicyOptions,
  examples,
  initialSettings,
} from './config';
import { sampleImage } from './live/extract';
import { type WalkthroughId, walkthroughs } from './showcase';
import type { Settings, SourceFile } from './types';

export const experiments = [
  {
    id: 'views',
    label: 'Markdown, Rust and image · One wording rule',
    title: 'One rule, three views',
    hint: 'Run checks and switch files. Find “guarantees” in prose, a Rust comment and an image. Compare the highlights with the code the rule skips.',
  },
  {
    id: 'claims',
    label: 'Markdown · Inspect a claim before and after AI review',
    title: 'Inspect a claim',
    hint: 'Run checks, open Semantic overlay and inspect the claim’s properties. With an AI provider, you can see a model judgment. It has no web evidence.',
  },
  {
    id: 'scanned',
    label: 'Scanned PDF · Read pages, then check the text',
    title: 'Read a scanned PDF',
    hint: 'Run checks and compare the extraction steps under each finding. Select one from OCR to locate the words on the scanned page.',
  },
  {
    id: 'relationships',
    label: 'Two passages · Conflicting refund terms',
    title: 'Try a local model',
    hint: 'Run checks to compare two refund windows. Change 14 to 30 and run again. How do the model scores change?',
  },
  {
    id: 'markdown',
    label: examples.markdown.label,
    title: 'Trace a finding',
    hint: 'Run checks and select the finding. Why does the dash in inline code escape the count?',
  },
  {
    id: 'sync-code',
    label: 'Rust and TypeScript · Out-of-sync limit',
    title: 'Compare two files',
    hint: 'Run checks to compare upload limits. Change the TypeScript limit to 10_000_000 and run again.',
  },
];

export const samples = {
  ...Object.fromEntries(experiments.map(({ id, label }) => [id, label])),
  'brand-ad': 'Image · Brand wording and claim candidates',
  audio: 'Audio · Transcribe and check speech',
  chart: 'Image · Classify a chart',
  pdf: 'PDF · Check extracted text',
  docx: 'DOCX · Check extracted text',
  ocr: 'Image · Read and check text',
  records: 'JSONL · Invalid dates and numeric bounds',
  'document-policy': 'Markdown · Front matter, headings, addresses, and length',
  frontmatter: 'Markdown · Check the title, skip the note',
  'required-sections': 'Markdown · Misplaced and missing ADR sections',
  mdx: 'MDX · Prose inside components',
  references: 'Markdown · Broken page and stale heading',
  ...Object.fromEntries(
    Object.entries(examples)
      .filter(([id]) => id !== 'markdown')
      .map(([id, sample]) => [id, sample.label]),
  ),
  'sync-blocks': 'Two Markdown files · Event list out of date',
  'names-options': 'Two Markdown files · Quickstart options',
  'names-registry': 'TypeScript and Markdown · Supported rules',
  'names-code': 'TypeScript and Python · Registered names',
  'sync-config': 'YAML and JSON · Out-of-sync limit',
  'sync-python': 'Python and TOML · Out-of-sync timeout',
  'sync-lists': 'TypeScript and Python · List order and duplicates',
  'sync-nested': 'TypeScript and Python · Nested retry settings',
  code: 'Rust · Comment prose with source evidence',
  'todo-world': 'Markdown · TODOs waiting on the world',
  'todo-markdown': 'Markdown · TODOs waiting on upstream issues',
  'todo-code': 'TypeScript · TODOs waiting on upstream issues',
};
// Examples whose native reference differs from their file kind's.
export const exampleWalkthroughs: Partial<Record<string, WalkthroughId>> = {
  references: 'links',
  'todo-world': 'todos',
  scanned: 'scans',
};
// Stable public issues: open, closed as completed, and closed as not planned,
// plus a malformed reference and one past and one future date.
const todoExamples: Record<string, Omit<SourceFile, 'id'>> = {
  'todo-markdown': {
    name: 'docs/upgrade-notes.md',
    kind: 'text',
    source: `# Upgrade notes

Running this example looks up each referenced issue on GitHub from your browser, without credentials.

<!-- TODO(microsoft/TypeScript#202): replace the branded ID types with nominal types. -->
<!-- TODO(golang/go#43651): replace the interface{} helpers with generic functions. -->
<!-- FIXME https://github.com/golang/go/issues/71203: switch to the ? operator once Go adds it. -->
<!-- TODO(golang/go#): link the tracking issue. -->
<!-- TODO(2026-03-01): remove the v1 endpoint after the deprecation window. -->
<!-- TODO(2099-01-01): revisit the retention policy. -->
`,
  },
  'todo-code': {
    name: 'src/upgrade.ts',
    kind: 'text',
    source: `// Running this example looks up each referenced issue on GitHub from your
// browser, without credentials.

// TODO(microsoft/TypeScript#202): replace the branded ID types with nominal types.
export type UserId = string & { readonly brand: unique symbol };

// TODO(golang/go#43651): drop the codegen step once the Go service uses generics.
// FIXME https://github.com/golang/go/issues/71203: simplify the error mapping.
export const message = 'TODO(golang/go#43651) in a string is not a TODO';

// TODO(golang/go#): link the tracking issue.
// TODO(2026-03-01): remove the v1 endpoint after the deprecation window.
`,
  },
};
const nameSamples: Record<
  string,
  { index: number; sources: [string, string] }
> = {
  'names-registry': { index: 0, sources: [typescriptRules, ruleList] },
  'names-options': { index: 1, sources: [quickstart, optionReference] },
  'names-code': { index: 2, sources: [typescriptRules, pythonRules] },
};
const syncExamples: Record<string, Omit<SourceFile, 'id'>[]> = {
  'sync-code': [
    {
      name: 'server/src/limits.rs',
      kind: 'text',
      source: `// omnicaliber-sync: /web/src/limits.ts#MAX_UPLOAD_BYTES
pub const MAX_UPLOAD_BYTES: u64 = 10_000_000;
`,
    },
    {
      name: 'web/src/limits.ts',
      kind: 'text',
      source: `// omnicaliber-sync: /server/src/limits.rs#MAX_UPLOAD_BYTES
export const MAX_UPLOAD_BYTES = 20_000_000;
`,
    },
  ],
  // The second directive names a key the JSON file doesn't declare.
  'sync-config': [
    {
      name: 'limits.yaml',
      kind: 'records',
      format: 'yaml',
      source: `upload:
  # omnicaliber-sync: /limits.json#upload.max_bytes
  max_bytes: 10000000
  # omnicaliber-sync: /limits.json#upload.max_files
  max_files: 10
`,
    },
    {
      name: 'limits.json',
      kind: 'records',
      format: 'json',
      source: '{"upload": {"max_bytes": 20000000}}\n',
    },
  ],
  // Values compare by meaning, so `10_000_000` matches `1e7`; only the
  // timeout differs, and both of its directives report it.
  'sync-python': [
    {
      name: 'worker/settings.py',
      kind: 'text',
      source: `"""Worker settings. The deploy config must agree with these values."""

# omnicaliber-sync: /deploy/worker.toml#worker.max_body_bytes
MAX_BODY_BYTES = 10_000_000

# omnicaliber-sync: /deploy/worker.toml#worker.timeout_seconds
TIMEOUT_SECONDS = 30
`,
    },
    {
      name: 'deploy/worker.toml',
      kind: 'text',
      source: `[worker]
max_body_bytes = 1e7
# omnicaliber-sync: /worker/settings.py#TIMEOUT_SECONDS
timeout_seconds = 60
`,
    },
  ],
  'sync-lists': [
    {
      name: 'checkout.ts',
      kind: 'text',
      source: `// Steps must run in the same order on the client and server.
// omnicaliber-sync: /checkout.py#STEPS
export const steps = ["cart", "payment", "shipping"] as const;

// Coupons can appear in any order. Each copy counts.
// omnicaliber-sync: unordered /checkout.py#COUPONS
export const coupons = ["SAVE5", "SHIP", "SAVE5"] as const;
`,
    },
    {
      name: 'checkout.py',
      kind: 'text',
      source: `STEPS = ("cart", "shipping", "payment")
COUPONS = ["SHIP", "SAVE5"]
`,
    },
  ],
  'sync-nested': [
    {
      name: 'client.ts',
      kind: 'text',
      source: `// omnicaliber-sync: .retry.delayMs -> /settings.py#HTTP.retry.delay_ms
export const client = {
  retry: { delayMs: 250 },
  timeoutMs: 5000,
} as const;
`,
    },
    {
      name: 'settings.py',
      kind: 'text',
      source: `HTTP = {
    "retry": {"delay_ms": 500},
    "timeout_ms": 10000,
}
`,
    },
  ],
  // The block lists `archived`; the labeled list it links doesn't.
  'sync-blocks': [
    {
      name: 'docs/api/events.md',
      kind: 'text',
      source: `# Webhook events

<!-- omnicaliber-sync-begin: /docs/guide/events.md#event-list -->
| Event | Sent when |
| --- | --- |
| \`created\` | A record is created. |
| \`deleted\` | A record is deleted. |
| \`archived\` | A record is archived. |
<!-- omnicaliber-sync-end -->
`,
    },
    {
      name: 'docs/guide/events.md',
      kind: 'text',
      source: `# Handling events

Subscribe to these events:

<!-- omnicaliber-label: event-list -->
- \`created\`
- \`deleted\`
<!-- omnicaliber-label-end -->
`,
    },
  ],
};
const adrSample = `# Cache product prices

## Context

The checkout page fetches the same prices on every refresh.

### Decision

Cache prices for one minute.
`;

const documentPolicySample = `---
title: On-call guide
status: in review
ownre: Platform
---

# On-call guide

### Escalate an incident

Write to oncall@example.com first. If nobody replies in 15 minutes, write to
oncall@example.net.

## Hand over a shift

Record each open incident, and say who owns it.
Tell the next person when the shift ends.
`;
// Markdown would read the indented paragraphs as code and skip them.
const mdxSample = `import { Tabs, Tab } from '@site/components';

export const label = 'Code — stays untouched';

# Install the command line tool

<Tabs>
  <Tab title="macOS">

    Download the archive — then run the installer.

  </Tab>
  <Tab title="Linux">

    Install the package with your package manager.

    {/* TODO(2026-03-01): remove the note about the old package name. */}

  </Tab>
</Tabs>
`;
// Strings and identifiers stay out of scope; only comment bodies are prose.
const codeSample = `//! Upload limits shared with the web client.

/// Largest accepted upload — keep in step with the browser form.
pub const MAX_UPLOAD_BYTES: u64 = 10_000_000;

// Reject early—before buffering the body.
pub fn accepts(len: u64) -> bool {
    let _label = "bytes — not characters";
    len <= MAX_UPLOAD_BYTES
}
`;
export async function loadExample(
  id: string,
  decisionChecks: string[],
): Promise<{ files: Omit<SourceFile, 'id'>[]; settings: Settings }> {
  const settings: Settings = {
    ...initialSettings,
    // General examples add the AI checks. An example of specific checks
    // replaces this list, so unrelated results don't hide the one it shows.
    enabled: [...initialSettings.enabled, ...decisionChecks],
    options: { ...initialSettings.options },
    policies: {},
  };
  if (Object.hasOwn(examples, id)) {
    const sample = examples[id as keyof typeof examples];
    const acronyms = acronymOptions[id as keyof typeof examples];
    if (acronyms !== undefined) {
      settings.options['omnicaliber/acronym-expansion'] = acronyms;
    }
    return {
      files: [{ name: `${id}.md`, kind: 'text', source: sample.source }],
      settings,
    };
  }
  if (id === 'views') {
    settings.enabled = ['omnicaliber/preferred-terms'];
    settings.options = {
      'omnicaliber/preferred-terms': JSON.stringify(
        {
          terms: { guarantees: 'aims for' },
        },
        null,
        2,
      ),
    };
    const blob = await sampleImage(true);
    return {
      settings,
      files: [
        {
          name: 'offer.md',
          viewHint: 'Markdown prose · Inline code stays out of the check.',
          kind: 'text',
          source:
            '# Our offer\n\nAcme guarantees instant results.\n\nField name: `guarantees`.\n',
        },
        {
          name: 'offer.rs',
          viewHint: 'Rust comments · String literals stay out of the check.',
          kind: 'text',
          source:
            '/// Acme guarantees instant results.\npub const FIELD: &str = "guarantees";\n',
        },
        {
          name: blob.name,
          kind: 'images',
          source: '',
          blob,
          viewHint: 'Image text · OCR maps each word back to the ad.',
        },
      ],
    };
  }
  if (id === 'claims') {
    settings.enabled = [
      'omnicaliber/preferred-terms',
      'omnicaliber/fact-check',
    ];
    settings.options['omnicaliber/preferred-terms'] = JSON.stringify(
      {
        terms: { 'capital city': 'capital' },
      },
      null,
      2,
    );
    return {
      settings,
      files: [
        {
          name: 'guide.md',
          kind: 'text',
          source: 'Sydney is the capital city of Australia.\n',
        },
      ],
    };
  }
  if (id === 'frontmatter') {
    const article = titleSuite.cases[0];
    settings.enabled = Object.keys(titlePolicy.rules);
    settings.structured = titlePolicy.structured;
    return {
      files: [{ name: article.path, kind: 'text', source: article.text }],
      settings,
    };
  }
  if (id === 'records') {
    const policy = JSON.parse(walkthroughs.records.policy) as {
      rules: Record<string, { options: unknown }>;
    };

    settings.options = {
      ...settings.options,
      ...Object.fromEntries(
        Object.entries(policy.rules).map(([key, value]) => [
          key,
          JSON.stringify(value.options, null, 2),
        ]),
      ),
    };
    return {
      files: [
        {
          kind: 'records',
          name: 'bounds.jsonl',
          format: 'jsonl',
          source: walkthroughs.records.source
            .split('\n')
            .map((line, index) =>
              line.startsWith('{')
                ? `{"id":"record-${index + 1}",${line.slice(1)}`
                : line,
            )
            .join('\n'),
        },
      ],
      settings,
    };
  }
  if (id === 'code') {
    settings.enabled = [
      'omnicaliber/no-em-dash',
      'omnicaliber/repeated-sentence',
    ];
    return {
      files: [{ name: 'limits.rs', kind: 'text', source: codeSample }],
      settings,
    };
  }
  if (id === 'required-sections') {
    const rule = 'omnicaliber/required-sections';
    settings.enabled = [rule];
    settings.options[rule] = JSON.stringify(
      adrPolicy.rules[rule].options,
      null,
      2,
    );
    return {
      files: [
        { name: 'docs/adr/0005-prices.md', kind: 'text', source: adrSample },
      ],
      settings,
    };
  }
  if (id === 'document-policy') {
    settings.enabled = Object.keys(documentPolicyOptions);
    settings.options = { ...documentPolicyOptions };
    return {
      files: [
        {
          name: 'docs/on-call.md',
          kind: 'text',
          source: documentPolicySample,
        },
      ],
      settings,
    };
  }
  if (id === 'mdx') {
    settings.enabled = ['omnicaliber/no-em-dash', 'omnicaliber/todo-date'];
    return {
      files: [{ name: 'docs/install.mdx', kind: 'text', source: mdxSample }],
      settings,
    };
  }
  if (id === 'references') {
    settings.enabled = ['omnicaliber/references-exist'];
    const project = {
      complete: true,
      site_routes: [{ prefix: '/guide/', source: 'docs' }],
    };
    return {
      files: [
        {
          name: 'README.md',
          kind: 'text',
          source: walkthroughs.links.source,
          project,
        },
        { name: 'docs/install.md', kind: 'text', source: '# Setup\n', project },
      ],
      settings,
    };
  }
  if (Object.hasOwn(nameSamples, id)) {
    const rule = 'omnicaliber/name-sets';
    const { comparisons } = namePolicy.rules[rule].options;
    const { index, sources } = nameSamples[id];
    const pair = comparisons[index];
    settings.enabled = [rule];
    settings.options[rule] = JSON.stringify({ comparisons: [pair] }, null, 2);
    return {
      files: [
        { name: pair.left.file, kind: 'text', source: sources[0] },
        { name: pair.right.file, kind: 'text', source: sources[1] },
      ],
      settings,
    };
  }
  if (Object.hasOwn(syncExamples, id)) {
    settings.enabled =
      id === 'sync-blocks'
        ? ['omnicaliber/sync', 'omnicaliber/sync-consistency']
        : ['omnicaliber/sync'];
    return { files: syncExamples[id], settings };
  }
  if (id === 'todo-world') {
    // The page's AI provider runs the gate; verification needs a web-grounded
    // verifier, which the browser doesn't have.
    settings.enabled = [
      'omnicaliber/todo-world-claim',
      'omnicaliber/todo-date',
    ];
    return {
      files: [
        { name: 'docs/compat-notes.md', kind: 'text', source: worldTodos },
      ],
      settings,
    };
  }
  if (Object.hasOwn(todoExamples, id)) {
    settings.enabled = ['omnicaliber/todo-issue', 'omnicaliber/todo-date'];
    return { files: [todoExamples[id]], settings };
  }
  if (id === 'relationships') {
    settings.enabled.push('browser/compare-passages');
    return {
      files: [
        {
          name: 'Refund policy comparison',
          kind: 'relationships',
          source: 'Refunds are available for 30 days.',
          reference: 'Refunds are available for 14 days.',
        },
      ],
      settings,
    };
  }
  let blob: File;
  if (id === 'ocr' || id === 'brand-ad') {
    blob = await sampleImage(id === 'brand-ad');
    if (id === 'brand-ad') {
      settings.enabled = ['omnicaliber/preferred-terms'];
      settings.options = {
        'omnicaliber/preferred-terms': JSON.stringify({
          terms: { blacklist: 'subscriber list', guarantees: 'aims for' },
        }),
      };
    }
  } else {
    const assets: Record<string, [string, string]> = {
      chart: [chartSample, 'pie-chart.png'],
      audio: ['./samples/repeated-prose.wav', 'repeated-prose.wav'],
      docx: [docxSample, 'sample.docx'],
      pdf: [walkthroughs.documents.download, 'release-draft.pdf'],
      scanned: [walkthroughs.scans.download, 'scanned.pdf'],
    };
    const [url, name] = assets[id];
    const response = await fetch(url);
    if (!response.ok) {
      throw new Error(
        'The example could not be loaded. Try again or upload a file.',
      );
    }
    blob = new File([await response.blob()], name);
  }
  if (id === 'scanned') {
    // The CLI walkthrough's policy; `derivations` selects routes only there.
    const { rules } = JSON.parse(walkthroughs.scans.policy) as {
      rules: Record<string, { options?: unknown }>;
    };
    settings.enabled = Object.keys(rules);
    settings.options = Object.fromEntries(
      Object.entries(rules).map(([rule, config]) => [
        rule,
        JSON.stringify(config.options ?? {}, null, 2),
      ]),
    );
  } else if (id === 'chart') {
    settings.enabled.push('browser/chart-type');
  }
  return {
    files: [
      {
        name: blob.name,
        kind: mediaKind(id),
        blob,
        source: '',
      },
    ],
    settings,
  };
}

function mediaKind(id: string): SourceFile['kind'] {
  if (id === 'audio') {
    return 'audio';
  }
  return ['chart', 'ocr', 'brand-ad'].includes(id) ? 'images' : 'documents';
}
