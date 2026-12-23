import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { after, test } from 'node:test';
import { chromium } from 'playwright';
import { captureImageAlts } from '../src/image-alt.mjs';
import { captureWebsite } from '../src/website.mjs';

const axeModule = path.resolve(
  import.meta.dirname,
  '../plugins/axe-core/index.mjs',
);
const axeManifest = path.resolve(
  import.meta.dirname,
  '../plugins/axe-core/plugin.json',
);
function axeSelection(rules, exclude = []) {
  return {
    id: 'axe-core',
    version: '0.1.0',
    module: axeModule,
    rules: Object.fromEntries(
      rules.map((id) => [`axe-core/${id}`, { exclude }]),
    ),
  };
}

const root = await mkdtemp(
  path.join(os.tmpdir(), 'omnicaliber-accessibility-'),
);
const examples = new Map(
  await Promise.all(
    [
      'mixed.html',
      'clean.html',
      'review.html',
      'unrelated-alt.html',
      'functional-alt.html',
      'notebook.svg',
    ].map(async (file) => [
      file,
      await readFile(
        new URL(`../../examples/live-website/${file}`, import.meta.url),
      ),
    ]),
  ),
);
const server = createServer((request, response) => {
  const example = examples.get(request.url.slice(1));
  if (example) {
    response
      .writeHead(200, {
        'content-type': request.url.endsWith('.svg')
          ? 'image/svg+xml'
          : 'text/html; charset=utf-8',
      })
      .end(example);
    return;
  }
  if (request.url === '/missing') {
    response.writeHead(404).end('missing');
    return;
  }
  const pages = {
    '/article': '<main><h1>Article</h1><p>Readable article text.</p></main>',
    '/form':
      '<main><h1>Order</h1><label>Email <input type="email"></label><button id="buy" data-note="Ω"></button><p style="color:#aaa;background:white">Low contrast text</p></main>',
    '/components': `<div id="host"></div><iframe src="/frame" title="Child"></iframe><button id="excluded"></button><button hidden></button><script>document.querySelector('#host').attachShadow({mode:'open'}).innerHTML='<button id="shadow"></button>';</script>`,
    '/frame': '<button id="frame-button"></button><p>Read — this.</p>',
    '/warning': '<h1>Outside landmarks</h1>',
    '/truncated': `<button data-long="${'x'.repeat(1000)}"></button>`,
    '/delay': `<script>setTimeout(() => { const button = document.createElement('button'); button.id = 'ready'; button.style.cssText = 'width:40px;height:40px'; document.body.append(button); }, 150);</script>`,
    '/broken': '<button></button><img src="/missing"><p>Read — this.</p>',
    '/changing':
      '<button></button><script>setInterval(() => document.body.dataset.tick = Date.now(), 5)</script>',
    '/review':
      '<p style="background:linear-gradient(white, black);color:#888">Gradient text needs review</p>',
  };
  response
    .writeHead(200, { 'content-type': 'text/html; charset=utf-8' })
    .end(
      `<!doctype html><html lang="en"><head><title>Fixture</title><link rel="icon" href="data:,"></head><body>${pages[request.url] ?? ''}</body></html>`,
    );
});
await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
const origin = `http://127.0.0.1:${server.address().port}`;
after(async () => {
  await new Promise((resolve) => server.close(resolve));
  await rm(root, { recursive: true, force: true });
});

