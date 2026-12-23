import namePolicy from '../../examples/name-sets/omnicaliber.json' with {
  type: 'json',
};
import type { CatalogRule, RuleService, Settings, SourceFile } from './types';

// Extensions the engine parses as source code, checking only comment bodies.
const codeExtension = /\.(rs|js|jsx|mjs|cjs|ts|mts|cts|tsx|py|pyi)$/i;
// Files with a first-party provider, which sync directives read.
// Mirrors `has_source_facts` in src/execution/linked_source.rs.
const syncExtension =
  /\.(rs|js|jsx|mjs|cjs|ts|mts|cts|tsx|py|pyi|json|yaml|yml|toml|md|markdown|mdx)$/i;
const markdownExtension = /\.(md|markdown|mdx)$/i;
// Analyses of a whole document, which comments and plain text don't have.
const markdownAnalyses = new Set([
  'headings',
  'email-addresses',
  'markdown-metadata',
  'markdown-structure',
]);
function isCode(name: string) {
  return codeExtension.test(name);
}

export const browserChecks: CatalogRule[] = [
  [
    'browser/chart-type',
    'images',
    'Classify the image as a chart or photograph. Experimental local model.',
  ],
  [
    'browser/compare-passages',
    'relationships',
    'Compare a statement with an approved reference. Experimental local model.',
  ],
].map(([id, analysis, summary]) => ({
  id,
  analysis,
  summary,
  suite: 'browser',
  maturity: 'preview',
  maintainer: 'OmniCaliber',
  attribution: 'OmniCaliber',
  severity: 'info',
  services: [],
  supports_confidence_threshold: false,
  supports_comment_bodies: false,
  on_by_default: false,
  availability: { available: true },
  options_schema: { type: 'object', properties: {} },
}));

const serviceNames: Record<RuleService, string> = {
  'decision-model': 'decision model',
  'web-search': 'web search',
  'url-retrieval': 'URL retrieval',
  'issue-states': 'GitHub issue states',
  'project-files': 'project files',
  'document-review': 'approved document review',
};

export function requiresModel(rule: CatalogRule): boolean {
  return rule.services.includes('decision-model');
}

export function neededServices(rule: CatalogRule): string {
  return rule.services.map((service) => serviceNames[service]).join(', ');
}

export function applicability(
  rule: CatalogRule,
  file: SourceFile,
): string | undefined {
  if (!rule.availability.available) {
    return rule.availability.reason ?? 'Unavailable in this browser.';
  }
  if (rule.id.startsWith('browser/')) {
    return rule.analysis === file.kind
      ? undefined
      : `Requires ${rule.analysis === 'images' ? 'an image' : 'a pair of passages'}.`;
  }
  if (rule.analysis === 'structured') {
    return file.kind === 'records'
      ? undefined
      : 'Requires JSON, JSONL, YAML, or CSV records.';
  }
  if (rule.analysis === 'linked-source') {
    return ['text', 'records'].includes(file.kind) &&
      syncExtension.test(file.name)
      ? undefined
      : 'Requires a code, JSON, YAML, TOML, Markdown, or MDX file.';
  }
  if (rule.analysis === 'source-text') {
    return ['text', 'records'].includes(file.kind)
      ? undefined
      : 'Requires a text or record file.';
  }
  if (markdownAnalyses.has(rule.analysis)) {
    return file.kind === 'text' && markdownExtension.test(file.name)
      ? undefined
      : 'Requires a Markdown or MDX file.';
  }
  if (rule.analysis !== 'prose') {
    return `Requires ${rule.analysis} analysis, unavailable for this input.`;
  }
  if (file.kind === 'records' || file.kind === 'relationships') {
    return 'Requires a prose document or extracted text.';
  }
  if (/\.toml$/i.test(file.name)) {
    return 'Requires prose. The engine reads TOML only for comments and linked values.';
  }
  if (isCode(file.name) && !rule.supports_comment_bodies) {
    return 'Unsupported on source-code comments.';
  }
  if (
    rule.id === 'omnicaliber/unused-suppression' &&
    (file.kind !== 'text' || /\.txt$/i.test(file.name))
  ) {
    return 'Requires suppression comments; plain and extracted text have none.';
  }
  return undefined;
}

