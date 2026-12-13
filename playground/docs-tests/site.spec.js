import {test, expect} from '@playwright/test';

test('documentation navigation and search work at the Pages subpath', async ({page, request}) => {
  const failures = [];
  page.on('pageerror', error => failures.push(error.message));
  page.on('response', response => {
    if (response.status() >= 400) failures.push(`${response.status()} ${response.url()}`);
  });
  await page.goto('./');
  for (const group of ['Tutorials', 'How-to guides', 'Reference', 'Explanation']) {
    await expect(page.getByRole('navigation', {name: 'Main', exact: true}).locator('summary').filter({hasText: group})).toBeVisible();
  }
  const icon = await page.locator('link[rel~="icon"]').getAttribute('href');
  expect((await request.get(new URL(icon, page.url()).href)).ok()).toBe(true);
  await expect(page.getByRole('heading', {level: 1})).toHaveText('OmniCaliber');
  await page.getByRole('link', {name: 'Check your first document', exact: true}).first().click();
  await expect(page).toHaveURL(/\/omnicaliber\/docs\/tutorials\/first-check\/$/);
  await expect(page.getByRole('heading', {level: 1})).toHaveText('Check your first document');
  await page.getByRole('button', {name: 'Search', exact: true}).click();
  await page.getByRole('textbox', {name: 'Search', exact: true}).fill('configuration');
  await page.locator('.pagefind-ui__result-link').filter({hasText: /^\s*Configuration\s*$/}).first().click();
  await expect(page.getByRole('heading', {level: 1})).toHaveText('Configuration');
  await expect(page.getByRole('link', {name: 'Browser playground', exact: true})).toHaveAttribute('href', 'https://omnicaliber.github.io/omnicaliber/');
  await expect(page.getByRole('link', {name: 'GitHub', exact: true}).first()).toHaveAttribute('href', 'https://github.com/omnicaliber/omnicaliber');
  expect(failures).toEqual([]);
});
