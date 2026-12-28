import {test, expect} from '@playwright/test';

test('one example picker loads content and check presets; uploads preserve settings', async ({page}) => {
  await page.goto('./');
  await expect(page.locator('input[type=file]')).toHaveCount(1);
  await expect(page.locator('.finding')).toHaveCount(0);
  await page.locator('#examples').selectOption('records');
  await expect(page.locator('#record-source')).toHaveValue(/9007199254740993/);
  await page.locator('.check-picker > summary').click();
  await expect(page.locator('input[value="omnicaliber/numeric-bound"]')).toBeChecked();
  await page.locator('#run-checks').click();
  await expect(page.locator('.finding')).toHaveCount(2);
  await page.locator('#files').setInputFiles([
    {name:'rows.jsonl',mimeType:'application/json',buffer:Buffer.from('{"lower":5,"upper":1,"start":"2024-03-01","end":"2024-02-29"}')},
    {name:'draft.md',mimeType:'text/markdown',buffer:Buffer.from('Draft — text.')},
  ]);
  await expect(page.locator('input[value="omnicaliber/numeric-bound"]')).toBeChecked();
  await expect(page.locator('[data-rule="omnicaliber/numeric-bound"]')).toContainText('Applies to 1 of 2 files');
  await page.locator('#run-checks').click();
  await expect(page.locator('.finding')).toHaveCount(2);
  await page.getByRole('button',{name:/draft.md/}).click();
  await expect(page.locator('#errors')).toBeEmpty();
  await expect(page.locator('.finding')).toHaveCount(1);
  await page.locator('#examples').selectOption('clean');
  await expect(page.locator('input[value="omnicaliber/numeric-bound"]')).toHaveCount(0);
  await expect(page.locator('input[value="omnicaliber/em-dash-frequency"]')).toBeChecked();
  await expect(page.locator('#editor')).toHaveValue(/A clean document/);
  await expect(page.locator('.input-toolbar')).toContainText('Add {{customer_name}}');
});

test('mobile workflow fits and remains keyboard accessible', async ({page}) => {
  await page.setViewportSize({width:390,height:844});
  await page.goto('./');
  const selector=page.locator('#examples');
  await selector.focus();
  await expect(selector).toBeFocused();
  for(const id of ['records','pdf','ocr','audio','relationships','markdown']) {
    await selector.selectOption(id);
    await expect(selector).toBeEnabled();
    expect(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth)).toBe(true);
  }
});

test('source code checks comment bodies with original evidence', async ({page}) => {
  await page.goto('./');
  await page.locator('#examples').selectOption('code');
  await expect(page.locator('#editor')).toHaveValue(/MAX_UPLOAD_BYTES/);
  await page.locator('.check-picker > summary').click();
  await expect(page.locator('input[value="omnicaliber/no-em-dash"]')).toBeChecked();
  await page.locator('#run-checks').click();
  // Two comments contain em dashes; the string literal is not prose.
  await expect(page.locator('.finding')).toHaveCount(2);
  await page.locator('.finding').first().click();
  expect(await page.locator('#editor').evaluate(el => el.value.slice(el.selectionStart, el.selectionEnd))).toBe('—');
  await page.locator('#files').setInputFiles([
    {name:'limits.ts',mimeType:'text/plain',buffer:Buffer.from('// Shared cap—see the server.\nexport const label = "a—b";\n')},
  ]);
  await page.locator('#run-checks').click();
  await expect(page.locator('.finding')).toHaveCount(1);
});

test('native workflows leave the current browser run intact', async ({page}) => {
  await page.goto('./');
  await page.locator('#examples').selectOption('document-policy');
  await page.locator('#run-checks').click();
  await expect(page.locator('.finding')).toHaveCount(5);
  await page.locator('.native-examples > summary').click();
  const card = page.locator('.walkthrough');
  const picker = card.getByRole('combobox', {name: 'Native workflow'});
  for (const [id, command] of [
    ['instructions', 'skill:deploy'],
    ['links', 'site_routes'],
    ['suites', 'plugin test-suite rules.cases.json'],
  ]) {
    await picker.selectOption(id);
    await expect(card.locator('.example-command')).toContainText(command);
    await expect(page.locator('#editor')).toHaveValue(/On-call guide/);
    await expect(page.locator('.finding')).toHaveCount(5);
  }
  await page.locator('#examples').selectOption('prose');
  await expect(picker).toHaveValue('text');
});

test('a records example restores its workflow after a JSON upload', async ({page}) => {
  await page.goto('./');
  await expect(page.locator('#upload-limits')).toBeVisible();
  await page.locator('#files').setInputFiles({
    name: 'data.json', mimeType: 'application/json', buffer: Buffer.from('{}'),
  });
  await expect(page.locator('#record-source')).toHaveValue('{}');
  await expect(page.locator('.run-toolbar')).toContainText('No selected check can run');
  await expect(page.locator('#run-checks')).toBeDisabled();
  await page.locator('.check-picker > summary').click();
  await page.locator('input[value="omnicaliber/numeric-bound"]').check();
  await expect(page.locator('#run-checks')).toBeEnabled();
  await expect(page.locator('.run-toolbar')).not.toContainText('No selected check can run');
  await page.locator('.native-examples > summary').click();
  const picker = page.getByRole('combobox', {name: 'Native workflow'});
  await picker.selectOption('suites');
  await page.locator('#examples').selectOption('records');
  await expect(picker).toHaveValue('records');
});

test('one wording rule maps prose, comment and OCR views back to their originals', async ({page}) => {
  test.setTimeout(90000);
  await page.goto('./');
  const quick = page.getByRole('region',{name:'Quick examples'}).getByRole('button');
  await expect(quick.first()).toHaveText('One rule, three views');
  await expect(quick.first()).toHaveAttribute('aria-pressed','true');
  const ids = await page.locator('#examples option:enabled').evaluateAll(options => options.map(option => option.value));
  expect(ids.slice(0,6)).toEqual(['views','claims','scanned','relationships','markdown','sync-code']);
  expect(new Set(ids).size).toBe(ids.length);
  await expect(page.locator('#examples')).toHaveValue('views');
  await expect(page.locator('#baseline-settings, #exports')).toHaveCount(0);
  await page.locator('#run-checks').click();
  await expect(page.locator('.run-toolbar')).toContainText('Run finished',{timeout:80000});
  for (const name of ['offer.md','offer.rs','brand-ad.png']) {
    await page.locator('.file-queue').getByRole('button',{name}).click();
    await expect(page.locator('.finding')).toHaveCount(1);
    await expect(page.locator('.finding')).toContainText('aims for');
    await page.locator('.finding').click();
    if (name.endsWith('.png')) {
      await expect(page.locator('.image-evidence rect')).not.toHaveCount(0);
    } else {
      await expect(page.locator('#source mark')).toHaveText('guarantees');
    }
  }
});

test('claim inspection works without a model and reports the skipped assessment', async ({page}) => {
  await page.addInitScript(()=>{delete globalThis.DecisionModel;});
  await page.goto('./');
  await page.getByRole('button',{name:'Inspect a claim'}).click();
  await page.locator('#run-checks').click();
  await expect(page.locator('.finding')).toContainText('capital city');
  await page.getByRole('tab',{name:'Semantic overlay',exact:true}).click();
  await expect(page.locator('.overlay-panel')).toContainText('remain unverified');
  await page.getByRole('button',{name:'View Claim properties',exact:true}).click();
  await expect(page.locator('#concept-detail')).toContainText('Not evaluated');
});
