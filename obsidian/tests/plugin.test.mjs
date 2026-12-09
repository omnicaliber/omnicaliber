import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { build } from 'esbuild';
import { chromium } from 'playwright';

const directory = fileURLToPath(new URL('..', import.meta.url));
let browser;
let harness;
before(async () => {
  const result = await build({
    entryPoints: [`${directory}/tests/host.mjs`],
    bundle: true,
    write: false,
    format: 'iife',
  });
  harness = result.outputFiles[0].text;
  browser = await chromium.launch();
});
after(async () => {
  await browser?.close();
});

async function load(t) {
  const page = await browser.newPage();
  t.after(() => page.close());
  await page.setContent(
    '<div id="editor"></div><aside id="sidebar"></aside><div id="status"></div>',
  );
  await page.addStyleTag({ path: `${directory}/dist/styles.css` });
  await page.addScriptTag({ content: harness });
  await page.addScriptTag({ path: `${directory}/dist/main.js` });
  return page;
}
async function setup(t, source) {
  const page = await load(t);
  await page.evaluate((text) => window.host.start(text), source);
  return page;
}
async function run(page, id = 'check-current-note') {
  return page.evaluate((command) => window.host.run(command), id);
}

test('Wasm findings underline prose and keyboard navigation selects Unicode ranges', async (t) => {
  const source = '😀 café — text.\n\n`code — ignored`\n\nAnother — here.';
  const page = await setup(t, source);
  await run(page);
  assert.equal(await page.locator('.omnicaliber-mark').count(), 2);
  await run(page, 'next-finding');
  assert.deepEqual(await page.evaluate(() => window.host.selection()), [
    source.indexOf('—'),
    source.indexOf('—') + 1,
  ]);
  await page.locator('.omnicaliber-tooltip').waitFor();
  assert.match(
    await page.locator('.omnicaliber-tooltip').textContent(),
    /no-em-dash/,
  );
  await run(page, 'next-finding');
  assert.deepEqual(await page.evaluate(() => window.host.selection()), [
    source.lastIndexOf('—'),
    source.lastIndexOf('—') + 1,
  ]);
  await run(page, 'next-finding');
  assert.equal(
    (await page.evaluate(() => window.host.selection()))[0],
    source.indexOf('—'),
  );
  await run(page, 'previous-finding');
  assert.equal(
    (await page.evaluate(() => window.host.selection()))[0],
    source.lastIndexOf('—'),
  );
  await page.keyboard.press('Escape');
  assert.equal(await page.locator('.omnicaliber-tooltip').count(), 0);
});

test('click and hover open inline details; sidebar stays open during navigation', async (t) => {
  const page = await setup(t, 'Text — here.');
  await run(page);
  await page.locator('.omnicaliber-mark').hover();
  await page.locator('.omnicaliber-tooltip').waitFor();
  await page.locator('.omnicaliber-mark').click();
  assert.match(
    await page.locator('.omnicaliber-tooltip').first().textContent(),
    /no-em-dash/,
  );
  await run(page, 'show-findings');
  await page.locator('#sidebar button').click();
  assert.deepEqual(await page.evaluate(() => window.host.selection()), [5, 6]);
  assert.equal(await page.locator('#sidebar button').count(), 1);
  await run(page, 'show-findings');
  assert.equal(
    await page.evaluate(() => window.host.plugin.app.workspace.leaves.length),
    1,
  );
});

test('editing invalidates marks, tooltip and sidebar; rechecking uses new source', async (t) => {
  const page = await setup(t, 'Text — here.');
  await run(page);
  await run(page, 'next-finding');
  await run(page, 'show-findings');
  await page.evaluate(() => window.host.edit('Clean text.'));
  assert.equal(await page.locator('.omnicaliber-mark').count(), 0);
  assert.equal(await page.locator('.omnicaliber-tooltip').count(), 0);
  assert.equal(await page.locator('#sidebar button').count(), 0);
  assert.match(await page.locator('#sidebar').textContent(), /Note changed/);
  await run(page);
  assert.match(await page.locator('#sidebar').textContent(), /0 findings/);
});

