import {test, expect} from '@playwright/test';

async function exported(page,name){
  const pending=page.waitForEvent('download');
  await page.getByRole('button',{name,exact:true}).click();
  const stream=await(await pending).createReadStream();const chunks=[];
  for await(const chunk of stream)chunks.push(chunk);
  return JSON.parse(Buffer.concat(chunks).toString());
}
const row=(page,id)=>page.locator(`[data-rule="omnicaliber/${id}"]`);

test('shared catalog shows applicability and validates options before running',async({page})=>{
  await page.goto('./');
  await page.locator('.check-picker > summary').click();
  await expect(row(page,'em-dash-frequency')).toContainText('Active');
  await expect(row(page,'no-em-dash').locator('input[type=checkbox]')).not.toBeChecked();
  await expect(row(page,'unslop-decision-model')).toContainText('Unavailable · set up local AI in AI settings');
  await expect(row(page,'unslop-decision-model').locator('input[type=checkbox]')).toBeDisabled();
  await page.getByLabel('Show non-applicable',{exact:true}).check();
  await expect(page.locator('.check-list')).toHaveCount(1);
  await expect(page.getByRole('heading',{name:/Not applicable/})).toHaveCount(0);
  await expect(row(page,'numeric-bound')).toBeVisible();
  await expect(row(page,'numeric-bound')).toHaveClass(/not-applicable/);
  await expect(row(page,'numeric-bound')).toContainText('Requires JSON');
  await expect(row(page,'numeric-bound').locator('.rule-scope')).toHaveText('Applies to: JSON, JSONL, YAML, CSV · records');
  await expect(row(page,'no-em-dash').locator('.rule-scope')).toHaveText('Applies to: Markdown, MDX, text, extracted text, and code comments · prose');
  await expect(row(page,'unslop-decision-model').locator('.rule-scope').first()).toHaveText('Applies to: Markdown, MDX, text, extracted text, and code comments · prose');
  await expect(row(page,'numeric-bound').locator('input[type=checkbox]')).toBeChecked();
  const search=page.getByRole('searchbox',{name:'Find a check'});
  await search.fill('engineering');
  await expect(row(page,'todo-date')).toBeVisible();
  await expect(row(page,'preferred-terms')).toHaveCount(0);
  await search.clear();
  const terms=row(page,'preferred-terms');
  await terms.locator('input[type=checkbox]').check();
  await terms.locator('.configure-check').click();
  await expect(page.locator('.rule-origin')).toContainText('Suite: standard · stable');
  await expect(page.locator('.rule-origin')).toContainText('Maintainer: OmniCaliber');
  const options=page.getByLabel('Options for omnicaliber/preferred-terms');
  await options.fill('{"terms":{"legacy":"current"}}');
  await page.getByRole('button',{name:'Close settings',exact:true}).click();
  await page.locator('#editor').fill('Use the legacy name.');
  await page.locator('#run-checks').click();
  await expect(page.locator('.finding')).toContainText('current');
  await terms.locator('.configure-check').click();
  await options.fill('{"terms":42}');
  await expect(page.locator('.settings-drawer .configuration-error')).not.toBeEmpty();
  await expect(page.locator('#run-checks')).toBeDisabled();
  await options.fill('{');
  await expect(page.locator('#run-checks')).toBeDisabled();
  await options.fill('{"terms":{"legacy":"current"}}');
  await page.locator('.settings-drawer .rule-policy > summary').click();
  await page.getByLabel('Severity for omnicaliber/preferred-terms',{exact:true}).selectOption('error');
  await page.getByRole('button',{name:'Close settings',exact:true}).click();
  await page.locator('#run-checks').click();
  await expect(page.locator('.finding .severity')).toHaveText('error');
  await page.locator('#exports > summary').click();
  const config=await exported(page,'Download configuration');
  expect(config.rules['omnicaliber/preferred-terms']).toEqual({severity:'error',options:{terms:{legacy:'current'}}});
});

