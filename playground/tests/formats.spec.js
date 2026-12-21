import {test, expect} from '@playwright/test';

const upload = (name, text) => ({name, mimeType: 'text/plain', buffer: Buffer.from(text)});

// An upload replaces an example that is still loading, along with its checks.
async function useCodeChecks(page) {
  await page.goto('./');
  await page.locator('#examples').selectOption('code');
  await expect(page.locator('#editor')).toHaveValue(/MAX_UPLOAD_BYTES/);
}

async function run(page) {
  await page.locator('#run-checks').click();
  await expect(page.getByText('Run finished', {exact: false})).toBeVisible();
}

test('the MDX example checks nested prose, comments, and suppressions', async ({page}) => {
  await page.goto('./');
  await page.locator('#examples').selectOption('mdx');
  await run(page);
  await expect(page.locator('#errors')).toBeEmpty();
  await expect(page.locator('.finding')).toHaveCount(2);
  await expect(page.locator('.finding').first()).toContainText('Line 10');
  await expect(page.locator('.finding').last()).toContainText('2026-03-01');
});

test('a misspelled suppression comment is reported instead of hiding findings', async ({page}) => {
  await page.goto('./');
  await page.locator('#examples').selectOption('suppression-typo');
  await run(page);
  await expect(page.locator('.finding')).toHaveCount(0);
  await expect(page.locator('#status')).toHaveText('1 failed');
  await expect(page.locator('#errors')).toContainText('nknown suppression directive "omnicaliber-enabel"');
});

test('uploads are read by extension, like the CLI', async ({page}) => {
  await useCodeChecks(page);
  const nested = '<Tab>\n\n    One — two.\n\n</Tab>\n';
  await page.locator('#files').setInputFiles([
    upload('page.mdx', nested),
    upload('guide.md', nested),
    upload('notes.txt', nested),
    upload('settings.toml', '# One — two.\nmax = 1\n'),
  ]);
  await expect(page.locator('.file-queue button')).toHaveCount(4);
  await run(page);
  for (const [name, status] of [['page.mdx', '1 finding'], ['guide.md', 'No findings'], ['notes.txt', '1 finding'], ['settings.toml', 'Not run']]) {
    await page.locator('.file-queue').getByRole('button', {name}).click();
    await expect(page.locator('#status')).toHaveText(status);
  }
});

test('the frontmatter example checks only the selected title and exports that selection', async ({page}) => {
  await page.goto('./');
  const examples = page.locator('#examples');
  const editor = page.locator('#editor');
  const config = page.locator('#configuration');
  await examples.selectOption('frontmatter');
  await expect(editor).toHaveValue(/Draft — ask Sam/);
  await run(page);
  await expect(page.locator('#errors')).toBeEmpty();
  await expect(page.locator('.finding')).toHaveCount(1);
  await expect(page.locator('.finding')).toContainText('Line 2');
  await page.locator('#exports > summary').click();
  expect(JSON.parse(await config.textContent()).structured).toEqual({front_matter_fields: ['title']});

  await editor.fill((await editor.inputValue()).replace(' — a guide', ', a guide'));
  await run(page);
  await expect(page.locator('#status')).toHaveText('No findings');
  await examples.selectOption('document-policy');
  await expect(editor).toHaveValue(/On-call guide/);
  expect(JSON.parse(await config.textContent()).structured).toBeUndefined();
});

test('document policy highlights a rejected key separately from an invalid value', async ({page}) => {
  await page.goto('./');
  await page.locator('#examples').selectOption('document-policy');
  await run(page);
  await expect(page.locator('#errors')).toBeEmpty();
  await expect(page.locator('.finding')).toHaveCount(5);
  await page.locator('.finding').filter({hasText: 'ownre'}).click();
  expect(await page.locator('#editor').evaluate(el => el.value.slice(el.selectionStart, el.selectionEnd))).toBe('ownre');
  for (const text of ['in review', 'oncall@example.net', 'line count is 17']) {
    await expect(page.locator('.finding').filter({hasText: text})).toHaveCount(1);
  }
  await expect(page.locator('.finding').filter({hasText: 'heading increment'})).toContainText('Line 9');
});

test('the line limit covers every text format, and document checks only Markdown', async ({page}) => {
  await page.goto('./');
  await page.locator('#examples').selectOption('document-policy');
  await expect(page.locator('#editor')).toHaveValue(/On-call guide/);
  const lines = line => `${line}\n`.repeat(16);
  await page.locator('#files').setInputFiles([
    upload('notes.txt', lines('# Text')),
    upload('main.rs', lines('// Text')),
    upload('settings.toml', lines('# Text')),
    upload('values.yaml', lines('- 1')),
    upload('broken.json', lines('{')),
  ]);
  await expect(page.locator('.file-queue button')).toHaveCount(5);
  await page.locator('.check-picker > summary').click();
  await expect(page.locator('[data-rule="omnicaliber/heading-increment"]')).toHaveCount(0);
  await expect(page.locator('[data-rule="omnicaliber/max-lines"]')).toBeVisible();
  await run(page);
  for (const name of ['notes.txt', 'main.rs', 'settings.toml', 'values.yaml', 'broken.json']) {
    await page.locator('.file-queue').getByRole('button', {name}).click();
    await expect(page.locator('.finding')).toHaveCount(1);
    await expect(page.locator('.finding')).toContainText('line count is 16');
  }
  // The last file doesn't parse, and keeps its finding beside the error.
  await expect(page.locator('#errors')).not.toBeEmpty();
});

test('an engine crash fails one file and the next file still runs', async ({page}) => {
  await useCodeChecks(page);
  await page.locator('#files').setInputFiles([
    // The MDX parser panics on this input in debug builds:
    // https://github.com/wooorm/markdown-rs/issues/225.
    upload('crash.mdx', 'a\n\n[<>a](c)\n'),
    upload('next.md', 'One — two.\n'),
  ]);
  await expect(page.locator('.file-queue button')).toHaveCount(2);
  await run(page);
  await expect(page.locator('#errors')).toContainText('The engine failed to load, or stopped on this input');
  await page.locator('.file-queue').getByRole('button', {name: 'next.md'}).click();
  await expect(page.locator('#status')).toHaveText('1 finding');
});

test('the exported command lets the extension select the reader', async ({page}) => {
  await useCodeChecks(page);
  await page.locator('#exports > summary').click();
  await expect(page.locator('#cli')).toHaveText("omnicaliber check --config omnicaliber.json -- 'limits.rs'");
});

test('required sections distinguish a misplaced heading from a missing one', async ({page}) => {
  await page.goto('./');
  await page.locator('#examples').selectOption('required-sections');
  await run(page);
  const findings = page.locator('.finding');
  await expect(findings).toHaveCount(2);
  await expect(findings.filter({hasText: 'Found H3 “Decision”'})).toContainText('Line 7');
  await expect(findings.filter({hasText: 'Missing required H2 section “Consequences”'})).toContainText('Line 1');

  await page.getByRole('tab', {name: 'Edit source', exact: true}).click();
  const editor = page.locator('#editor');
  const source = await editor.inputValue();
  await editor.fill(source.replace('### Decision', '## Decision') + '\n## Consequences\n\nPrices may be a minute old.\n');
  await run(page);
  await expect(page.locator('#errors')).toBeEmpty();
  await expect(findings).toHaveCount(0);
});
