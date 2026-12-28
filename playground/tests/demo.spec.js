import {readFileSync} from 'node:fs';
import {test, expect} from '@playwright/test';
test.beforeEach(async ({page}) => {
  await page.addInitScript(() => {
    window.fixtureTransport = callback => body => ({
      cancel: () => {},
      response: Promise.resolve().then(() => callback(body)).then(raw => {
        const {status, retry_after, body} = JSON.parse(raw);
        return {head: {status, retry_after}, body: async () => body};
      }),
    });
  });
});
test('runs the actual Wasm rule and navigates Unicode source', async ({page, context}) => {
  const requests = [];
  context.on('request', request => requests.push(request.url()));
  await page.goto('./');
  await page.locator('#examples').selectOption('markdown');
  await page.locator('.check-picker > summary').click();
  await page.locator('input[value="omnicaliber/em-dash-frequency"]').uncheck();
  await page.locator('input[value="omnicaliber/no-em-dash"]').check();
  await page.locator('#run-checks').click();
  await expect(page.locator('.finding')).toHaveCount(2);
  await page.locator('.finding').last().click();
  await expect(page.locator('mark')).toHaveText('&mdash;');
  await expect(page.locator('#version')).toContainText('Wasm');
  await expect(page.getByRole('tab', {name:'Highlighted source',exact:true})).toHaveAttribute('aria-selected','true');
  await expect(page.locator('#editor')).not.toBeVisible();
  await page.getByRole('tab', {name:'Edit source',exact:true}).click();
  await expect(page.locator('#source')).not.toBeVisible();
  await page.locator('.finding').last().click();
  await expect(page.locator('#source')).toBeVisible();
  await expect(page.locator('#editor')).not.toBeVisible();
  await page.getByRole('tab', {name:'Edit source',exact:true}).click();
  await context.setOffline(true);
  await page.locator('#editor').fill('🦀 one — two');
  await page.locator('#run-checks').click();
  await expect(page.locator('.finding')).toHaveCount(1);
  await page.locator('.finding').click();
  expect(await page.locator('#editor').evaluate(el => el.value.slice(el.selectionStart, el.selectionEnd))).toBe('—');
  expect(requests.every(url => new URL(url).origin === new URL(page.url()).origin)).toBe(true);
});
test('remote opt-in and key lifecycle', async ({page}) => {
  await page.goto('./');
  await page.locator('#examples').selectOption('markdown');
  await page.locator('#run-checks').click();
  await expect(page.locator('.finding')).toHaveCount(1);
  await page.locator('#openrouter-settings').click();
  await page.locator('#key').fill('test-session-secret');
  await page.getByRole('button',{name:'Close settings',exact:true}).click();
  await page.locator('.check-picker > summary').click();
  await page.locator('input[value="omnicaliber/unslop-decision-model"]').check();
  expect(await page.evaluate(() => ({local: {...localStorage}, session: {...sessionStorage}, hash: location.hash}))).toEqual({local: {}, session: {}, hash: ''});
  await page.reload();
  await page.locator('#openrouter-settings').click();
  await expect(page.locator('#key')).toHaveValue('');
});
test('shared decisions preserve local coverage on failure, budgets, and plans', async ({page}) => {
  await page.goto('./');
  await page.locator('#examples').selectOption('markdown');
  await page.locator('#run-checks').click();
  await expect(page.locator('.finding')).toHaveCount(1);
  const results = await page.evaluate(async () => {
    const engine = await import('./engine/engine.js'); await engine.default();
    const config = {rules: {'omnicaliber/no-em-dash': {}, 'omnicaliber/unslop-decision-model': {}}, decisions: {max_retries: 0}};
    const model = 'typesafe/jev-1.14';
    const assumptions = budget => ({source: 'test', budget_usd: budget, models: {[model]: {per_request: 0.001, input_per_million: 0, output_per_million: 0, bytes_per_token: 4, output_tokens: 0}}});
    const run = new engine.BrowserRun(); let calls = 0;
    const callback = fixtureTransport(async () => { calls++; return JSON.stringify({status: 401, body: '{}'}); });
    const failure = await run.execute('A sentence — with words.', config, assumptions(1), false, callback);
    const budget = await run.execute('A sentence — with words.', config, assumptions(0), false, callback);
    const plan = await run.execute('A sentence — with words.', config, assumptions(1), true, callback);
    run.free(); return {failure, budget, plan, calls};
  });
  expect(results.calls).toBe(1);
  expect(results.failure.findings).toHaveLength(1);
  expect(results.failure.coverage.find(c => c.rule_id === 'omnicaliber/no-em-dash').status).toBe('completed');
  expect(results.failure.coverage.find(c => c.rule_id === 'omnicaliber/unslop-decision-model').status).toBe('incomplete');
  expect(results.budget.errors.join(' ')).toContain('budget');
  expect(results.plan.coverage.find(c => c.rule_id === 'omnicaliber/unslop-decision-model').status).toBe('planned');
});
test('remote retries, glossary, malformed answers, and cancellation preserve findings', async ({page}) => {
  await page.goto('./');
  await page.locator('#examples').selectOption('markdown');
  await page.locator('#run-checks').click();
  const results = await page.evaluate(async () => {
    const engine = await import('./engine/engine.js'); await engine.default();
    const model = 'typesafe/jev-1.14';
    const assumptions = {source: 'fixture', budget_usd: 1, models: {[model]: {per_request: 0.001, input_per_million: 0, output_per_million: 0, bytes_per_token: 4, output_tokens: 0}}};
    const config = {rules: {'omnicaliber/no-em-dash': {}, 'omnicaliber/unslop-decision-model': {}}, decisions: {max_retries: 1, concurrency: 1}};
    let attempts = 0;
    const run = new engine.BrowserRun();
    const partial = await run.execute('First sentence — with a finding. Second sentence has different words.', config, assumptions, false, fixtureTransport(async body => {
      attempts++;
      if (attempts === 1) return JSON.stringify({status: 429, retry_after: 'Thu, 01 Jan 1970 00:00:00 GMT', body: '{}'});
      const {questions} = body;
      return JSON.stringify({status: 200, body: JSON.stringify({answers: Object.fromEntries(Object.keys(questions).map(id => [id, {type: 'noul', noul: attempts === 2 ? 1 : 2}]))})});
    }));
    let glossarySent = false;
    const glossary = await run.execute('A warning — appears here.', {rules: {'omnicaliber/ubiquitous-language-decision-model': {"options": {language: {glossary: 'Call reported problems findings.', threshold: 0.9}}}}}, assumptions, false, fixtureTransport(async body => {
      glossarySent = JSON.stringify(body).includes('Call reported problems findings.');
      const {questions} = body;
      return JSON.stringify({status: 200, body: JSON.stringify({answers: Object.fromEntries(Object.keys(questions).map(id => [id, {type: 'noul', noul: 1}]))})});
    }));
    const controller = new AbortController();
    let started;
    const dispatched = new Promise(resolve => { started = resolve; });
    const cancelled = run.execute('A sentence — still has local evidence.', config, assumptions, false, fixtureTransport(() => { started(); return new Promise(() => {}); }), {signal: controller.signal});
    await dispatched;
    controller.abort();
    const cancelledResult = await cancelled;
    run.free(); return {partial, attempts, glossarySent, glossary, cancelledResult};
  });
  expect(results.attempts).toBe(3);
  expect(results.partial.findings.some(f => f.rule_id === 'omnicaliber/no-em-dash')).toBe(true);
  expect(results.partial.findings.some(f => f.rule_id === 'omnicaliber/unslop-decision-model')).toBe(true);
  expect(results.partial.errors.join(' ')).toContain('invalid');
  expect(results.glossarySent).toBe(true);
  expect(results.glossary.findings.length).toBeGreaterThan(0);
  expect(results.cancelledResult.errors.join(' ')).toContain('cancelled');
  expect(results.cancelledResult.findings.some(f => f.rule_id === 'omnicaliber/no-em-dash')).toBe(true);
});
test('drag and drop rejects oversized and invalid UTF-8 files', async ({page}) => {
  await page.goto('./');
  await page.locator('#examples').selectOption('markdown');
  await page.locator('#run-checks').click();
  await expect(page.locator('.finding')).toHaveCount(1);
  const transfer = await page.evaluateHandle(() => {
    const transfer = new DataTransfer();
    transfer.items.add(new File(['Dropped — text'], 'dropped.md', {type: 'text/markdown'}));
    transfer.items.add(new File([new Uint8Array(256 * 1024 + 1)], 'large.txt', {type: 'text/plain'}));
    transfer.items.add(new File([new Uint8Array([255])], 'bad.txt', {type: 'text/plain'}));
    return transfer;
  });
  await page.locator('#dropzone').dispatchEvent('drop', {dataTransfer: transfer});
  await expect(page.locator('#editor')).toHaveValue('Dropped — text');
  await page.locator('#run-checks').click();
  await expect(page.locator('.finding')).toHaveCount(1);
  await expect(page.locator('#notices')).toContainText('exceeds 256 KiB');
  await expect(page.locator('#notices')).toContainText('valid UTF-8');
});
test('Worker sends decisions only on request and retains findings on authentication failure', async ({page, context}) => {
  let calls = 0;
  await context.route('https://openrouter.ai/api/alpha/decisions', async route => {
    calls++;
    expect(route.request().method()).toBe('POST');
    expect(route.request().headers().authorization).toBe('Bearer fixture-session-key');
    expect(route.request().postDataJSON().questions).toBeTruthy();
    await route.fulfill({status: 401, contentType: 'application/json', body: '{"error":"unauthorized"}'});
  });
  await page.goto('./');
  await page.locator('#examples').selectOption('markdown');
  await page.locator('#run-checks').click();
  await expect(page.locator('.finding')).toHaveCount(1);
  await page.locator('#openrouter-settings').click();
  await page.locator('#key').fill('fixture-session-key');
  await page.getByRole('button',{name:'Close settings',exact:true}).click();
  await page.locator('.check-picker > summary').click();
  await page.locator('input[value="omnicaliber/unslop-decision-model"]').check();
  expect(calls).toBe(0);
  await page.locator('#run-checks').click();
  await expect(page.locator('#errors')).toContainText('401');
  await expect(page.locator('.finding')).toHaveCount(1);
  await expect(page.locator('#coverage')).toContainText('incomplete');
  expect(calls).toBeGreaterThan(0);
  await page.locator('#openrouter-settings').click();
  await page.locator('#clear-key').click();
  await expect(page.locator('#key')).toHaveValue('');
});
test('deadlines abort each host attempt before admitting more work', async ({page}) => {
  await page.goto('./');
  await page.locator('#examples').selectOption('markdown');
  await page.locator('#run-checks').click();
  const result = await page.evaluate(async () => {
    const engine = await import('./engine/engine.js'); await engine.default();
    const assumptions = {source: 'fixture', budget_usd: 1, models: {'typesafe/jev-1.14': {per_request: 0.001, input_per_million: 0, output_per_million: 0, bytes_per_token: 4, output_tokens: 0}}};
    const config = {rules: {'omnicaliber/no-em-dash': {}, 'omnicaliber/unslop-decision-model': {}}, decisions: {concurrency: 1, max_retries: 0, timeout_seconds: 1}};
    const source = Array.from({length: 17}, (_, i) => `Sentence number ${i} — has eligible words.`).join(' ');
    let outstanding = 0, peak = 0, calls = 0;
    const run = new engine.BrowserRun();
    const report = await run.execute(source, config, assumptions, false, () => {
      calls++; outstanding++; peak = Math.max(peak, outstanding);
      let cancelled = false;
      return {response: new Promise(() => {}), cancel: () => {
        if (!cancelled) { cancelled = true; outstanding--; }
      }};
    });
    run.free();
    return {outstanding, peak, calls, report};
  });
  expect(result.calls).toBeGreaterThan(1);
  expect(result.peak).toBe(1);
  expect(result.outstanding).toBe(0);
  expect(result.report.errors.join(' ')).toContain('deadline');
  expect(result.report.findings.filter(f => f.rule_id === 'omnicaliber/no-em-dash')).toHaveLength(17);
});
test('retry headers pause queued work even when the response body stalls', async ({page}) => {
  await page.goto('./');
  await page.locator('#examples').selectOption('markdown');
  await page.locator('#run-checks').click();
  const result = await page.evaluate(async () => {
    const engine = await import('./engine/engine.js'); await engine.default();
    const assumptions = {source: 'fixture', budget_usd: 1, models: {'typesafe/jev-1.14': {per_request: 0.001, input_per_million: 0, output_per_million: 0, bytes_per_token: 4, output_tokens: 0}}};
    const config = {rules: {'omnicaliber/unslop-decision-model': {}}, decisions: {concurrency: 1, max_retries: 1, timeout_seconds: 1}};
    const source = Array.from({length: 17}, (_, i) => `Sentence number ${i} has eligible words.`).join(' ');
    let calls = 0, aborted = 0, bodyStarted;
    const readingBody = new Promise(resolve => { bodyStarted = resolve; });
    const run = new engine.BrowserRun();
    const pending = run.execute(source, config, assumptions, false, () => {
      calls++;
      return {cancel: () => { aborted++; }, response: Promise.resolve({
        head: {status: 429, retry_after: '30'},
        body: () => { bodyStarted(); return new Promise(() => {}); },
      })};
    });
    await readingBody;
    await new Promise(resolve => setTimeout(resolve, 1250));
    run.cancel();
    const report = await pending;
    run.free(); return {calls, aborted, report};
  });
  expect(result.calls).toBe(1);
  expect(result.aborted).toBe(1);
  expect(result.report.errors.join(' ')).toContain('deadline');
});
test('an already aborted signal prevents dispatch and preserves local findings', async ({page}) => {
  await page.goto('./');
  await page.locator('#examples').selectOption('markdown');
  await page.locator('#run-checks').click();
  const result = await page.evaluate(async () => {
    const engine = await import('./engine/engine.js'); await engine.default();
    const run = new engine.BrowserRun();
    const assumptions = {source: 'fixture', budget_usd: 1, models: {'typesafe/jev-1.14': {per_request: 0.001, input_per_million: 0, output_per_million: 0, bytes_per_token: 4, output_tokens: 0}}};
    let calls = 0;
    const report = await run.execute('A sentence — with local evidence.', {rules: {'omnicaliber/no-em-dash': {}, 'omnicaliber/unslop-decision-model': {}}}, assumptions, false, () => { calls++; throw new Error('unexpected dispatch'); }, {signal: AbortSignal.abort()});
    run.free();
    return {calls, report};
  });
  expect(result.calls).toBe(0);
  expect(result.report.findings.some(f => f.rule_id === 'omnicaliber/no-em-dash')).toBe(true);
  expect(result.report.coverage.find(c => c.rule_id === 'omnicaliber/unslop-decision-model').status).toBe('incomplete');
  expect(result.report.errors.join(' ')).toContain('cancelled');
});
test('completed executions detach their abort listener before the run is freed', async ({page}) => {
  await page.goto('./');
  await page.locator('#examples').selectOption('markdown');
  await page.locator('#run-checks').click();
  const result = await page.evaluate(async () => {
    const engine = await import('./engine/engine.js'); await engine.default();
    const run = new engine.BrowserRun();
    const controller = new AbortController();
    const assumptions = {source: 'fixture', budget_usd: 1, models: {'typesafe/jev-1.14': {per_request: 0.001, input_per_million: 0, output_per_million: 0, bytes_per_token: 4, output_tokens: 0}}};
    const config = {rules: {'omnicaliber/no-em-dash': {}, 'omnicaliber/unslop-decision-model': {}}};
    let calls = 0;
    const transport = fixtureTransport(async () => { calls++; return JSON.stringify({status: 401, body: '{}'}); });
    await run.execute('First sentence — with words.', config, assumptions, false, transport, {signal: controller.signal});
    controller.abort();
    await run.execute('Second sentence — with words.', config, assumptions, false, transport);
    run.free();
    return calls;
  });
  expect(result).toBe(2);
});