test('baselines round-trip and remain scoped to each file after explicit runs',async({page})=>{
  await page.goto('./');
  await page.locator('#files').setInputFiles(['first.md','second.md'].map(name=>({name,mimeType:'text/markdown',buffer:Buffer.from('one — two')})));
  await page.locator('#run-checks').click();
  await expect(page.locator('.finding')).toHaveCount(1);
  await page.locator('#baseline-settings > summary').click();
  await page.getByRole('button',{name:'Accept current findings',exact:true}).click();
  await page.locator('#run-checks').click();
  await expect(page.locator('.finding')).toContainText('Accepted by the baseline');
  const baseline=await exported(page,'Download baseline');
  expect(baseline.entries['first.md']).toBeDefined();
  await page.getByRole('button',{name:/second.md/}).click();
  await expect(page.locator('.finding')).not.toContainText('Accepted by the baseline');
  await page.getByRole('button',{name:/first.md/}).click();
  await page.locator('#baseline-settings > summary').click();
  await page.getByRole('button',{name:'Clear baseline',exact:true}).click();
  await page.locator('#run-checks').click();
  await expect(page.locator('.finding')).not.toContainText('Accepted by the baseline');
  await page.getByLabel('Import baseline JSON').fill(JSON.stringify(baseline));
  await page.getByRole('button',{name:'Apply baseline',exact:true}).click();
  await page.locator('#run-checks').click();
  await expect(page.locator('.finding')).toContainText('Accepted by the baseline');
});

test('clearing credentials reports AI checks as not run',async({page})=>{
  await page.goto('./');
  await page.locator('#openrouter-settings').click();
  await page.locator('#key').fill('fixture-key');
  await page.getByRole('button',{name:'Close settings',exact:true}).click();
  await page.locator('.check-picker > summary').click();
  await row(page,'unslop-decision-model').locator('input[type=checkbox]').check();
  await page.locator('#openrouter-settings').click();
  await page.locator('#clear-key').click();
  await page.getByRole('button',{name:'Close settings',exact:true}).click();
  await page.locator('#run-checks').click();
  await expect(page.locator('#coverage')).toContainText('not run · AI provider unavailable');
  await page.locator('#baseline-settings > summary').click();
  await expect(page.locator('#baseline-settings')).toContainText('executed checks only');
});

test('OpenRouter runs only on click and preserves low-confidence evidence',async({page,context})=>{
  let calls=0;
  await context.route('https://openrouter.ai/api/alpha/decisions',async route=>{
    calls++;const body=route.request().postDataJSON();
    await route.fulfill({json:{answers:Object.fromEntries(Object.keys(body.questions).map(id=>[id,{type:'noul',noul:0.95}]))}});
  });
  await page.goto('./');
  await page.locator('#editor').fill('This sentence has several words for the glossary.');
  await page.locator('#openrouter-settings').click();
  await page.locator('#key').fill('fixture-key');
  await page.getByRole('button',{name:'Close settings',exact:true}).click();
  await page.locator('.check-picker > summary').click();
  const rule=row(page,'ubiquitous-language-decision-model');
  await rule.locator('input[type=checkbox]').check();
  await rule.locator('.configure-check').click();
  await page.locator('.settings-drawer .rule-policy > summary').click();
  await page.getByLabel('Minimum confidence for omnicaliber/ubiquitous-language-decision-model',{exact:true}).fill('0.99');
  await page.getByRole('button',{name:'Close settings',exact:true}).click();
  expect(calls).toBe(0);
  await expect(page.locator('.run-toolbar')).toContainText('Uses OpenRouter');
  await page.locator('#run-checks').click();
  await expect(page.locator('.finding').first()).toContainText('Below confidence threshold');
  expect(calls).toBeGreaterThan(0);
});

test('cancelling a remote batch retains local findings and marks remaining files',async({page,context})=>{
  let arrived,release;
  const started=new Promise(resolve=>arrived=resolve);
  const held=new Promise(resolve=>release=resolve);
  await context.route('https://openrouter.ai/**',async route=>{arrived();await held;await route.fulfill({status:401,body:'{}'}).catch(()=>{});});
  await page.goto('./');
  await page.locator('#files').setInputFiles(['first.md','second.md'].map(name=>({name,mimeType:'text/markdown',buffer:Buffer.from('A sentence — with several words.')})));
  await page.locator('#openrouter-settings').click();
  await page.locator('#key').fill('fixture-key');
  await page.getByRole('button',{name:'Close settings',exact:true}).click();
  await page.locator('.check-picker > summary').click();
  await row(page,'unslop-decision-model').locator('input[type=checkbox]').check();
  await page.locator('#run-checks').click();
  await started;
  await page.getByRole('button',{name:'Cancel',exact:true}).click();
  release();
  await expect(page.locator('.run-toolbar')).toContainText('Cancelled.');
  await expect(page.locator('.finding')).toHaveCount(1);
  await expect(page.locator('#coverage')).toContainText('incomplete');
  await page.getByRole('button',{name:/second.md/}).click();
  await expect(page.locator('.results-panel').first()).toContainText('Cancelled before');
});

