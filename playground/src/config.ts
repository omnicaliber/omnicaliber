import type { Assumptions, Config, Settings } from './types';
export const initialSettings: Settings = {
  enabled: [
    'omnicaliber/em-dash-frequency',
    'omnicaliber/preferred-terms',
    'omnicaliber/prose-placeholder',
    'omnicaliber/numeric-bound',
    'omnicaliber/date-interval',
    'omnicaliber/json-schema',
    'omnicaliber/unique-values',
    'omnicaliber/repeated-sentence',
    'omnicaliber/unused-suppression',
  ],
  options: {},
  policies: {},
  model: 'typesafe/jev-1.14',
  budget: 0.01,
  price: 0.042,
};
export function createConfig(settings: Settings): Config {
  return {
    rules: Object.fromEntries(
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
      '# A deliberate exception\n\n<!-- omnicaliber-disable omnicaliber/no-em-dash -->\nThis wording — is intentional.\n<!-- omnicaliber-enable omnicaliber/no-em-dash -->\n\nThis wording — still needs review.\n',
  },
};
export type ExampleId = keyof typeof examples;
