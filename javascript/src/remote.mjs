import { createHash } from 'node:crypto';
import { mkdir, readFile, realpath, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';

function requireData(condition, message) {
  if (!condition) {
    throw new Error(message);
  }
}

function blockId(value) {
  const id = value?.replaceAll('-', '').toLowerCase();
  requireData(/^[a-f0-9]{32}$/.test(id), 'Invalid Notion ID');
  return id;
}

export function isFetcher(source) {
  return typeof source === 'string' && /^[\w.-]+\/[\w.-]+$/.test(source);
}

const sourceFile = /^source-[a-z0-9_-]{1,64}\.(?:md|txt|json|html)$/;

export function artifactPattern(source) {
  if (source === 'github') {
    return /^(?:issue\.json|body\.md)$/;
  }
  if (source === 'notion') {
    return /^(?:page\.json|[a-f0-9]{32}\.txt)$/;
  }
  return isFetcher(source) ? sourceFile : undefined;
}

export function resource(source, input) {
  const url = new URL(input);
  if (isFetcher(source)) {
    requireData(
      ['https:', 'http:'].includes(url.protocol) &&
        !url.username &&
        !url.password &&
        !/[?#]/.test(url.href) &&
        url.href.length <= 8192,
      'Expected an HTTP(S) URL without credentials, query or fragment',
    );
    return { requestedUrl: url.href };
  }
  requireData(
    url.protocol === 'https:' && !url.username && !url.password && !url.port,
    'Expected an HTTPS URL without credentials or port',
  );
  if (source === 'notion') {
    requireData(
      !url.searchParams.has('p'),
      'Use a direct Notion page URL, not a database preview',
    );
  }
  url.hash = '';
  url.search = '';
  if (source === 'github') {
    const match = /^\/([\w.-]+\/[\w.-]+)\/issues\/([1-9]\d*)\/?$/.exec(
      url.pathname,
    );
    requireData(
      url.hostname === 'github.com' && match,
      'Expected a github.com issue URL',
    );
    return {
      requestedUrl: url.href,
      endpoint: `repos/${match[1]}/issues/${match[2]}`,
      scope:
        'issue title, state, labels and Markdown body; excludes comments and attachments',
    };
  }
  const match =
    /([a-f\d]{32}|[a-f\d]{8}(?:-[a-f\d]{4}){3}-[a-f\d]{12})\/?$/i.exec(
      url.pathname,
    );
  requireData(
    source === 'notion' &&
      /^(?:(?:www\.)?notion\.so|[\w-]+\.notion\.site)$/.test(url.hostname) &&
      match,
    'Expected a Notion page URL ending in its ID',
  );
  return {
    requestedUrl: url.href,
    id: blockId(match[1]),
    scope:
      'page title, checkbox and number properties, nested rich_text blocks; excludes child pages, databases, comments, files, captions and table cells',
  };
}

export function reader(source, request, token) {
  const isGithub = source === 'github';
  const base = isGithub
    ? 'https://api.github.com/'
    : 'https://api.notion.com/v1/';
  const headers = isGithub
    ? { Accept: 'application/vnd.github.raw+json' }
    : { 'Notion-Version': '2026-03-11' };
  if (token) {
    headers.Authorization = `Bearer ${token}`;
  }
  const signal = AbortSignal.timeout(90_000);
  let count = 0;
  return async (endpoint, observeHeaders) => {
    requireData(
      ++count <= 100 && !signal.aborted,
      'Request limit or deadline reached',
    );
    if (!isGithub && count > 1) {
      await delay(350);
    }
    let response;
    try {
      response = await request(base + endpoint, {
        headers,
        signal,
        redirect: 'error',
      });
    } catch {
      throw new Error('Request failed or timed out');
    }
    requireData(response.ok, `HTTP ${response.status}`);
    try {
      observeHeaders?.(response.headers);
      return await response.json();
    } catch {
      throw new Error('Cannot read API response');
    }
  };
}

function issue(data, manifest, add) {
  requireData(
    data?.node_id && !data.pull_request,
    'Expected an issue, not a pull request or missing record',
  );
  manifest.id = data.node_id;
  if (typeof data.body === 'string' || data.body === null) {
    add('body.md', data.body ?? '');
  } else {
    manifest.errors.push('Missing issue body');
  }
  requireData(
    typeof data.title === 'string' &&
      typeof data.state === 'string' &&
      Array.isArray(data.labels),
    'Missing issue metadata',
  );
  const labels = data.labels.map((label) =>
    typeof label === 'string' ? label : label?.name,
  );
  requireData(
    labels.every((label) => typeof label === 'string'),
    'Missing label name',
  );
  add(
    'issue.json',
    JSON.stringify({ title: data.title, state: data.state, labels }, null, 2),
  );
}

function plainText(parts) {
  requireData(
    Array.isArray(parts) &&
      parts.every((part) => typeof part?.plain_text === 'string'),
    'Missing rich text',
  );
  return parts.map((part) => part.plain_text).join('');
}

const truncatedTitle = 'Page title may have truncated mentions';

export function hasTruncatedTitle(manifest) {
  return (
    manifest.source === 'notion' && manifest.errors.includes(truncatedTitle)
  );
}

function page(data, manifest, add) {
  requireData(
    blockId(data.id) === manifest.id && data.properties,
    'Missing page properties or mismatched page',
  );
  const properties = Object.create(null);
  let title;
  for (const [name, property] of Object.entries(data.properties)) {
    const { type } = property;
    if (type === 'title') {
      title = plainText(property.title);
      if (
        property.title.filter((part) => part.type === 'mention').length >= 25
      ) {
        manifest.errors.push(truncatedTitle);
      }
    } else if (['checkbox', 'number'].includes(type)) {
      requireData(Object.hasOwn(property, type), 'Missing scalar property');
      properties[name] = property[type];
    }
  }
  requireData(title !== undefined, 'Missing page title');
  add('page.json', JSON.stringify({ title, properties }, null, 2));
}

const outsideTextScope = new Set([
  'divider',
  'column_list',
  'column',
  'synced_block',
  'table',
  'table_row',
  'image',
  'video',
  'audio',
  'file',
  'pdf',
  'embed',
  'bookmark',
  'link_preview',
  'link_to_page',
  'breadcrumb',
  'table_of_contents',
  'equation',
]);

async function* children(read, parent) {
  const cursors = new Set();
  let cursor = '';
  for (;;) {
    const query = new URLSearchParams({ page_size: '100' });
    if (cursor) {
      query.set('start_cursor', cursor);
    }
    const response = await read(`blocks/${parent}/children?${query}`);
    requireData(Array.isArray(response.results), 'Missing child list');
    yield* response.results;
    if (!response.truncated && response.has_more === false) {
      return;
    }
    cursor = response.next_cursor;
    requireData(
      response.has_more === true &&
        typeof cursor === 'string' &&
        cursor &&
        !cursors.has(cursor),
      'Missing or repeated continuation',
    );
    cursors.add(cursor);
  }
}

async function blocks(read, manifest, add) {
  const queue = [manifest.id];
  const seen = new Set(queue);
  while (queue.length > 0) {
    const parent = queue.shift();
    try {
      let hasChildren = false;
      for await (const block of children(read, parent)) {
        hasChildren = true;
        if (seen.size > 500) {
          manifest.errors.push('Block limit reached');
          return;
        }
        try {
          const id = blockId(block.id);
          requireData(!seen.has(id), `Duplicate block ${id}`);
          seen.add(id);
          const type = block.type;
          if (['child_page', 'child_database'].includes(type)) {
            continue;
          }
          const content = block[type];
          if (type === 'synced_block' && content?.synced_from !== null) {
            manifest.errors.push(`Unresolved synced block at ${id}`);
            continue;
          }
          if (block.has_children) {
            queue.push(id);
          }
          if (content?.rich_text !== undefined) {
            add(`${id}.txt`, plainText(content.rich_text));
          } else if (!outsideTextScope.has(type)) {
            manifest.errors.push(`Unsupported or missing content at ${id}`);
          }
          if (typeof block.has_children !== 'boolean' || block.truncated) {
            manifest.errors.push(`Unknown coverage at ${id}`);
          }
        } catch (error) {
          manifest.errors.push(`${parent}: ${error.message}`);
        }
      }
      if (!hasChildren && parent !== manifest.id) {
        manifest.errors.push(
          `Expected children of ${parent} but received none`,
        );
      }
    } catch (error) {
      manifest.errors.push(`Children of ${parent}: ${error.message}`);
    }
  }
}

export function hash(bytes) {
  return createHash('sha256').update(bytes).digest('hex');
}

export async function captureRemote({
  source,
  url,
  output,
  request = globalThis.fetch,
  token,
  issueRecord,
  readSource,
}) {
  const manifest = {
    version: 1,
    source,
    ...resource(source, url),
    startedAt: new Date().toISOString(),
    artifacts: [],
    errors: [],
  };
  await mkdir(output, { mode: 0o700 });
  const files = new Map();
  const add = (name, content) => files.set(name, content);
  try {
    if (isFetcher(source)) {
      try {
        const result = await readSource(source, manifest.requestedUrl);
        const names = new Set();
        for (const { name, format, content } of result.artifacts) {
          const file = `source-${name}.${format}`;
          requireData(
            sourceFile.test(file) &&
              !names.has(name) &&
              typeof content === 'string',
            'Invalid artifact',
          );
          names.add(name);
        }
        requireData(names.size || result.errors.length, 'Empty response');
        manifest.id = result.id;
        manifest.scope = result.scope;
        manifest.errors.push(...result.errors);
        for (const { name, format, content } of result.artifacts) {
          add(`source-${name}.${format}`, content);
        }
      } catch {
        manifest.errors.push(
          `Could not read ${source}. Check the export and run plugin read-source for details.`,
        );
      }
    } else if (source === 'github') {
      const data =
        issueRecord ??
        (await reader(source, request, token)(manifest.endpoint));
      issue(data, manifest, add);
    } else {
      const read = reader(source, request, token);
      requireData(token, 'NOTION_TOKEN required');
      try {
        page(await read(`pages/${manifest.id}`), manifest, add);
      } catch (error) {
        manifest.errors.push(`Page: ${error.message}`);
      }
      await blocks(read, manifest, add);
    }
  } catch (error) {
    manifest.errors.push(error.message);
  }
  for (const [file, content] of files) {
    await writeFile(path.join(output, file), content, { flag: 'wx' });
    manifest.artifacts.push({ path: file, sha256: hash(content) });
  }
  manifest.finishedAt = new Date().toISOString();
  manifest.complete = manifest.errors.length === 0;
  await writeFile(
    path.join(output, 'manifest.json'),
    serializeManifest(manifest),
    { flag: 'wx' },
  );
  return manifest;
}

export function serializeManifest(manifest) {
  return JSON.stringify(manifest, null, 2);
}

export async function readManifest(output) {
  return parseManifest(await readFile(path.join(output, 'manifest.json')));
}

export function parseManifest(bytes) {
  const manifest = JSON.parse(bytes);
  requireData(
    manifest.version === 1 &&
      typeof manifest.complete === 'boolean' &&
      typeof manifest.requestedUrl === 'string' &&
      Array.isArray(manifest.errors) &&
      Array.isArray(manifest.artifacts),
    'Invalid capture manifest',
  );
  const paths = manifest.artifacts.map((item) => item.path);
  requireData(
    new Set(paths).size === paths.length,
    'Duplicate capture artifact',
  );
  return manifest;
}

export async function verifyArtifact(output, artifact) {
  requireData(
    typeof artifact.path === 'string' &&
      !path.isAbsolute(artifact.path) &&
      !artifact.path.split(path.sep).includes('..'),
    'Invalid artifact path',
  );
  const file = path.resolve(output, artifact.path);
  const root = await realpath(output);
  requireData(
    (await realpath(file)) === path.resolve(root, artifact.path) &&
      file.startsWith(path.resolve(output) + path.sep),
    'Invalid artifact path',
  );
  const bytes = await readFile(file);
  requireData(
    hash(bytes) === artifact.sha256,
    `Changed artifact: ${artifact.path}`,
  );
  return { file, bytes };
}

export function githubIssues(repository, token, request = globalThis.fetch) {
  if (!/^[\w-]+\/[\w.-]+$/.test(repository) || /\/\.{1,2}$/.test(repository)) {
    throw new Error('Expected OWNER/REPO');
  }
  const read = reader('github', request, token);
  const scope = {
    source: 'github',
    repository,
    state: 'open',
    excludePullRequests: true,
  };
  async function* discover() {
    for (let page = 1; ; page++) {
      let isNext = false;
      let isExhausted = false;
      const records = await read(
        `repos/${repository}/issues?state=open&sort=created&direction=asc&per_page=100&page=${page}`,
        (headers) => {
          isExhausted = headers.get('x-ratelimit-remaining') === '0';
          isNext = /;\s*rel="next"/i.test(headers.get('link') ?? '');
        },
      );
      if (!Array.isArray(records)) {
        throw new TypeError(`Invalid issue page ${page}`);
      }
      for (const record of records) {
        if (record?.pull_request) {
          continue;
        }
        if (
          !Number.isSafeInteger(record?.number) ||
          record.number < 1 ||
          typeof record.node_id !== 'string' ||
          !record.node_id ||
          record.state !== 'open'
        ) {
          yield { error: `Invalid issue on page ${page}` };
          continue;
        }
        const url = `https://github.com/${repository}/issues/${record.number}`;
        const { updated_at, title, body, labels, state } = record;
        yield {
          id: record.node_id,
          url,
          revision: hash(
            JSON.stringify({ updated_at, title, body, labels, state }),
          ),
          capture: (output) =>
            captureRemote({
              source: 'github',
              url,
              output,
              issueRecord: record,
            }),
        };
      }
      if (!isNext) {
        return;
      }
      if (isExhausted) {
        throw new Error('GitHub rate limit reached before the next page');
      }
    }
  }
  return { scope, discover };
}