for (const width of [1440,390]) {
  test(`settings drawers contain focus, preserve edits, and fit at ${width}px`,async({page})=>{
    await page.emulateMedia({reducedMotion:'reduce'});
    await page.setViewportSize({width,height:900});
    await page.goto('./');
    await page.locator('.check-picker > summary').click();
    const configure=row(page,'preferred-terms').locator('.configure-check');
    await configure.click();
    const drawer=page.getByRole('dialog',{name:'Configure preferred terms'});
    await expect(drawer).toBeVisible();
    await expect(page.getByRole('button',{name:'Close settings',exact:true})).toBeFocused();
    await page.keyboard.press('Shift+Tab');
    expect(await drawer.evaluate(element=>element.contains(document.activeElement))).toBe(true);
    const options=page.getByLabel('Options for omnicaliber/preferred-terms');
    await options.fill('{"terms":{"legacy":"current"}}');
    const bounds=await drawer.boundingBox();
    expect(Math.round(bounds.x+bounds.width)).toBe(width);
    expect(bounds.width).toBeLessThanOrEqual(width);
    await page.keyboard.press('Escape');
    await expect(drawer).toHaveCount(0);
    await expect(configure).toBeFocused();
    await configure.click();
    await expect(options).toHaveValue('{"terms":{"legacy":"current"}}');
    await page.getByRole('button',{name:'Close settings',exact:true}).click();
    await expect(row(page,'unslop-decision-model')).toContainText('Unavailable · set up local AI in AI settings');
    await expect(page.getByRole('button',{name:'Set up OpenRouter'})).toHaveCount(0);
    const connect=page.getByRole('button',{name:'AI settings',exact:true});
    await expect(connect).toHaveCount(1);
    await connect.click();
    await expect(page.getByRole('dialog',{name:'AI settings'})).toBeVisible();
    await page.locator('#key').fill('session-only-test-key');
    await page.locator('#budget').fill('0.02');
    await page.keyboard.press('Escape');
    await expect(connect).toBeFocused();
    await page.locator('#openrouter-settings').click();
    await expect(page.locator('#key')).toHaveValue('session-only-test-key');
    await expect(page.locator('#budget')).toHaveValue('0.02');
    await page.getByRole('button',{name:'Close settings',exact:true}).click();
    await expect(page.getByRole('dialog')).toHaveCount(0);
    expect(await page.evaluate(()=>document.body.style.overflow)).toBe('');
  });
}


test('check filters change visibility without changing enabled checks',async({page})=>{
  await page.goto('./');
  await page.locator('.check-picker > summary').click();
  const show=page.getByLabel('Show non-applicable',{exact:true});
  const search=page.getByLabel('Find a check',{exact:true});
  await expect(show).not.toBeChecked();
  await expect(row(page,'numeric-bound')).toHaveCount(0);
  await expect(row(page,'em-dash-frequency').locator('input[type=checkbox]')).toBeChecked();
  await expect(row(page,'unslop-decision-model')).toContainText('set up local AI in AI settings');
  await search.fill('JSONL');
  await expect(page.getByText('No checks match these filters.',{exact:true})).toBeVisible();
  await show.check();
  await expect(row(page,'numeric-bound')).toBeVisible();
  await expect(row(page,'no-em-dash')).toHaveCount(0);
  await search.fill('EM DASH');
  await expect(row(page,'no-em-dash')).toBeVisible();
  await expect(row(page,'em-dash-frequency').locator('input[type=checkbox]')).toBeChecked();
  await search.fill('');
  await expect(row(page,'numeric-bound')).toBeVisible();
  const count=await page.locator('.check-row').count();
  await expect(page.locator('.check-filters [role=status]')).toHaveText(`${count} of ${count} checks`);
});