export function ruleScope(rule: CatalogRule): string {
  if (rule.id === 'omnicaliber/unused-suppression') {
    return 'Markdown, MDX · suppression comments';
  }
  if (rule.analysis === 'prose') {
    return rule.supports_comment_bodies
      ? 'Markdown, MDX, text, extracted text, and code comments · prose'
      : 'Markdown, MDX, text, and extracted text · prose';
  }
  const scopes: Record<string, string> = {
    headings: 'Markdown, MDX · headings',
    'email-addresses': 'Markdown, MDX · email addresses',
    'markdown-structure': 'Markdown, MDX · blocks and inline structure',
    'markdown-metadata': 'Markdown, MDX · front matter',
    structured: 'JSON, JSONL, YAML, CSV · records',
    html: 'HTML · document structure',
    email: 'Email · headers and MIME structure',
    pdf: 'PDF · document structure',
    svg: 'SVG · markup',
    'svg-pixels': 'SVG · rendered pixels',
    'image-pixels': 'Raster images · pixels',
    'image-alt': 'Images · alternative text and page context',
    images: 'Images · chart or photograph',
    relationships: 'Text pairs · statement and reference',
    'linked-source':
      'Code, JSON, YAML, TOML, Markdown, MDX · comments, declarations, and the loaded files they link',
    'source-text': 'Every text file · text as written',
  };
  return scopes[rule.analysis] ?? rule.analysis.replaceAll('-', ' ');
}

export function applicableFiles(rule: CatalogRule, files: SourceFile[]) {
  return files.filter((file) => !applicability(rule, file));
}

export function defaultOptions(rule: CatalogRule): string {
  const known: Record<string, unknown> = {
    'omnicaliber/name-sets': namePolicy.rules['omnicaliber/name-sets'].options,
    'omnicaliber/required-sections': {
      names: ['Behavior', 'Out of scope'],
      level: 2,
    },
    'omnicaliber/em-dash-frequency': { max_per_1000_words: 1 },
    'omnicaliber/numeric-bound': {
      bounds: { lower: '$.lower', upper: '$.upper', numeric_strings: true },
    },
    'omnicaliber/date-interval': {
      bounds: { lower: '$.start', upper: '$.end' },
    },
    'omnicaliber/unique-values': { unique: { key: '$.id' } },
    'omnicaliber/json-schema': {
      schema: {
        type: 'object',
        properties: { id: { type: 'string', minLength: 1 } },
      },
    },
    'omnicaliber/front-matter-schema': {
      schema: {
        type: 'object',
        required: ['title'],
        properties: { title: { type: 'string', minLength: 1 } },
      },
    },
    'omnicaliber/email-address-policy': {
      allowlist: ['example.com', '*.example.com'],
    },
    'omnicaliber/fact-check-with-approved-sources': {
      references: ['examples/approved-source/contract.md'],
      scope: 'Enterprise support',
    },
    'omnicaliber/link-text-matches-destination': {
      patterns: [
        {
          name: 'adr',
          label: String.raw`\bADR-(?<id>[0-9]{4})\b`,
          destination: String.raw`^docs/adr/(?<id>[0-9]{4})-[^/]+\.md$`,
        },
      ],
    },
    'omnicaliber/html-title-length': { max_chars: 60 },
    'omnicaliber/html-description-length': { max_chars: 160 },
    'omnicaliber/max-lines': { max: 500 },
    'omnicaliber/documentation': {
      documentation: {
        edition: 'ASD-STE100 Issue 9',
        document_type: 'how-to',
        mode: 'procedural',
      },
    },
    'omnicaliber/documentation-decision-model': {
      documentation: {
        edition: 'ASD-STE100 Issue 9',
        document_type: 'how-to',
        mode: 'procedural',
      },
    },
    'omnicaliber/preferred-terms': {
      terms: { blacklist: 'denylist', whitelist: 'allowlist' },
    },
    'omnicaliber/ubiquitous-language-decision-model': {
      language: {
        glossary:
          'Use “finding” for a reported problem and “rule” for the check that reports it.',
        threshold: 0.9,
      },
    },
  };
  if (Object.hasOwn(known, rule.id)) {
    return JSON.stringify(known[rule.id], null, 2);
  }
  const defaults = (schema: Record<string, unknown>, depth = 0): unknown => {
    if ('default' in schema) {
      return schema.default;
    }
    if (depth > 8) {
      return undefined;
    }
    if (typeof schema.$ref === 'string') {
      const name = schema.$ref.split('/').at(-1) ?? '';
      const definitions = rule.options_schema.$defs as
        | Record<string, Record<string, unknown>>
        | undefined;
      const target = definitions?.[name];
      return target ? defaults(target, depth + 1) : undefined;
    }
    return schema.type === 'object' || schema.properties
      ? Object.fromEntries(
          Object.entries(
            (schema.properties ?? {}) as Record<
              string,
              Record<string, unknown>
            >,
          )
            .map(([name, value]) => [name, defaults(value, depth + 1)])
            .filter(([, value]) => value !== undefined),
        )
      : undefined;
  };
  return JSON.stringify(defaults(rule.options_schema) ?? {}, null, 2);
}

export function optionsFor(rule: CatalogRule, settings: Settings) {
  return settings.options[rule.id] ?? defaultOptions(rule);
}
export const shortName = (id: string) =>
  id.split('/').at(-1)?.replaceAll('-', ' ') ?? id;
