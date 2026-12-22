import { spawn, spawnSync } from 'node:child_process';
import { once } from 'node:events';
import path from 'node:path';
import { SaxesParser } from 'saxes';
import { redactUrls, runBatch } from './remote-batch.mjs';

function address(value, origin) {
  const url = new URL(value);
  if (
    !['http:', 'https:'].includes(url.protocol) ||
    url.username ||
    url.password ||
    (origin && url.origin !== origin)
  ) {
    throw new Error(
      'Expected an HTTP(S) URL on the sitemap origin without credentials',
    );
  }
  url.hash = '';
  return url.href;
}

function parse(xml) {
  const parser = new SaxesParser({ xmlns: true });
  const locations = [];
  let root;
  let namespace;
  let depth = 0;
  let location;
  let isReading = false;
  parser.on('doctype', () => {
    throw new Error('Unexpected DOCTYPE');
  });
  parser.on('opentag', ({ local, uri }) => {
    depth++;
    if (depth === 1) {
      if (
        !['urlset', 'sitemapindex'].includes(local) ||
        (uri && uri !== 'http://www.sitemaps.org/schemas/sitemap/0.9')
      ) {
        throw new Error('Expected a sitemap index or URL set');
      }
      root = local;
      namespace = uri;
    } else if (depth === 2) {
      if (
        uri !== namespace ||
        local !== (root === 'urlset' ? 'url' : 'sitemap')
      ) {
        throw new Error('Invalid sitemap entry');
      }
      location = undefined;
    } else if (depth === 3 && local === 'loc' && uri === namespace) {
      if (location !== undefined) {
        throw new Error('Duplicate loc');
      }
      location = '';
      isReading = true;
    } else if (isReading || depth > 32) {
      throw new Error('Unexpected XML nesting');
    }
  });
  function text(value) {
    if (isReading) {
      location += value;
    } else if (depth <= 2 && value.trim()) {
      throw new Error('Unexpected sitemap text');
    }
  }
  parser.on('text', text);
  parser.on('cdata', text);
  parser.on('closetag', () => {
    if (depth === 3) {
      isReading = false;
    } else if (depth === 2) {
      locations.push(location?.trim());
    }
    depth--;
  });
  parser.write(xml).close();
  return { index: root === 'sitemapindex', locations };
}

export function sitemapInventory(input, request = globalThis.fetch) {
  const url = address(input);
  const { origin } = new URL(url);
  const scope = { source: 'sitemap', url, sitemaps: [] };
  async function* discover(deadline = Date.now() + 90_000) {
    let remaining = 8 * 1024 * 1024;
    let entries = 0;
    const pending = [url];
    const seen = new Set(pending);
    const pages = new Set();
    while (pending.length > 0) {
      if (scope.sitemaps.length >= 32) {
        throw new Error('Sitemap request limit reached');
      }
      if (remaining <= 0) {
        throw new Error('Sitemap byte limit reached');
      }
      if (Date.now() >= deadline) {
        throw new Error('Discovery deadline reached');
      }
      const current = pending.shift();
      const record = { url: current };
      scope.sitemaps.push(record);
      try {
        const timeout = Math.min(15_000, deadline - Date.now());
        const response = await request(current, {
          redirect: 'error',
          signal: AbortSignal.timeout(timeout),
        });
        if (response.status !== 200) {
          await response.body?.cancel();
          throw new Error(`HTTP ${response.status}`);
        }
        const chunks = [];
        for await (const chunk of response.body) {
          remaining -= chunk.length;
          if (remaining < 0) {
            throw new Error('Sitemap byte limit reached');
          }
          chunks.push(chunk);
        }
        const xml = new TextDecoder('utf-8', { fatal: true }).decode(
          Buffer.concat(chunks),
        );
        const { index, locations } = parse(xml);
        record.count = locations.length;
        if (index && current !== url) {
          throw new Error('Nested sitemap index');
        }
        for (const [position, value] of locations.entries()) {
          if (++entries > 10_000) {
            yield { error: 'Sitemap entry limit reached' };
            return;
          }
          let target;
          try {
            target = address(value, origin);
          } catch {
            yield {
              error: `${redactUrls(current)}: invalid or out-of-scope loc at entry ${position + 1}`,
            };
            continue;
          }
          if (index) {
            if (target === url) {
              yield { error: 'Sitemap index references itself' };
            } else if (!seen.has(target)) {
              seen.add(target);
              pending.push(target);
            }
            continue;
          }
          const listing = {
            sitemap: current,
            position: position + 1,
            loc: value,
          };
          pages.add(target);
          if (pages.size > 100) {
            yield { error: 'Sitemap page limit reached' };
            return;
          }
          yield { id: target, url: target, listing };
        }
      } catch (error) {
        record.error = error.message;
        yield { error: `${redactUrls(current)}: ${error.message}` };
      }
    }
  }
  return { scope, discover };
}

async function runPage(arguments_, deadline) {
  const isWindows = process.platform === 'win32';
  const child = spawn(
    process.execPath,
    [path.join(import.meta.dirname, 'website-cli.mjs'), ...arguments_],
    { stdio: 'inherit', detached: !isWindows },
  );
  let isTimedOut = false;
  const timer = setTimeout(
    () => {
      isTimedOut = true;
      process.stderr.write('Batch deadline reached during page check\n');
      if (isWindows) {
        spawnSync('taskkill', ['/pid', String(child.pid), '/T', '/F'], {
          timeout: 5000,
        });
        child.kill('SIGKILL');
      } else {
        try {
          process.kill(-child.pid, 'SIGKILL');
        } catch (error) {
          if (error.code !== 'ESRCH') {
            process.stderr.write(`${error.message}\n`);
            child.kill('SIGKILL');
          }
        }
      }
    },
    Math.max(1, deadline - Date.now()),
  );
  try {
    const [code] = await once(child, 'close');
    return !isTimedOut && [0, 1].includes(code) ? code : 2;
  } finally {
    clearTimeout(timer);
  }
}

export function auditSitemap(values, timeout) {
  if (!values.lint || !values.config) {
    throw new Error('Sitemap audits require --lint and --config');
  }
  const replay = values['replay-batch'];
  const output = path.resolve(replay ?? values.output);
  const inventory = replay ? undefined : sitemapInventory(values.sitemap);
  const options = Object.entries(values).flatMap(([key, value]) =>
    ['sitemap', 'replay-batch', 'output'].includes(key)
      ? []
      : [value].flat().map((item) => `--${key}=${item}`),
  );
  if (inventory) {
    inventory.retrieve = (entry, folder, deadline) =>
      runPage([entry.url, '--output', folder, ...options], deadline);
  }
  return runBatch(
    output,
    inventory,
    (_manifest, folder, deadline) =>
      runPage(['--replay', folder, ...options], deadline),
    {
      format: 'website',
      identity: (manifest) => manifest.requestedUrl,
      unit: 'pages',
      timeout,
    },
  );
}
