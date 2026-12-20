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
  for (const group of ['Tutorials', 'How-to guides', 'Reference', 'Explanation']) {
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