async function capture(route, options = {}) {
  const output = path.join(root, `${route.slice(1)}-${crypto.randomUUID()}`);
  const manifest = await captureWebsite({
    url: origin + route,
    output,
    ...options,
    providers: [
      axeSelection(
        options.rules ?? ['button-name', 'color-contrast'],
        options.exclude,
      ),
    ],
  });
  const report = JSON.parse(
    await readFile(path.join(output, 'providers/axe-core/report.json'), 'utf8'),
  );
  if (process.env.ACCESSIBILITY_EVALUATE) {
    const measurement = {
      page: route,
      browser: manifest.browser,
      analyzer: manifest.providers[0].details.analyzer,
      scanMs:
        Date.parse(manifest.providers[0].details.finishedAt) -
        Date.parse(manifest.providers[0].details.startedAt),
      findings: report.artifacts[0].findings.length,
      outcomes: report.artifacts[0].outcomes.length,
      associations: manifest.providers[0].details.results
        .flatMap((record) => record.associations)
        .map((association) => association.dom),
    };
    process.stdout.write(`${JSON.stringify(measurement)}\n`);
  }
  return { output, manifest, report, artifact: report.artifacts[0] };
}

test('retains accessible-name and contrast violations with exact analyzer JSON evidence', async () => {
  const { output, manifest, report, artifact } = await capture('/form');
  assert.equal(manifest.complete, true, manifest.errors.join('\n'));
  assert.equal(
    report.gate,
    'error',
    JSON.stringify({
      outcomes: artifact.outcomes,
      failures: artifact.failures,
      observation: manifest.providers[0].details.observation,
    }),
  );
  assert.deepEqual(
    artifact.findings.map((finding) => finding.rule_id),
    ['axe-core/button-name', 'axe-core/color-contrast'],
  );
  for (const finding of artifact.findings) {
    const fragment = finding.fragments[0];
    const bytes = await readFile(path.join(output, fragment.path));
    assert.equal(
      fragment.evidence.representation.original.digest,
      createHash('sha256').update(bytes).digest('hex'),
    );
    assert.equal(
      fragment.evidence.representation.original.byte_length,
      bytes.length,
    );
    const node = JSON.parse(
      bytes.subarray(fragment.span.start, fragment.span.end),
    );
    assert.equal(fragment.excerpt, JSON.stringify(node));
    assert.equal(finding.confidence, null);
    assert.equal(finding.severity, 'error');
    assert.match(finding.message, /https:\/\/dequeuniversity/);
  }
  assert.ok(
    manifest.providers[0].details.results.every((record) =>
      record.associations.every(
        (association) => association.dom === 'matching_observation',
      ),
    ),
  );
  const elementData = JSON.parse(
    await readFile(path.join(output, 'elements.json'), 'utf8'),
  );
  const button = manifest.providers[0].details.results[0].associations[0];
  assert.equal(elementData.elements[button.elementIndex].attributes.id, 'buy');
  assert.equal(button.screenshot, 'overview_only');
});

test('waits for JavaScript readiness and preserves results beside unknown rules', async () => {
  const { manifest, report, artifact } = await capture('/delay', {
    readySelector: '#ready',
    rules: ['button-name', 'unknown-rule'],
  });
  assert.equal(manifest.complete, true);
  assert.equal(report.gate, 'error');
  assert.equal(report.completion, 'partial');
  assert.equal(artifact.findings.length, 1);
  assert.deepEqual(artifact.completed, ['axe-core/button-name']);
  assert.match(artifact.failures[0].message, /Unknown axe rule/);
});

test('keeps frame exclusions and shadow evidence limits distinct from analyzer completion', async () => {
  const { manifest, artifact } = await capture('/components', {
    rules: ['button-name'],
    exclude: ['#excluded'],
  });
  assert.equal(manifest.providers[0].details.execution, 'complete');
  assert.equal(artifact.findings.length, 1);
  assert.match(artifact.findings[0].fragments[0].excerpt, /shadow/);
  assert.deepEqual(manifest.providers[0].details.framesExcluded, [
    `${origin}/frame`,
  ]);
  assert.equal(
    manifest.providers[0].details.results[0].associations[0].dom,
    'unavailable',
  );
  assert.equal(manifest.providers[0].details.evidenceComplete, false);
});

