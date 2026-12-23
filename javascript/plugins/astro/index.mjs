import { Buffer } from 'node:buffer';
import process from 'node:process';
import { createInterface } from 'node:readline';
import { parse } from '@astrojs/compiler-rs';
import { decodeHTMLStrict } from 'entities';
import manifest from './plugin.json' with { type: 'json' };

const excluded = new Set([
  'head',
  'script',
  'style',
  'code',
  'pre',
  'kbd',
  'samp',
  'template',
  'noscript',
  'textarea',
  'title',
  'iframe',
  'xmp',
  'noembed',
  'noframes',
  'plaintext',
]);

// Keep literal runs separate from entities so a finding on one character
// points to its original spelling, even after a multibyte prefix.
function markup(parts, source, start, end) {
  const text = source.slice(start, end);
  let cursor = start;
  for (const match of text.matchAll(
    /&(?:#[xX][\da-fA-F]+|#\d+|[a-zA-Z][\da-zA-Z]*);/g,
  )) {
    const decoded = decodeHTMLStrict(match[0]);
    if (decoded === match[0]) {
      continue;
    }
    const at = start + match.index;
    if (cursor < at) {
      parts.push({ start: cursor, end: at });
    }
    cursor = at + match[0].length;
    parts.push({ start: at, end: cursor, text: decoded });
  }
  if (cursor < end) {
    parts.push({ start: cursor, end });
  }
}

function template(parts, source, body, attributes) {
  const pending = [...body];
  while (pending.length > 0) {
    const node = pending.pop();
    if (node.type === 'JSXText') {
      if (node.raw !== source.slice(node.start, node.end)) {
        throw new Error('Astro text does not match its source range');
      }
      if (node.raw.trim()) {
        markup(parts, source, node.start, node.end);
      }
    } else if (node.type === 'JSXElement') {
      const opening = node.openingElement;
      if (
        excluded.has(opening.name.name) ||
        (opening.name.type === 'JSXIdentifier' &&
          /^[a-z]/.test(opening.name.name) &&
          opening.attributes.some(
            (a) =>
              a.name?.name?.toLowerCase() === 'hidden' &&
              (!a.value || a.value.type === 'Literal'),
          ))
      ) {
        continue;
      }
      for (const { name, value } of opening.attributes) {
        if (
          !(
            attributes.has(name?.name) &&
            value?.type === 'Literal' &&
            typeof value.value === 'string'
          )
        ) {
          continue;
        }

        const isQuoted = /^['"]/.test(source[value.start]);
        markup(
          parts,
          source,
          value.start + Number(isQuoted),
          value.end - Number(isQuoted),
        );
      }
      pending.push(...node.children);
    } else if (node.type !== 'AstroScript') {
      // Expressions may contain elements, including inside map callbacks.
      for (const child of Object.values(node)) {
        if (Array.isArray(child)) {
          for (const item of child) {
            if (item?.type) {
              pending.push(item);
            }
          }
        } else if (child?.type) {
          pending.push(child);
        }
      }
    }
  }
}

function unwrap(node) {
  while (
    node?.type === 'TSAsExpression' ||
    node?.type === 'TSSatisfiesExpression' ||
    node?.type === 'ParenthesizedExpression'
  ) {
    node = node.expression;
  }
  return node;
}

// Walk binding positions only. In { cards: other }, the binding is other.
function binds(pattern, name) {
  while (
    pattern?.type === 'AssignmentPattern' ||
    pattern?.type === 'RestElement'
  ) {
    pattern = pattern.type === 'RestElement' ? pattern.argument : pattern.left;
  }
  switch (pattern?.type) {
    case 'Identifier': {
      return pattern.name === name;
    }
    case 'ObjectPattern': {
      return pattern.properties.some((p) =>
        binds(p.type === 'Property' ? p.value : p, name),
      );
    }
    case 'ArrayPattern': {
      return pattern.elements.some((item) => binds(item, name));
    }
    default: {
      return false;
    }
  }
}

function frontmatter(parts, body, fields) {
  for (const statement of body) {
    const declaration =
      statement.type === 'ExportNamedDeclaration'
        ? statement.declaration
        : statement;
    if (declaration?.type !== 'VariableDeclaration') {
      continue;
    }
    for (const { id, init } of declaration.declarations) {
      for (const selector of fields) {
        const [binding, key] = selector.split('[*].', 2);
        if (!binds(id, binding)) {
          continue;
        }
        const array = id.type === 'Identifier' ? unwrap(init) : undefined;
        if (array?.type !== 'ArrayExpression') {
          throw new Error(`${selector} needs an array literal`);
        }
        for (const item of array.elements) {
          const object = unwrap(item);
          const matches = object?.properties?.filter(
            (p) => !p.computed && (p.key?.name ?? p.key?.value) === key,
          );
          if (
            matches?.length !== 1 ||
            object.properties.some(
              (p) => p.computed || p.type === 'SpreadElement',
            )
          ) {
            throw new Error(
              `${selector} needs one unambiguous property per item`,
            );
          }
          const value = unwrap(matches[0].value);
          if (value?.type !== 'Literal' || typeof value.value !== 'string') {
            throw new Error(`${selector} needs a string literal on each item`);
          }
          if (value.value) {
            parts.push({
              start: value.start + 1,
              end: value.end - 1,
              text: value.value,
            });
          }
        }
      }
    }
  }
}

// Sorted ranges let us translate UTF-16 indices to byte offsets in one pass.
function fragments(parts, source) {
  const result = [];
  let cursor = 0;
  let bytes = 0;
  const ordered = parts.toSorted((a, b) => a.start - b.start);
  for (const { start, end, text } of ordered) {
    if (!(cursor <= start && start < end && end <= source.length)) {
      throw new Error('Invalid or overlapping Astro source ranges');
    }
    if (start > cursor) {
      result.push(null);
    }
    bytes += Buffer.byteLength(source.slice(cursor, start));
    const raw = source.slice(start, end);
    const next = bytes + Buffer.byteLength(raw);
    result.push({ text: text ?? raw, span: { start: bytes, end: next } });
    cursor = end;
    bytes = next;
  }
  return result;
}

async function adapt({ source, snapshot, options }) {
  const { ast, diagnostics } = await parse(source);
  const errors = diagnostics.filter((d) => d.severity === 'error');
  if (errors.length > 0) {
    throw new Error(errors.map((d) => d.text).join('; '));
  }
  const parts = [];
  template(parts, source, ast.body, new Set(options.attributes));
  if (options.fields?.length) {
    frontmatter(parts, ast.frontmatter?.program.body ?? [], options.fields);
  }
  if (options.comments) {
    for (const comment of ast.comments) {
      const start = comment.start + 2;
      const end = comment.type === 'Block' ? comment.end - 2 : comment.end;
      if (start < end) {
        parts.push({ start, end });
      }
    }
  }
  return { snapshot, fragments: fragments(parts, source) };
}

const lines = createInterface({
  input: process.stdin,
  crlfDelay: Infinity,
});
for await (const line of lines) {
  const request = JSON.parse(line);
  const { id, protocol, version } = manifest;
  const response = {
    id,
    protocol,
    version,
    request: request.request,
    export: request.export,
  };
  try {
    response.result = await adapt(request);
  } catch (error) {
    response.error = String(error);
  }
  process.stdout.write(`${JSON.stringify(response)}\n`);
}