test('signal cancellation aborts a pending body read and retains its charge', async ({page}) => {
  await page.goto('./');
  await page.locator('#examples').selectOption('markdown');
  await page.locator('#run-checks').click();
  const result = await page.evaluate(async () => {
    const engine = await import('./engine/engine.js'); await engine.default();
    const run = new engine.BrowserRun();
    const controller = new AbortController();
    const assumptions = {source: 'fixture', budget_usd: 1, models: {'typesafe/jev-1.14': {per_request: 0.001, input_per_million: 0, output_per_million: 0, bytes_per_token: 4, output_tokens: 0}}};
    let started, aborted = 0;
    const reading = new Promise(resolve => { started = resolve; });
    const pending = run.execute('A sentence — with local evidence.', {rules: {'omnicaliber/no-em-dash': {}, 'omnicaliber/unslop-decision-model': {}}}, assumptions, false, () => ({
      cancel: () => { aborted++; },
      response: Promise.resolve({head: {status: 200, retry_after: null}, body: () => { started(); return new Promise(() => {}); }}),
    }), {signal: controller.signal});
    await reading;
    controller.abort();
    const report = await pending;
    run.free();
    return {aborted, report};
  });
  expect(result.aborted).toBe(1);
  expect(result.report.errors.join(' ')).toContain('cancelled');
  expect(result.report.accounting.accounted_usd).toBe(0.001);
  expect(result.report.findings.some(f => f.rule_id === 'omnicaliber/no-em-dash')).toBe(true);
});

