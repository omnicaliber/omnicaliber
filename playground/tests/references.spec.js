import {test, expect} from '@playwright/test';

const markdown = (name, source) => ({name, mimeType: 'text/markdown', buffer: Buffer.from(source)});
const readme = markdown('README.md', '[Install](install.md#setup)');
const install = markdown('install.md', '# Setup');

async function run(page) {
  await page.locator('#run-checks').click();
  await expect(page.locator('.run-toolbar')).toContainText('Run finished');
}

test.beforeEach(async ({page}) => {
  await page.goto('./');
  await page.locator('#examples').selectOption('references');
  await expect(page.locator('.file-queue button')).toHaveCount(2);
});

test('published links select the original source and follow target edits', async ({page}) => {
  await run(page);
  const findings = page.locator('.finding');
  await expect(findings).toHaveCount(2);
  await expect(findings.first()).toContainText('/guide/upgrade/');
  await findings.last().click();
  expect(await page.locator('#editor').evaluate(el => el.value.slice(el.selectionStart, el.selectionEnd))).toBe('[Old heading](/guide/install/#start)');
  await page.locator('.file-queue').getByRole('button', {name: /docs\/install.md/}).click();
  await page.getByRole('tab', {name: 'Edit source', exact: true}).click();
  await page.locator('#editor').fill('# Setup\n\n## Start\n');
  await page.locator('.file-queue').getByRole('button', {name: /README.md/}).click();
  await expect(findings).toHaveCount(0);
  await run(page);
  await expect(findings).toHaveCount(1);
  await expect(findings).toContainText('/guide/upgrade/');
  await expect(page.locator('#errors')).toBeEmpty();
});

test('uploads resolve siblings and retain supported findings when a file is absent', async ({page}) => {
  await page.locator('#files').setInputFiles([readme, install]);
  await expect(page.locator('.file-queue')).not.toContainText('docs/');
  await run(page);
  await expect(page.locator('#errors')).toBeEmpty();
  await expect(page.locator('.finding')).toHaveCount(0);
  await page.locator('#files').setInputFiles(markdown('README.md', '# Intro\n[Install](install.md#setup)\n[Old](#old)'));
  await expect(page.locator('#editor')).toHaveValue(/# Intro/);
  await run(page);
  await expect(page.locator('#errors')).toContainText('Add install.md');
  await expect(page.locator('.finding')).toHaveCount(1);
  await expect(page.locator('.finding')).toContainText('fragment');
});

test('binary targets resolve and root escapes remain findings beside unloaded paths', async ({page}) => {
  await page.locator('#files').setInputFiles([
    markdown('README.md', '![Logo](logo.png) [Outside](../guide.md) [More](other.md)'),
    {name: 'logo.png', mimeType: 'image/png', buffer: Buffer.from([137, 80, 78, 71])},
  ]);
  await expect(page.locator('.file-queue')).toContainText('logo.png');
  await run(page);
  await expect(page.locator('#errors')).toContainText('Add other.md');
  await expect(page.locator('#errors')).not.toContainText('logo.png');
  await expect(page.locator('.finding')).toHaveCount(1);
  await expect(page.locator('.finding')).toContainText('escapes the project root');
});

for (const [scenario, targets, notice] of [
  ['duplicate', [install, markdown('install.md', '# Old')], 'Duplicate path install.md'],
  ['failed read', [markdown('install.md', [255])], 'could not read valid UTF-8'],
  ['truncated duplicate', [install, ...Array.from({length: 8}, (_, i) => markdown(`${i}.md`, '# Page')), install], 'Only the first 10'],
]) {
  test(`${scenario} cannot establish a unique or missing target`, async ({page}) => {
    await page.locator('#files').setInputFiles([readme, ...targets]);
    await expect(page.locator('#notices')).toContainText(notice);
    await run(page);
    await expect(page.locator('#notices')).toContainText(notice);
    await expect(page.locator('#errors')).toContainText('install.md');
    await expect(page.locator('.finding')).toHaveCount(0);
  });
}

test('a supplied relative path distinguishes files with the same basename', async ({page}) => {
  await page.locator('.input-toolbar').evaluate(toolbar => {
    const dataTransfer = new DataTransfer();
    for (const [path, text] of [
      ['site/README.md', '[Install](docs/install.md#setup)'],
      ['site/docs/install.md', '# Setup'],
      ['site/install.md', '# Other'],
    ]) {
      const file = new File([text], path.split('/').at(-1), {type: 'text/markdown'});
      Object.defineProperty(file, 'webkitRelativePath', {value: path});
      dataTransfer.items.add(file);
    }
    toolbar.dispatchEvent(new DragEvent('drop', {dataTransfer, bubbles: true}));
  });
  await expect(page.locator('.file-queue')).toContainText('site/docs/install.md');
  await run(page);
  await expect(page.locator('#notices')).toBeEmpty();
  await expect(page.locator('#errors')).toBeEmpty();
  await expect(page.locator('.finding')).toHaveCount(0);
});
