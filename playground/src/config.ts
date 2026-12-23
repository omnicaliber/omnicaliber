import type { Assumptions, CatalogRule, Config, Settings } from './types';
// Acronyms most readers know, so the default check reports only unfamiliar ones.
export const commonAcronyms = [
  'AI',
  'API',
  'CI',
  'CLI',
  'CSS',
  'CSV',
  'DOCX',
  'HTML',
  'HTTP',
  'ID',
  'JSON',
  'PDF',
  'PNG',
  'PR',
  'SQL',
  'SVG',
  'URL',
  'UTF',
  'XML',
  'YAML',
];
export const defaultAcronymOptions = JSON.stringify(
  { known: commonAcronyms },
  null,
  2,
);
export const initialSettings: Settings = {
  enabled: [
    'omnicaliber/acronym-expansion',
    'omnicaliber/em-dash-frequency',
    'omnicaliber/preferred-terms',
    'omnicaliber/prose-placeholder',
    'omnicaliber/numeric-bound',
    'omnicaliber/date-interval',
    'omnicaliber/json-schema',
    'omnicaliber/unique-values',
    'omnicaliber/repeated-sentence',
    'omnicaliber/suppression-reason',
    'omnicaliber/unused-suppression',
    'omnicaliber/sync',
    'omnicaliber/version-pins',
    'omnicaliber/todo-date',
    'omnicaliber/front-matter-truncated-value',
    'omnicaliber/heading-increment',
    'omnicaliber/max-lines',
  ],
  options: { 'omnicaliber/acronym-expansion': defaultAcronymOptions },
  policies: {},
  model: 'typesafe/jev-1.14',
  budget: 0.01,
  price: 0.042,
};
// The engine runs its default rules unless a configuration turns them off.
export function defaultsOff(catalog: CatalogRule[]): Config['rules'] {
  return Object.fromEntries(
    catalog
      .filter((rule) => rule.on_by_default)
      .map((rule) => [rule.id, { enabled: false }]),
  );
}
export function createConfig(
  settings: Settings,
  catalog: CatalogRule[],
): Config {
  return {
    ...(settings.structured && { structured: settings.structured }),
    rules: {
      ...defaultsOff(catalog),
      ...Object.fromEntries(
        settings.enabled.map((id) => [
          id,
          {
            ...settings.policies[id],
            options: JSON.parse(settings.options[id] ?? '{}') as Record<
              string,
              unknown
            >,
          },
        ]),
      ),
    },
    decisions: {
      model: settings.model,
      concurrency: 4,
      max_retries: 3,
      timeout_seconds: 120,
    },
  };
}
export function assumptions(settings: Settings): Assumptions {
  return {
    source:
      'Playground user assumptions: 4 bytes/input token, free output; price is not live',
    budget_usd: settings.budget,
    models: {
      [settings.model]: {
        per_request: 0,
        input_per_million: settings.price,
        output_per_million: 0,
        bytes_per_token: 4,
        output_tokens: 0,
      },
    },
  };
}
// One policy for a document's metadata, outline, addresses, and length.
export const documentPolicyOptions: Record<string, string> = {
  'omnicaliber/front-matter-schema': JSON.stringify(
    {
      schema: {
        type: 'object',
        required: ['title', 'status'],
        additionalProperties: false,
        properties: {
          title: { type: 'string', minLength: 1 },
          owner: { type: 'string' },
          status: { enum: ['draft', 'approved'] },
        },
      },
    },
    null,
    2,
  ),
  'omnicaliber/heading-increment': '{}',
  'omnicaliber/email-address-policy': JSON.stringify(
    { allowlist: ['example.com', '*.example.com'] },
    null,
    2,
  ),
  'omnicaliber/max-lines': JSON.stringify({ max: 15 }, null, 2),
};
export const examples = {
  markdown: {
    label: 'Markdown · Em dash frequency and source evidence',
    source:
      '# A closer look\n\nClear writing — with evidence. Emoji 🦀 and an entity &mdash; keep their original locations.\n\n## References\n\nRead [the guide](https://example.com/guide "Example guide").\n\n- A list item with **emphasis**.\n- Another item.\n\n![An example diagram](https://example.com/diagram.png)\n\n`Code — stays untouched.`\n',
  },
  prose: {
    label: 'Markdown · Repeated sentences and placeholders',
    source:
      'This sentence repeats enough words to deserve another look. This sentence repeats enough words to deserve another look.\n\nA draft for {{customer_name}} — ready to review.\n',
  },
  clean: {
    label: 'Markdown · A clean document',
    source:
      '# A clean document\n\nWrite a sentence. Check the evidence. Keep what works.\n',
  },
  suppression: {
    label: 'Markdown · Scoped suppressions',
    source:
      '# A deliberate exception\n\n<!-- omnicaliber-disable omnicaliber/no-em-dash: shows a suppression -->\nThis wording — is intentional.\n<!-- omnicaliber-enable omnicaliber/no-em-dash -->\n\nThis wording — still needs review.\n',
  },
  acronyms: {
    label: 'Markdown · Acronyms used before they are expanded',
    source:
      '# Release notes\n\nThe linter now writes SARIF.\n\nIt uses the Static Analysis Results Interchange Format (SARIF), so CI services can show its results.\n\nA later section describes the Static Analysis Results Interchange Format (SARIF) again.\n',
  },
  'acronyms-known': {
    label: 'Markdown · Acronyms with a known list',
    source:
      '# Release notes\n\nThe linter now writes the **Static Analysis Results Interchange Format** (SARIF), so CI services can show its results.\n\nSet `SARIF_PATH` to choose where the SARIF file goes.\n',
  },
};
// The first acronym example clears the known list so `CI` is reported too.
export const acronymOptions: Partial<Record<ExampleId, string>> = {
  acronyms: '{}',
  'acronyms-known': JSON.stringify({ known: ['CI'] }, null, 2),
};
export type ExampleId = keyof typeof examples;
