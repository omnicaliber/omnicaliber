import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { after, test } from 'node:test';
import { captureWebsite } from '../src/website.mjs';

const png = Buffer.from(
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+a9uoAAAAASUVORK5CYII=',
  'base64',
);
const root = await mkdtemp(path.join(os.tmpdir(), 'lint-website-'));
// omnicaliber/no-em-dash defaults to warning, which does not gate the run; raise it to error
// so a captured em dash fails the lint and exercises exit-status propagation.
const lintConfig = path.join(root, 'omnicaliber.json');
await writeFile(
  lintConfig,
  JSON.stringify({
    rules: { 'omnicaliber/no-em-dash': { enabled: true, severity: 'error' } },
  }),
);
const websitePolicy = path.join(root, 'website-policy.json');
await writeFile(
  websitePolicy,
  JSON.stringify({
    rules: { 'omnicaliber/no-em-dash': { enabled: true, severity: 'error' } },
  }),
);
const server = createServer((request, response) => {
  if (request.url === '/icon.svg') {
    response
      .writeHead(200, { 'content-type': 'image/svg+xml' })
      .end(
        '<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20"><rect id="logo" width="20" height="20" fill="red"/></svg>',
      );
    return;
  }
  if (request.url === '/fragment') {
    response
      .writeHead(200, { 'content-type': 'text/html' })
      .end('<img src="/icon.svg#logo" alt="Logo">');
    return;
  }
  if (request.url === '/lazy') {
    response
      .writeHead(200, { 'content-type': 'text/html' })
      .end(
        '<p>Visible content</p><img loading="lazy" src="/offscreen.png" style="position:absolute;top:100000px">',
      );
    return;
  }
  if (request.url === '/redirect') {
    response.writeHead(302, { location: '/nested/page' }).end();
  } else if (request.url === '/image-redirect') {
    response.writeHead(302, { location: '/nested/relative.png' }).end();
  } else if (request.url.endsWith('.png')) {
    response.writeHead(200, { 'content-type': 'image/png' }).end(png);
  } else if (request.url === '/broken') {
    response
      .writeHead(200, { 'content-type': 'text/html' })
      .end('<img src="/missing">');
  } else if (request.url === '/missing') {
    response.writeHead(404).end('missing');
  } else {
    response
      .writeHead(200, { 'content-type': 'text/html; charset=utf-8' })
      .end(`<!doctype html>
        <html><head><title>Capture fixture</title><link rel="icon" href="data:,"></head>
        <body><p>Original text</p><img src="/image-redirect" alt="redirect"><img src="relative.png" alt="relative">
        <img src="fallback.png" srcset="selected.png 1x, unused.png 2x" alt="responsive">
        <div style="width:20px;height:20px;background-image:url(background.png)"></div>
        <script>addEventListener('load', () => setTimeout(() => {
          const p = document.createElement('p'); p.id = 'ready';
          p.textContent = 'JavaScript inserted — text'; document.body.append(p);
          const image = document.createElement('img'); image.src = 'dynamic.png';
          document.body.append(image);
        }, 100));</script></body></html>`);
  }
});
await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
const origin = `http://127.0.0.1:${server.address().port}`;
after(async () => {
  await new Promise((resolve, reject) =>
    server.close((error) => (error ? reject(error) : resolve())),
  );
  await rm(root, { recursive: true, force: true });
});

test('captures one rendered state with redirected, responsive, CSS and JS images', async () => {
  const output = path.join(root, 'rendered');
  const manifest = await captureWebsite({
    url: `${origin}/redirect`,
    output,
    readySelector: '#ready',
  });
  assert.equal(manifest.complete, true, manifest.errors.join('\n'));
  assert.equal(manifest.finalUrl, `${origin}/nested/page`);
  const source = await readFile(path.join(output, 'source.html'), 'utf8');
  const rendered = await readFile(path.join(output, 'rendered.html'), 'utf8');
  assert.ok(!source.includes('<p id="ready">'));
  assert.ok(rendered.includes('<p id="ready">JavaScript inserted — text</p>'));
  for (const file of [
    'relative.png',
    'selected.png',
    'background.png',
    'dynamic.png',
  ]) {
    const image = manifest.images.find(
      (entry) => entry.url === `${origin}/nested/${file}`,
    );
    assert.ok(image?.path, file);
    assert.deepEqual(await readFile(path.join(output, image.path)), png);
  }
  assert.ok(
    manifest.images.every((image) => !image.url.endsWith('unused.png')),
  );
  const elements = JSON.parse(
    await readFile(path.join(output, 'elements.json'), 'utf8'),
  );
  assert.ok(
    elements.elements.some(
      (element) => element.attributes.id === 'ready' && element.rect.height > 0,
    ),
  );
  const screenshot = await readFile(path.join(output, 'page.png'));
  assert.equal(screenshot.readUInt32BE(16), 1280);
  assert.equal(screenshot.readUInt32BE(20), 720);
  assert.ok(
    manifest.artifacts.every((artifact) =>
      /^[a-f0-9]{64}$/.test(artifact.sha256),
    ),
  );
  const executable = process.env.OMNICALIBER_BIN;
  if (!executable) {
    return;
  }
  {
    const status = await new Promise((resolve, reject) => {
      const child = spawn(
        executable,
        [
          'check',
          '--config',
          lintConfig,
          '--rule',
          'omnicaliber/no-em-dash',
          '--',
          path.join(output, 'rendered.html'),
        ],
        { stdio: 'pipe' },
      );
      child.on('error', reject);
      child.on('exit', resolve);
    });
    assert.equal(
      status,
      1,
      'saved rendered HTML must trigger the Rust prose rule',
    );
  }
});