test('switching files with identical text clears previous diagnostics and tooltip', async (t) => {
  const page = await setup(t, 'Text — here.');
  await run(page);
  await run(page, 'next-finding');
  await run(page, 'show-findings');
  await page.evaluate(() => window.host.switchSameEditor('Other.md'));
  assert.equal(await page.locator('.omnicaliber-mark').count(), 0);
  assert.equal(await page.locator('.omnicaliber-tooltip').count(), 0);
  assert.equal(await page.locator('#sidebar button').count(), 0);
  await run(page);
  assert.match(await page.locator('#sidebar').textContent(), /Other.md/);
});

test('oversized input reports failure; clear and unload remove findings', async (t) => {
  const page = await setup(t, 'Text — here.');
  await run(page);
  await run(page, 'clear-findings');
  assert.equal(await page.locator('.omnicaliber-mark').count(), 0);
  assert.match(await page.locator('#status').textContent(), /cleared/);
  await page.evaluate(() => window.host.edit('x'.repeat(256 * 1024 + 1)));
  await run(page);
  assert.match(await page.locator('#status').textContent(), /Check failed/);
  await run(page, 'show-findings');
  assert.match(await page.locator('#sidebar').textContent(), /Check failed/);
  await page.evaluate(() => window.host.unload());
  assert.equal(await page.locator('#sidebar').textContent(), '');
});

test('shared rules report repetition and placeholders without network access', async (t) => {
  const page = await setup(
    t,
    'Hello {{name}}. This sentence repeats enough words to deserve another look. This sentence repeats enough words to deserve another look.',
  );
  await page.context().setOffline(true);
  await run(page);
  await run(page, 'show-findings');
  const text = await page.locator('#sidebar').textContent();
  assert.match(text, /prose-placeholder/);
  assert.match(text, /repeated-sentence/);
});

test('hover details close when the editor switches to an identical file', async (t) => {
  const page = await setup(t, 'Text — here.');
  await run(page);
  await page.locator('.omnicaliber-mark').hover();
  await page.locator('.omnicaliber-tooltip').waitFor();
  await page.evaluate(() => window.host.switchSameEditor('Other.md'));
  assert.equal(await page.locator('.omnicaliber-tooltip').count(), 0);
});

test('keyboard navigation visits overlapping findings sharing a start offset', async (t) => {
  const page = await setup(
    t,
    '{{name}} is a placeholder in this repeated sentence. {{name}} is a placeholder in this repeated sentence.',
  );
  await run(page);
  const selections = [];
  for (let index = 0; index < 3; index++) {
    await run(page, 'next-finding');
    selections.push(await page.evaluate(() => window.host.selection()));
  }
  assert.equal(new Set(selections.map((range) => range.join(':'))).size, 3);
  assert.match(
    await page.locator('.omnicaliber-tooltip').textContent(),
    /repeated-sentence/,
  );
  await run(page, 'previous-finding');
  assert.match(
    await page.locator('.omnicaliber-tooltip').textContent(),
    /prose-placeholder/,
  );
});

test('the first sidebar click survives the workspace focus-change event', async (t) => {
  const page = await setup(t, 'Text — here.');
  await run(page);
  await run(page, 'show-findings');
  await page.locator('#sidebar button').evaluate((button) => {
    button.addEventListener('mousedown', () =>
      window.host.plugin.app.workspace.emit('active-leaf-change'),
    );
  });
  await page.locator('#sidebar button').click();
  assert.deepEqual(await page.evaluate(() => window.host.selection()), [5, 6]);
});

test('unloading during Wasm initialization leaves no registered commands', async (t) => {
  const page = await load(t);
  const commands = await page.evaluate(async () => {
    const plugin = new window.module.exports.default();
    const loading = plugin.onload();
    plugin.onunload();
    await loading;
    return plugin.commands.size;
  });
  assert.equal(commands, 0);
});
