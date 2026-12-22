import { readFile } from 'node:fs/promises';
import path from 'node:path';
import { artifactPattern, hasTruncatedTitle } from './remote.mjs';

// JSON.parse keeps the last duplicate. Scan the validated tokens before
// using that result to choose a configuration or decide a condition.
function parseUnique(text) {
  const data = JSON.parse(text);
  const objects = [];
  for (const [token] of text.matchAll(/"(?:[^"\\]|\\.)*"\s*:?|[{}]/g)) {
    if (token === '{') {
      objects.push(new Set());
    } else if (token === '}') {
      objects.pop();
    } else if (token.endsWith(':')) {
      const keys = objects.at(-1);
      const name = JSON.parse(token.slice(0, -1));
      if (keys.has(name)) {
        throw new Error('Duplicate JSON key');
      }
      keys.add(name);
    }
  }
  return data;
}

export function conditionData(bytes) {
  try {
    return parseUnique(new TextDecoder('utf-8', { fatal: true }).decode(bytes));
  } catch {
    // Keep the file for ordinary checks. Dependent policies report incomplete coverage.
    return;
  }
}

function hasKeys(value, keys) {
  return (
    value !== null &&
    typeof value === 'object' &&
    !Array.isArray(value) &&
    Object.keys(value).length === keys.length &&
    keys.every((key) => Object.hasOwn(value, key))
  );
}

function validCondition(when, pattern) {
  const equality = hasKeys(when, ['artifact', 'pointer', 'equals']);
  if (!equality && !hasKeys(when, ['artifact', 'pointer', 'contains'])) {
    return false;
  }
  return (
    typeof when.artifact === 'string' &&
    pattern.test(when.artifact) &&
    when.artifact.endsWith('.json') &&
    typeof when.pointer === 'string' &&
    when.pointer.startsWith('/') &&
    !/~(?![01])/.test(when.pointer) &&
    (equality
      ? ['string', 'boolean'].includes(typeof when.equals)
      : typeof when.contains === 'string')
  );
}

export async function readPolicies(file) {
  const entries = parseUnique(
    new TextDecoder('utf-8', { fatal: true }).decode(await readFile(file)),
  );
  if (!Array.isArray(entries) || entries.length === 0) {
    throw new Error('Expected a nonempty array of resource policies');
  }
  const ids = new Set();
  return entries.map((entry, index) => {
    if (
      !hasKeys(entry, ['id', 'source', 'when', 'target', 'config']) ||
      typeof entry.id !== 'string' ||
      !/^[\w.-]+$/.test(entry.id) ||
      ids.has(entry.id)
    ) {
      throw new Error(
        `Invalid resource policy or duplicate ID at index ${index}`,
      );
    }
    const { id, source, when, target, config } = entry;
    ids.add(id);
    const pattern = artifactPattern(source);
    if (
      !pattern ||
      typeof target !== 'string' ||
      typeof config !== 'string' ||
      !validCondition(when, pattern) ||
      !(pattern.test(target) || (source === 'notion' && target === '*.txt')) ||
      !config.trim()
    ) {
      throw new Error(`Invalid resource policy ${id}`);
    }
    return {
      id,
      source,
      when,
      target,
      config: path.resolve(path.dirname(file), config),
    };
  });
}

function matches(value, when) {
  for (const part of when.pointer.slice(1).split('/')) {
    const key = part.replaceAll('~1', '/').replaceAll('~0', '~');
    if (
      value === null ||
      typeof value !== 'object' ||
      !Object.hasOwn(value, key) ||
      (key === 'length' && Array.isArray(value))
    ) {
      throw new Error('Missing condition field');
    }
    value = value[key];
  }
  if (Object.hasOwn(when, 'equals') && typeof value === typeof when.equals) {
    return value === when.equals;
  }
  if (
    Object.hasOwn(when, 'contains') &&
    Array.isArray(value) &&
    value.every((item) => typeof item === 'string')
  ) {
    return value.includes(when.contains);
  }
  throw new Error('Unexpected condition field type');
}

export function selectTargets({ when, target }, inputs, manifest) {
  const metadata = inputs.get(when.artifact);
  if (!metadata) {
    throw new Error('Missing verified metadata');
  }
  if (metadata.data === undefined) {
    throw new Error('Invalid condition JSON');
  }
  if (when.pointer === '/title' && hasTruncatedTitle(manifest)) {
    throw new Error('Page title may be incomplete');
  }
  if (!matches(metadata.data, when)) {
    return [];
  }
  const files = [];
  for (const [name, input] of inputs) {
    if (name === target || (target === '*.txt' && name.endsWith('.txt'))) {
      files.push(input.file);
    }
  }
  if (files.length === 0) {
    throw new Error('Missing verified target');
  }
  return files;
}