test('retains manual-review outcomes without turning them into violations', async () => {
  const { report, artifact } = await capture('/review', {
    rules: ['color-contrast'],
  });
  assert.equal(report.gate, 'error');
  assert.equal(artifact.findings.length, 0);
  assert.equal(artifact.outcomes[0].rule, 'axe-core/color-contrast');
  assert.equal(artifact.outcomes[0].status, 'inconclusive');
});

test('preserves violations beside capture failure and observed state changes', async () => {
  for (const route of ['/broken', '/changing']) {
    const { manifest, report, artifact } = await capture(route, {
      rules: ['button-name'],
    });
    assert.equal(report.gate, 'error');
    assert.equal(artifact.findings.length, 1);
    if (route === '/broken') {
      assert.equal(manifest.complete, false);
      assert.ok(
        artifact.failures.some(
          (failure) => failure.extension === 'website/capture',
        ),
      );
    } else {
      assert.equal(manifest.complete, true);
      assert.ok(manifest.providers[0].details.observation.mutations > 0);
      assert.ok(
        artifact.outcomes.some(
          (outcome) => outcome.rule === 'axe-core/observation',
        ),
      );
    }
  }
});

test('clean selected checks retain coverage without conformance or invented findings', async () => {
  const { report, artifact } = await capture('/article');
  assert.equal(report.gate, 'clean');
  assert.deepEqual(artifact.findings, []);
  const evaluation = artifact.inputs['axe-core/button-name'].page.evaluation;
  assert.deepEqual(evaluation.coverage[0].inapplicable, ['button-name']);
  assert.equal(evaluation.conformance, 'not assessed');
  assert.equal(evaluation.baselines, 'unsupported');
});

test('rejects static selection and records readiness failure as unexecuted analysis', async () => {
  await assert.rejects(
    capture('/article', { mode: 'static' }),
    /require rendered mode/,
  );
  const { manifest, report, artifact } = await capture('/article', {
    readySelector: '#never',
    timeout: 1000,
  });
  assert.equal(manifest.complete, false);
  assert.equal(report.gate, 'error');
  assert.equal(manifest.providers[0].details.execution, 'not_started');
  assert.deepEqual(artifact.completed, []);
});

test('CLI combines findings, manual review, and capture errors with exit precedence', {
  skip: !process.env.OMNICALIBER_BIN,
}, async () => {
  for (const [route, status] of [
    ['/frame', 1],
    ['/form', 2],
    ['/article', 0],
    ['/review', 2],
    ['/broken', 2],
  ]) {
    const output = path.join(root, `cli-${route.slice(1)}`);
    const result = await runCli([
      origin + route,
      '--output',
      output,
      '--rule',
      'axe-core/button-name',
      '--rule',
      'axe-core/color-contrast',
    ]);
    assert.equal(result.code, status, result.stderr);
    const report = JSON.parse(
      await readFile(
        path.join(output, 'providers/axe-core/report.json'),
        'utf8',
      ),
    );
    assert.equal(report.version, 4);
  }
});

test('retains raw findings when serialized node HTML cannot be associated', async () => {
  const { manifest, artifact, report } = await capture('/truncated', {
    rules: ['button-name'],
  });
  assert.equal(report.gate, 'findings');
  assert.equal(artifact.findings.length, 1);
  assert.equal(manifest.providers[0].details.evidenceComplete, false);
  assert.equal(
    manifest.providers[0].details.results[0].associations[0].dom,
    'unavailable',
  );
  assert.match(
    manifest.providers[0].details.results[0].associations[0].reason,
    /truncated/,
  );
});

test('retains moderate-impact findings without failing the severity gate', async () => {
  const { report, artifact } = await capture('/warning', {
    rules: ['region'],
  });
  assert.equal(report.gate, 'clean');
  assert.equal(artifact.findings.length, 1);
  assert.equal(artifact.findings[0].severity, 'warning');
  assert.equal(artifact.findings[0].confidence, null);
});