test('static mode keeps response evidence and does not execute scripts', async () => {
  const output = path.join(root, 'static');
  const manifest = await captureWebsite({
    url: `${origin}/nested/page`,
    output,
    mode: 'static',
  });
  assert.equal(manifest.complete, true, manifest.errors.join('\n'));
  assert.ok(
    manifest.artifacts.some((artifact) => artifact.path === 'source.html'),
  );
  assert.ok(
    manifest.artifacts.every((artifact) => artifact.path !== 'rendered.html'),
  );
  assert.ok(
    manifest.images.every((image) => !image.url.endsWith('dynamic.png')),
  );
  await assert.rejects(captureWebsite({ url: origin, output }), /EEXIST/);
});

test('missing resources and readiness timeouts persist incomplete manifests', async () => {
  const broken = await captureWebsite({
    url: `${origin}/broken`,
    output: path.join(root, 'broken'),
  });
  assert.equal(broken.complete, false);
  assert.ok(broken.errors.some((error) => error.includes('404')));
  const output = path.join(root, 'timeout');
  const timeout = await captureWebsite({
    url: origin,
    output,
    readySelector: '#never',
    timeout: 1500,
  });
  assert.equal(timeout.complete, false);
  assert.ok(timeout.errors.length > 0);
  const saved = JSON.parse(
    await readFile(path.join(output, 'manifest.json'), 'utf8'),
  );
  assert.equal(saved.complete, false);
});

test('invalid URLs and capture options fail before creating output', async () => {
  for (const url of ['file:///etc/passwd', 'https://user:secret@example.com']) {
    await assert.rejects(
      captureWebsite({ url, output: path.join(root, 'invalid') }),
      /HTTP/,
    );
  }
  await assert.rejects(
    captureWebsite({
      url: origin,
      output: path.join(root, 'invalid'),
      width: 0,
    }),
    /width/,
  );
});

async function run(arguments_) {
  return new Promise((resolve, reject) => {
    const child = spawn(
      process.execPath,
      ['src/website-cli.mjs', ...arguments_],
      {
        stdio: 'pipe',
      },
    );
    let stderr = '';
    child.stderr.on('data', (data) => {
      stderr += data;
    });
    child.on('error', reject);
    child.on('exit', (code) => resolve({ code, stderr }));
  });
}

test('CLI propagates lint findings and incomplete capture exit status', async () => {
  const broken = await run([
    `${origin}/broken`,
    '--output',
    path.join(root, 'cli-broken'),
  ]);
  assert.equal(broken.code, 2, broken.stderr);
  if (!process.env.OMNICALIBER_BIN) {
    return;
  }
  {
    const result = await run([
      origin,
      '--output',
      path.join(root, 'cli-lint'),
      '--ready-selector',
      '#ready',
      '--lint',
      process.env.OMNICALIBER_BIN,
      '--config',
      websitePolicy,
      '--rule',
      'omnicaliber/no-em-dash',
    ]);
    assert.equal(result.code, 1, result.stderr);
  }
});

test('offscreen lazy images do not prevent rendered evidence capture', async () => {
  const output = path.join(root, 'lazy');
  const manifest = await captureWebsite({
    url: `${origin}/lazy`,
    output,
    timeout: 3000,
  });
  assert.equal(manifest.complete, false);
  assert.ok(
    manifest.artifacts.some((artifact) => artifact.path === 'page.png'),
  );
  assert.ok(
    manifest.artifacts.some((artifact) => artifact.path === 'rendered.html'),
  );
  assert.ok(
    manifest.errors.some((error) =>
      error.includes('Image reference not captured:'),
    ),
  );
  assert.ok(
    manifest.errors.every((error) => !error.includes('Capture exceeded')),
  );
});

test('image fragments preserve provenance without blocking capture', async () => {
  const manifest = await captureWebsite({
    url: `${origin}/fragment`,
    output: path.join(root, 'fragment'),
  });
  assert.equal(manifest.complete, true, manifest.errors.join('\n'));
  assert.ok(
    manifest.images.some(
      (image) => image.path && image.url === `${origin}/icon.svg`,
    ),
  );
  assert.equal(manifest.imageReferences[0].url, `${origin}/icon.svg#logo`);
});