test('example settings enable complementary local rules and preselect unavailable AI checks',async({page})=>{
  await page.goto('./');
  await page.locator('.check-picker > summary').click();
  for(const id of ['em-dash-frequency','preferred-terms','prose-placeholder','repeated-sentence','unused-suppression']) {
    await expect(row(page,id).locator('input[type=checkbox]')).toBeChecked();
  }
  await expect(row(page,'no-em-dash').locator('input[type=checkbox]')).not.toBeChecked();
  await expect(row(page,'unslop-decision-model').locator('input[type=checkbox]')).toBeChecked();
  await expect(row(page,'unslop-decision-model').locator('input[type=checkbox]')).toBeDisabled();
  await row(page,'em-dash-frequency').locator('.configure-check').click();
  await expect(page.getByLabel('Options for omnicaliber/em-dash-frequency')).toHaveValue(/"max_per_1000_words": 1/);
  await expect(page.getByRole('dialog')).toContainText('example settings');
  await page.getByRole('button',{name:'Close settings',exact:true}).click();
  await page.locator('#run-checks').click();
  await expect(page.locator('.finding')).toHaveCount(1);
  await expect(page.locator('.finding')).toContainText('per 1000 words');
  await page.locator('#examples').selectOption('records');
  for(const id of ['numeric-bound','date-interval','unique-values','json-schema']) {
    await expect(row(page,id).locator('input[type=checkbox]')).toBeChecked();
  }
  await page.locator('#run-checks').click();
  await expect(page.locator('.finding')).toHaveCount(2);
  await expect(page.locator('#errors')).toBeEmpty();
  await page.locator('#examples').selectOption('suppression');
  await expect(row(page,'no-em-dash').locator('input[type=checkbox]')).toBeChecked();
  await expect(row(page,'em-dash-frequency').locator('input[type=checkbox]')).not.toBeChecked();
});


test('acronym examples enable the ordering rule with their own known list',async({page})=>{
  await page.goto('./');
  await page.locator('#examples').selectOption('acronyms');
  await page.locator('.check-picker > summary').click();
  await expect(row(page,'acronym-expansion').locator('input[type=checkbox]')).toBeChecked();
  await page.locator('.check-picker > summary').click();
  await page.locator('#run-checks').click();
  await expect(page.locator('.finding')).toHaveCount(3);
  await expect(page.locator('.finding')).toContainText(['SARIF is used before its expansion','CI is never expanded','SARIF is expanded again'].map(text=>new RegExp(text)));
  await page.locator('#examples').selectOption('acronyms-known');
  await page.locator('#run-checks').click();
  await expect(page.locator('.finding')).toHaveCount(0);
  await expect(page.locator('#errors')).toBeEmpty();
});


test('document review separates the original file, extracted text, and run details',async({page})=>{
  await page.goto('./');
  await page.locator('#examples').selectOption('pdf');
  const original=page.getByRole('tab',{name:'Original file',exact:true});
  const extracted=page.getByRole('tab',{name:'Extracted text',exact:true});
  await expect(original).toHaveAttribute('aria-selected','true');
  await expect(page.locator('.file-queue')).toHaveCount(0);
  await expect(page.locator('.pdf-preview canvas')).toBeVisible();
  expect(await page.locator('.pdf-preview canvas').evaluate(canvas => {
    const pixels=canvas.getContext('2d').getImageData(0,0,canvas.width,canvas.height).data;
    return pixels.some((value,index)=>index%4!==3 && value<200);
  })).toBe(true);
  await page.locator('#run-checks').click();
  await expect(page.locator('.finding')).not.toHaveCount(0);
  await expect(extracted).toHaveAttribute('aria-selected','true');
  await expect(page.locator('.lab-evidence')).toBeVisible();
  await expect(page.locator('.pdf-preview')).not.toBeVisible();
  await expect(page.getByText('Extracted text will appear here after running checks.',{exact:false})).toHaveCount(0);
  await expect(page.locator('.run-details')).not.toHaveAttribute('open','');
  await original.click();
  await expect(page.locator('.lab-evidence')).not.toBeVisible();
  await page.locator('.finding').first().click();
  await expect(extracted).toHaveAttribute('aria-selected','true');
  await expect(page.locator('.finding').first()).toHaveAttribute('aria-pressed','true');
  await expect(page.locator('.lab-evidence mark')).not.toHaveCount(0);
  await original.focus();
  await page.keyboard.press('ArrowRight');
  await expect(extracted).toBeFocused();
  await page.locator('.run-details > summary').click();
  await expect(page.locator('.run-details')).toContainText('PDF scope');
  await expect(page.locator('.run-details')).toContainText('Input SHA-256');
});