test('Wasm shares baseline acceptance and confidence gating with core policy', async ({page}) => {
  await page.goto('./');
  const results = await page.evaluate(async () => {
    const engine = await import('./engine/engine.js');
    await engine.default();
    const source = '🦀 An example—aside.';
    const config = {rules: {'omnicaliber/no-em-dash': {severity: 'error'}}};
    const initial = engine.lint(source, config, {path: 'doc.md', generate_baseline: true});
    const accepted = engine.lint(source, config, {path: 'doc.md', baseline: JSON.stringify(initial.baseline)});
    const model = 'typesafe/jev-1.14';
    const assumptions = {source: 'fixture', budget_usd: 1, models: {[model]: {per_request: 0.001, input_per_million: 0, output_per_million: 0, bytes_per_token: 4, output_tokens: 0}}};
    const run = new engine.BrowserRun();
    try {
      const uncertain = await run.execute('This sentence has several words for the glossary.', {rules: {'omnicaliber/ubiquitous-language-decision-model': {severity: 'error', confidence_threshold: 0.99, "options": {language: {glossary: 'Use precise terms.', threshold: 0.9}}}}}, assumptions, false, fixtureTransport(async body => JSON.stringify({status: 200, body: JSON.stringify({answers: Object.fromEntries(Object.keys(body.questions).map(id => [id, {type: 'noul', noul: 0.95}]))})})));
      return {initial, accepted, uncertain};
    } finally {
      run.free();
    }
  });
  expect(results.initial.report.gate).toBe('findings');
  expect(results.accepted.report.gate).toBe('clean');
  expect(results.accepted.findings[0].accepted).toBe(true);
  expect(results.accepted.findings[0].utf16).toEqual({start: 13, end: 14});
  expect(results.uncertain.report.gate).toBe('clean');
  expect(results.uncertain.findings.length).toBeGreaterThan(0);
  expect(results.uncertain.findings.every(finding => finding.severity === 'error' && finding.low_confidence)).toBe(true);
});