async function runCli(arguments_, environment = process.env) {
  if (!arguments_.includes('--lint')) {
    arguments_ = [
      ...arguments_,
      '--lint',
      process.env.OMNICALIBER_BIN,
      '--config',
      path.resolve(
        import.meta.dirname,
        '../../examples/live-website/website.json',
      ),
    ];
  }
  return new Promise((resolve, reject) => {
    const child = spawn(
      process.execPath,
      [
        path.resolve(import.meta.dirname, '../src/website-cli.mjs'),
        ...arguments_,
      ],
      { env: environment },
    );
    let stdout = '';
    let stderr = '';
    child.stdout.on('data', (data) => {
      stdout += data;
    });
    child.stderr.on('data', (data) => {
      stderr += data;
    });
    child.on('error', reject);
    child.on('exit', (code) => resolve({ code, stdout, stderr }));
  });
}

test('runs Rust lint beside browser findings but prevents it after capture failure', {
  skip: !process.env.OMNICALIBER_BIN,
}, async () => {
  const config = path.join(root, 'rust-rules.json');
  await writeFile(
    config,
    JSON.stringify({
      plugins: [{ manifest: axeManifest, version: '0.1.0' }],
      rules: {
        'omnicaliber/no-em-dash': { enabled: true, severity: 'error' },
        'axe-core/button-name': {},
      },
    }),
  );
  for (const route of ['/frame', '/broken']) {
    const output = path.join(root, `mixed-${route.slice(1)}`);
    const result = await runCli([
      origin + route,
      '--output',
      output,
      '--rule',
      'axe-core/button-name',

      '--lint',
      process.env.OMNICALIBER_BIN,
      '--config',
      config,
      '--rule',
      'omnicaliber/no-em-dash',
    ]);
    assert.equal(result.code, route === '/frame' ? 1 : 2, result.stderr);
    const report = JSON.parse(
      await readFile(
        path.join(output, 'providers/axe-core/report.json'),
        'utf8',
      ),
    );
    assert.equal(report.artifacts[0].findings.length, 1);
    assert.equal(
      (result.stdout + result.stderr).includes('omnicaliber/no-em-dash'),
      route === '/frame',
    );
  }
});

test('runnable examples combine accessibility and hydrated prose checks', {
  skip: !process.env.OMNICALIBER_BIN,
}, async () => {
  for (const [page, expected] of [
    ['mixed', 1],
    ['clean', 0],
    ['review', 2],
  ]) {
    const output = path.join(root, `example-${page}`);
    const result = await runCli([
      `${origin}/${page}.html`,
      '--output',
      output,
      '--ready-selector',
      '#ready',
      '--lint',
      process.env.OMNICALIBER_BIN,
      '--config',
      path.resolve(
        import.meta.dirname,
        '../../examples/live-website/website.json',
      ),
    ]);
    assert.equal(result.code, expected, result.stdout + result.stderr);
    const text = result.stdout + result.stderr;
    assert.equal(
      text.includes('omnicaliber/no-em-dash'),
      page !== 'clean',
      text,
    );
    if (page !== 'mixed') {
      continue;
    }
    {
      assert.ok(text.includes('omnicaliber/repeated-sentence'), text);
      assert.ok(text.includes('omnicaliber/html-placeholder-link'), text);
      const report = JSON.parse(
        await readFile(
          path.join(output, 'providers/axe-core/report.json'),
          'utf8',
        ),
      );
      assert.ok(
        report.artifacts[0].findings.some(
          (finding) => finding.rule_id === 'axe-core/image-alt',
        ),
      );
    }
  }
});

