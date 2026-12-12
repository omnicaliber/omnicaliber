import {readFile} from 'node:fs/promises';
import {test, expect} from '@playwright/test';

// SARIF and editor diagnostics link here through `Metadata::documentation_url`.
test('the rule reference has the anchor that each rule links to', async ({page}) => {
  const catalog = JSON.parse(await readFile(new URL('../../schemas/rules-native.json', import.meta.url), 'utf8'));
  await page.goto('./reference/rules/');
  const anchors = await page.locator('main h2[id]').evaluateAll(headings => headings.map(heading => heading.id));
  expect(anchors).toEqual(expect.arrayContaining(catalog.map(rule => rule.id.replace('/', ''))));
});
