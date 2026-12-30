import {readFile} from 'node:fs/promises';
import {test, expect} from '@playwright/test';

test('documentation navigation and search work at the domain root', async ({page, request}) => {
  const failures = [];
  page.on('pageerror', error => failures.push(error.message));
  page.on('response', response => {
    if (response.status() >= 400) failures.push(`${response.status()} ${response.url()}`);
  });
  await page.goto('./');
  const root = page.url();
  expect(new URL(root).pathname).toBe('/');
  await expect(page.locator('link[rel="canonical"]')).toHaveAttribute('href', 'https://www.omnicaliber.com/');
  for (const group of ['Tutorials', 'How-to guides', 'Reference', 'Explanation', 'Experiments']) {
    await expect(page.getByRole('navigation', {name: 'Main', exact: true}).locator('summary').filter({hasText: group})).toBeVisible();
  }
  const icon = await page.locator('link[rel~="icon"]').getAttribute('href');
  expect((await request.get(new URL(icon, page.url()).href)).ok()).toBe(true);
  await expect(page.getByRole('heading', {level: 1})).toHaveText('OmniCaliber');
  await expect(page.getByRole('link', {name: 'Try the playground', exact: true})).toHaveAttribute('href', '/playground/');
  await page.getByRole('link', {name: 'Get started in your project', exact: true}).click();
  await expect(page).toHaveURL(new URL('tutorials/first-check/', root).href);
  await expect(page.getByRole('heading', {level: 1})).toHaveText('Add OmniCaliber to your first project');
  await page.getByRole('button', {name: 'Search', exact: true}).click();
  await page.getByRole('textbox', {name: 'Search', exact: true}).fill('configuration');
  await page.locator('.pagefind-ui__result-link').filter({hasText: /^\s*Configuration\s*$/}).first().click();
  await expect(page.getByRole('heading', {level: 1})).toHaveText('Configuration');
  await expect(page.getByRole('link', {name: 'Browser playground', exact: true})).toHaveAttribute('href', new URL('playground/', root).pathname);
  await expect(page.getByRole('link', {name: 'GitHub', exact: true}).first()).toHaveAttribute('href', 'https://github.com/omnicaliber/omnicaliber');
  expect(failures).toEqual([]);
});

test('the agent index links to Markdown at the domain root', async ({request}) => {
  const index = await request.get('./llms.txt');
  expect(index.ok()).toBe(true);
  const text = await index.text();
  expect(text).toMatch(/^# OmniCaliber\n\n> /);
  const links = [...text.matchAll(/^- \[(.*?)\]\((.*?)\)/gm)];
  const files = new Map();
  for (const [, label, href] of links) {
    const url = new URL(href);
    expect(url.origin).toBe('https://www.omnicaliber.com');
    const response = await request.get(url.pathname);
    expect(response.ok(), label).toBe(true);
    const markdown = await response.text();
    expect(markdown, label).toMatch(/^# /m);
    files.set(url.pathname, markdown);
  }
  expect(files.get('/_llms-txt/tutorials.txt')).toContain('## Check the example');
  expect(files.get('/_llms-txt/reference.txt')).toContain('omnicaliber/acronym-expansion');
  const full = files.get('/llms-full.txt');
  expect(full).not.toContain('[Section titled');
  expect(full).toContain('omnicaliber/acronym-expansion');
  expect(full).toContain('# Add OmniCaliber to your first project');
  expect(full).toContain('mkdir release-notes');
  expect(full).toContain('# Linting the museum');
  expect(full).not.toContain('import ArtGallery');
});

test('the deployed playground links back to the documentation root', async ({page}) => {
  test.skip(!process.env.DOCS_URL, 'The Astro preview serves only the documentation.');
  await page.goto('./');
  const root = page.url();
  await page.getByRole('link', {name: 'Browser playground', exact: true}).click();
  await expect(page).toHaveURL(new URL('playground/', root).href);
  await page.getByRole('link', {name: 'Documentation', exact: true}).click();
  await expect(page).toHaveURL(root);
  await expect(page.getByRole('heading', {level: 1})).toHaveText('OmniCaliber');
});

test('the museum page declares its experiment type in MDX frontmatter', async () => {
  const path = new URL('../../docs-site/src/content/docs/experiments/art-gallery.mdx', import.meta.url);
  const source = await readFile(path, 'utf8');
  const frontmatter = /^---\r?\n([\s\S]*?)\r?\n---\r?\n/.exec(source);
  expect(frontmatter?.[1]).toMatch(/^documentation-type: experiment$/m);
});

test('the museum experiment works without JavaScript', async ({browser, baseURL}) => {
  const page = await browser.newPage({baseURL, javaScriptEnabled: false});
  try {
    await page.goto('./');
    const experiments = page.getByRole('navigation', {name: 'Main', exact: true})
      .locator('details').filter({has: page.locator('summary', {hasText: /^Experiments$/})});
    const link = experiments.getByRole('link', {name: 'Linting the museum'});
    if (!(await link.isVisible())) await experiments.locator('summary').click();
    await link.click();
    expect(new URL(page.url()).pathname).toBe('/experiments/art-gallery/');
    const tables = page.getByRole('table', {name: 'Jev scores'});
    await expect(tables).toHaveCount(9);
    for (const table of await tables.all()) {
      await expect(table).toBeVisible();
      await expect(table.getByRole('rowheader')).toHaveText(['Bad anatomy', 'Unclear focus', 'Low contrast', 'Poor balance']);
    }
    const hands = tables.first();
    await expect(hands.getByRole('columnheader')).toHaveText(['Problem', 'Hand A', 'Hand B']);
    await expect(hands.getByRole('row').nth(1).getByRole('cell')).toHaveText(['Warning 0.84', 'Warning 0.81']);
    const palms = tables.nth(1);
    await expect(palms.getByRole('columnheader')).toHaveText(['Problem', 'Open palm', 'The Champion']);
    await expect(palms.getByRole('row').nth(1).getByRole('cell')).toHaveText(['0.32', '0.45']);
    await expect(tables.getByRole('cell', {name: 'Incomplete'})).toHaveCount(0);
  } finally {
    await page.close();
  }
});