test('semantic captures pair each description with displayed pixels and context', async () => {
  for (const page of ['clean', 'unrelated-alt', 'functional-alt', 'mixed']) {
    const { output, manifest, report } = await capture(`/${page}.html`, {
      readySelector: '#ready',
      analyses: ['image-alt'],
      rules: ['image-alt'],
    });
    assert.equal(manifest.complete, true, JSON.stringify(manifest.errors));
    const pairs = JSON.parse(
      await readFile(path.join(output, 'image-alt-contexts.json'), 'utf8'),
    );
    assert.equal(pairs.records.length, 1);
    const record = pairs.records[0];
    if (page === 'mixed') {
      assert.equal(record.status, 'omitted');
      assert.equal(record.alt, null);
      assert.equal(report.artifacts[0].findings.length, 1);
      continue;
    }
    {
      assert.equal(record.status, 'ready', JSON.stringify(record));
      assert.equal(
        report.artifacts[0].findings.length,
        0,
        'axe presence check accepts unrelated text',
      );
      assert.equal(record.context.heading, 'Trail notebook');
      assert.ok(record.context.nearbyText.includes('Our pocket notebook.'));
      const pixels = await readFile(path.join(output, record.image));
      const artifact = manifest.artifacts.find(
        (item) => item.path === record.image,
      );
      assert.equal(
        artifact.sha256,
        createHash('sha256').update(pixels).digest('hex'),
      );
      assert.equal(
        record.alt,
        {
          clean: 'A red notebook with a black elastic strap.',
          'unrelated-alt': 'A lighthouse beside the ocean.',
          'functional-alt': 'View notebook details',
        }[page],
      );
    }
  }
});

test('interrupted semantic capture retains completed pairs and unfinished targets', async () => {
  const browser = await chromium.launch({ headless: true });
  try {
    const page = await browser.newPage();
    await page.goto(`${origin}/clean.html`);
    await page.locator('#ready').waitFor();
    await page.evaluate(async () => {
      const image = globalThis.document.querySelector('img');
      const clone = image.cloneNode();
      image.after(clone);
      await clone.decode();
    });
    const saved = new Map();
    await captureImageAlts(page, async (file, bytes) => {
      saved.set(file, bytes);
      if (file === 'images/alt-0.png') {
        await page.close();
      }
    });
    const pairs = JSON.parse(saved.get('image-alt-contexts.json'));
    assert.equal(pairs.records[0].status, 'ready');
    assert.equal(pairs.records[1].status, 'inconclusive');
    assert.ok(pairs.errors.length > 0);
    assert.ok(saved.has('images/alt-0.png'));
  } finally {
    await browser.close();
  }
});

test('ordinary rule selection discovers contextual captures from configuration', {
  skip: !process.env.OMNICALIBER_BIN,
}, async () => {
  const config = path.resolve(
    import.meta.dirname,
    '../../examples/live-website/website-semantic.json',
  );
  const environment = { ...process.env, OPENROUTER_API_KEY: 'test-key' };
  const output = path.join(root, 'configured-semantic');
  const result = await runCli(
    [
      `${origin}/mixed.html`,
      '--output',
      output,
      '--ready-selector',
      '#ready',
      '--lint',
      process.env.OMNICALIBER_BIN,
      '--config',
      config,
    ],
    environment,
  );
  assert.equal(result.code, 1, result.stdout + result.stderr);
  const pairs = JSON.parse(
    await readFile(path.join(output, 'image-alt-contexts.json'), 'utf8'),
  );
  assert.equal(pairs.records[0].status, 'omitted');
  assert.ok(
    (result.stdout + result.stderr).includes('omnicaliber/repeated-sentence'),
  );
  const selected = await runCli(
    [
      `${origin}/mixed.html`,
      '--output',
      path.join(root, 'selected-semantic'),
      '--ready-selector',
      '#ready',
      '--lint',
      process.env.OMNICALIBER_BIN,
      '--config',
      config,
      '--rule',
      'omnicaliber/image-alt-decision-model',
    ],
    environment,
  );
  assert.equal(selected.code, 0, selected.stdout + selected.stderr);
  assert.ok(
    !selected.stdout.includes('omnicaliber/no-em-dash'),
    'explicit selection excludes the prose checks',
  );
});

