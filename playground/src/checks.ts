import type { CatalogRule, Settings, SourceFile } from './types';

// Node's unit tests load this module directly, so it keeps no runtime imports.
// Extensions the engine parses as source code, checking only comment bodies.
const codeExtension = /\.(rs|js|jsx|mjs|cjs|ts|mts|cts|tsx|py|pyi)$/i;
// Files with a first-party provider, which sync directives read.
// Mirrors `has_source_facts` in src/execution/linked_source.rs.
const syncExtension =
  /\.(rs|js|jsx|mjs|cjs|ts|mts|cts|tsx|py|pyi|json|yaml|yml|toml|md|markdown)$/i;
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
  severity: 'info',
  requires_decision_model: false,
  requires_async_service: false,
  supports_confidence_threshold: false,
  supports_comment_bodies: false,
  availability: { available: true },
  options_schema: { type: 'object', properties: {} },
}));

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
      : 'Requires a code, JSON, YAML, TOML, or Markdown file.';
  }
  if (rule.analysis !== 'prose') {
    return `Requires ${rule.analysis} analysis, unavailable for this input.`;
  }
  if (file.kind === 'records' || file.kind === 'relationships') {
    return 'Requires a prose document or extracted text.';
  }
  if (isCode(file.name) && !rule.supports_comment_bodies) {
    return 'Unsupported on source-code comments.';
  }
  if (rule.id === 'omnicaliber/unused-suppression' && file.kind !== 'text') {
    return 'Requires Markdown suppression comments; extracted text is literal.';
  }
  return undefined;
}

export function ruleScope(rule: CatalogRule): string {
  if (rule.id === 'omnicaliber/unused-suppression') {
    return 'Markdown · suppression comments';
  }
  if (rule.analysis === 'prose') {
    return rule.supports_comment_bodies
      ? 'Markdown, text, extracted text, and code comments · prose'
      : 'Markdown, text, and extracted text · prose';
  }
  const scopes: Record<string, string> = {
    headings: 'Markdown · headings',
    'markdown-structure': 'Markdown · blocks and inline structure',
    'markdown-metadata': 'Markdown · front matter',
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
      'Code, JSON, YAML, TOML, Markdown · comments, declarations, and the loaded files they link',
    'source-text': 'Every text file · text as written',
  };
  return scopes[rule.analysis] ?? rule.analysis.replaceAll('-', ' ');
}

export function applicableFiles(rule: CatalogRule, files: SourceFile[]) {
  return files.filter((file) => !applicability(rule, file));
}

export function defaultOptions(rule: CatalogRule): string {
  const known: Record<string, unknown> = {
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
    'omnicaliber/documentation-jev': {
      documentation: {
        edition: 'ASD-STE100 Issue 9',
        document_type: 'how-to',
        mode: 'procedural',
      },
    },
    'omnicaliber/preferred-terms': {
      terms: { blacklist: 'denylist', whitelist: 'allowlist' },
    },
    'omnicaliber/ubiquitous-language-jev': {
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