test('engine initialization shares pending work and retries a failed load', async ({page}) => {
  await page.goto('./');
  const result = await page.evaluate(async () => {
    const engine = await import('./engine/engine.js');
    const original = globalThis.fetch;
    const first = Promise.withResolvers();
    let calls = 0;
    globalThis.fetch = (input, options) => {
      calls++;
      return calls === 1 ? first.promise : original(input, options);
    };
    try {
      const left = engine.default();
      const right = engine.default();
      first.reject(new TypeError('fixture engine transport failed'));
      const rejected = await Promise.allSettled([left, right]);
      await Promise.all([engine.default(), engine.default()]);
      return {
        rejected: rejected.map(item => item.status),
        calls,
        findings: engine.lint('An example — aside.', {rules: {'omnicaliber/no-em-dash': {}}}).findings.length,
      };
    } finally {
      globalThis.fetch = original;
    }
  });
  expect(result.rejected).toEqual(['rejected', 'rejected']);
  expect(result.calls).toBe(2);
  expect(result.findings).toBe(1);
});


test('deployed engine publishes the complete browser catalog without provider access', async ({page}) => {
  const expected = JSON.parse(readFileSync(new URL('../../schemas/rules-browser.json', import.meta.url), 'utf8'));
  await page.goto('./');
  const catalog = await page.evaluate(async () => {
    const engine = await import('./engine/engine.js');
    await engine.default();
    return engine.listRules();
  });
  expect(catalog).toEqual(expected);
});