test('provider failures preserve another scanner findings and capture evidence', async () => {
  const module = path.join(root, 'failing-provider.mjs');
  await writeFile(
    module,
    `export function createProvider() { return {
    analyze() { throw new Error('scanner unavailable'); },
    finish() { throw new Error('no scanner result'); }
  }; }`,
  );
  const output = path.join(root, 'multiple-providers');
  const manifest = await captureWebsite({
    url: `${origin}/frame`,
    output,
    providers: [
      {
        id: 'failing',
        version: '1.0.0',
        module,
        rules: { 'failing/check': {} },
      },
      axeSelection(['button-name']),
    ],
  });
  assert.equal(manifest.complete, true);
  assert.deepEqual(
    manifest.providers.map((provider) => provider.gate),
    ['error', 'findings'],
  );
  const failed = JSON.parse(
    await readFile(path.join(output, 'providers/failing/report.json'), 'utf8'),
  );
  assert.ok(
    failed.artifacts
      .flatMap((artifact) => artifact.failures)
      .some((failure) => failure.message === 'scanner unavailable'),
  );
  const successful = JSON.parse(
    await readFile(path.join(output, 'providers/axe-core/report.json'), 'utf8'),
  );
  assert.equal(
    successful.artifacts[0].findings[0].rule_id,
    'axe-core/button-name',
  );
});

test('unknown qualified rules fail before output or browser navigation', {
  skip: !process.env.OMNICALIBER_BIN,
}, async () => {
  const output = path.join(root, 'unknown-rule');
  const result = await runCli([
    `${origin}/frame`,
    '--output',
    output,
    '--rule',
    'axe-core/not-a-rule',
  ]);
  assert.equal(result.code, 2);
  assert.match(result.stderr, /not enabled|unknown/);
  await assert.rejects(readFile(path.join(output, 'manifest.json')), {
    code: 'ENOENT',
  });
});

test('generic provider deadlines revoke late writes and isolate report namespaces', async () => {
  const { BrowserProviders } = await import('../src/browser-providers.mjs');
  const module = path.join(root, 'deadline-provider.mjs');
  await writeFile(
    module,
    `export function createProvider({rules}) {
    const [id] = Object.keys(rules);
    const options = rules[id];
    return {
      async analyze({save, page}) {
        if (options.hang) {
          page.lateWrite = save;
          await new Promise(() => {});
        }
        await save('report.json', 'raw', 'raw');
      },
      async finish() {
        if (options.hangFinish) { await new Promise(() => {}); }
        return {report: {version: 4, completion:'complete', gate:'clean', artifacts:[{
          selected:[id], completed: options.hang ? [] : [id], findings:[], failures:[], outcomes:[]
        }]}};
      }
    };
  }`,
  );
  const selections = ['vendor.scanner', 'vendor', 'vendor-raw', '.'].map(
    (id, index) => ({
      id,
      version: '1.0.0',
      module,
      rules: {
        [`${id}/check`]: { hang: index === 0, hangFinish: index === 2 },
      },
    }),
  );
  const host = await BrowserProviders.load(selections, 30);
  const page = {};
  const files = new Map();
  const save = async (file, bytes) => {
    assert.ok(!files.has(file), `duplicate artifact ${file}`);
    files.set(file, bytes);
    return { path: file };
  };
  await host.prepare(page);
  await host.analyze({ page, save });
  await assert.rejects(
    page.lateWrite('late.json', 'late', 'raw'),
    /analysis has ended/,
  );
  const summaries = await host.finish(
    { requestedUrl: 'https://example.com', complete: true, errors: [] },
    save,
  );
  assert.deepEqual(
    summaries.map((result) => result.gate),
    ['error', 'clean', 'error', 'clean'],
  );
  assert.ok(files.has('providers/vendor/raw/report.json'));
  assert.ok(files.has('providers/vendor/report.json'));
  assert.ok(files.has('providers/%2E/report.json'));
  assert.ok(
    summaries[0].failures.some((failure) => /exceeded/.test(failure.message)),
  );
  const failedWrites = await host.finish(
    { requestedUrl: 'https://example.com', complete: true, errors: [] },
    async () => {
      throw new Error('disk unavailable');
    },
  );
  assert.equal(failedWrites.length, 4);
  assert.ok(
    failedWrites.every(
      (result) => result.gate === 'error' && result.report === null,
    ),
  );
});

test('malformed provider entries retain valid findings and cannot stop finalization', async () => {
  const { BrowserProviders } = await import('../src/browser-providers.mjs');
  const module = path.join(root, 'malformed-provider.mjs');
  await writeFile(
    module,
    `export function createProvider({rules}) {
    const [id] = Object.keys(rules);
    return {analyze() {}, finish() {return {report:{version:4, completion:'complete', gate:'clean', artifacts:[{
      selected:[id], completed:[id], findings:[null, {rule_id:id, severity:'error', accepted:false}],
      failures:[], outcomes:[null, {rule:id,input:'page',target:'page',status:'failed',reason:'failed'}]
    }]}};}};
  }`,
  );
  const host = await BrowserProviders.load([
    {
      id: 'malformed',
      version: '1.0.0',
      module,
      rules: { 'malformed/check': {} },
    },
  ]);
  await host.prepare({});
  await host.analyze({ page: {}, save: async () => {} });
  let report;
  const summaries = await host.finish(
    { requestedUrl: 'https://example.com', complete: true, errors: [] },
    async (file, bytes) => {
      report = JSON.parse(bytes);
      return { path: file };
    },
  );
  assert.equal(summaries[0].gate, 'error');
  assert.equal(report.artifacts[0].findings.length, 1);
  assert.equal(report.artifacts[0].failures.length, 2);
  assert.equal(report.artifacts[0].outcomes[0].status, 'failed');
});

test('configured severities replace provider severities before the gate', async () => {
  const { BrowserProviders } = await import('../src/browser-providers.mjs');
  const module = path.join(root, 'severity-provider.mjs');
  await writeFile(
    module,
    `export function createProvider({rules}) {
    const [id] = Object.keys(rules);
    return {analyze() {}, finish() {return {report:{version:4, completion:'complete', gate:'findings', artifacts:[{
      selected:[id], completed:[id], findings:[{rule_id:id, severity:'error', accepted:false}],
      failures:[], outcomes:[]
    }]}};}};
  }`,
  );
  const gate = async (severities) => {
    const host = await BrowserProviders.load([
      {
        id: 'vendor',
        version: '1.0.0',
        module,
        rules: { 'vendor/check': {} },
        severities,
      },
    ]);
    await host.prepare({});
    await host.analyze({ page: {}, save: async () => {} });
    const [summary] = await host.finish(
      { requestedUrl: 'https://example.com', complete: true, errors: [] },
      async (file) => ({ path: file }),
    );
    return summary.gate;
  };
  assert.equal(await gate({}), 'findings');
  assert.equal(await gate({ 'vendor/check': 'warning' }), 'clean');
});

test('optional axe package manifest matches the pinned engine exports', async () => {
  const { default: axe } = await import('axe-core');
  const manifest = JSON.parse(await readFile(axeManifest, 'utf8'));
  const dependency = JSON.parse(
    await readFile(
      new URL('../plugins/axe-core/package.json', import.meta.url),
      'utf8',
    ),
  );
  assert.equal(axe.version, dependency.dependencies['axe-core']);
  assert.deepEqual(
    Object.keys(manifest.rules).toSorted((a, b) => a.localeCompare(b)),
    axe
      .getRules()
      .map((rule) => rule.ruleId)
      .toSorted((a, b) => a.localeCompare(b)),
  );
});
