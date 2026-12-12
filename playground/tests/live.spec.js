import {test, expect} from '@playwright/test';

async function open(page, name) {
  await page.goto('./');
  const ids={'Structured data':'records','Images & charts':'ocr','Documents':'pdf','Across artifacts':'relationships'};
  await page.locator('#examples').selectOption(ids[name]);
}
async function run(page) {
  await page.locator('#run-checks').click();
  await expect(page.locator('.run-toolbar')).toContainText('Run finished', {timeout:90000});
}
async function setRules(page, rules) {
  await page.locator('.check-picker > summary').click();
  while (await page.locator('.check-list input[type=checkbox]:checked').count()) await page.locator('.check-list input[type=checkbox]:checked').first().uncheck();
  for (const [id, options] of Object.entries(rules)) {
    const rule=page.locator(`[data-rule="${id}"]`);
    await rule.locator('input[type=checkbox]').check();
    await rule.locator('.configure-check').click();
    await page.getByLabel(`Options for ${id}`).fill(JSON.stringify(options));
    await page.getByRole('button',{name:'Close settings',exact:true}).click();
  }
  await page.locator('.check-picker > summary').click();
}

test('records preserve exact decimals, invalid sibling errors, and related source evidence', async ({page}) => {
  await open(page, 'Structured data');
  await run(page);
  await expect(page.locator('.finding')).toHaveCount(2);
  await page.locator('.finding').first().click();
  await expect(page.locator('.lab-evidence')).toContainText('9007199254740993.0');
  await expect(page.locator('.lab-evidence mark')).not.toHaveCount(0);
  await page.getByRole('tab',{name:'Edit source',exact:true}).click();
  await page.locator('#record-source').fill('invalid\n{"lower":5,"upper":1,"start":"2024-03-01","end":"2024-02-29"}');
  await run(page);
  await expect(page.locator('.finding')).toHaveCount(2);
  await expect(page.locator('#errors')).toContainText('JSONL line 1');
  await setRules(page, {'omnicaliber/unique-values':{unique:{key:'$.sku'}}});
  await page.getByRole('tab',{name:'Edit source',exact:true}).click();
  await page.locator('#record-source').fill('{"sku":"🦀"}\n{"sku":"🦀"}');
  await run(page);
  await expect(page.locator('.finding')).toHaveCount(1);
  await page.locator('.finding').click();
  await expect(page.locator('.lab-evidence mark')).toHaveCount(2);
  await expect(page.locator('.lab-evidence mark')).toHaveText(['"🦀"','"🦀"']);
});

test('structured formats and schema policies use the real Wasm runner', async ({page}) => {
  await open(page,'Structured data');
  await setRules(page, {'omnicaliber/json-schema':{schema:{type:'object',required:['name'],properties:{name:{type:'string',minLength:1}}}}});
  for (const [format,source] of [['json','{"name":""}'],['yaml','name: ""'],['csv','name\n""']]) {
    await page.locator('#files').setInputFiles({name:`records.${format}`,mimeType:'text/plain',buffer:Buffer.from(source)});
    await run(page);
    await expect(page.locator('.finding')).toHaveCount(1);
  }

});

test('OCR uses same-origin assets and findings select original word boxes', async ({page,context}) => {
  test.setTimeout(90000);
  const external = [];
  context.on('request', request => {if(new URL(request.url()).origin !== new URL(process.env.DEMO_URL || 'http://127.0.0.1:4173').origin)external.push(request.url());});
  await open(page,'Images & charts');
  await run(page);
  await expect(page.locator('.finding')).toHaveCount(1);
  await page.locator('.finding').click();
  await expect(page.locator('.image-evidence rect')).not.toHaveCount(0);
  await expect(page.locator('.segment-list')).toContainText('OCR word');
  expect(external).toEqual([]);
});

test('PDF and DOCX retain findings and disclose extraction scope', async ({page}) => {
  await open(page,'Documents');
  for (const kind of ['PDF','DOCX']) {
    await page.locator('#examples').selectOption(kind.toLowerCase());
    await run(page);
    await expect(page.locator('.finding')).not.toHaveCount(0);
    await expect(page.locator('.run-details')).not.toHaveAttribute('open','');
    await page.locator('.run-details > summary').click();
    await expect(page.locator('.run-details')).toContainText(`${kind} scope`);
    await page.locator('.finding').first().click();
    await expect(page.locator('.lab-evidence mark')).not.toHaveCount(0);
    await expect(page.locator('.segment-list')).toContainText(kind === 'PDF' ? 'PDF page 1' : 'original node locations unavailable');
  }
  await page.locator('#files').setInputFiles({name:'broken.pdf',mimeType:'application/pdf',buffer:Buffer.from('not a PDF')});
  await page.locator('#run-checks').click();
  await expect(page.locator('#errors')).toBeVisible();
  await expect(page.locator('.finding')).toHaveCount(0);
});

test('a scanned page is rendered, read with OCR, and checked beside native text', async ({page}) => {
  test.setTimeout(90000);
  await page.goto('./');
  await page.locator('#examples').selectOption('scanned');
  await run(page);
  const findings=page.locator('.finding');
  await expect(findings).toHaveCount(3);
  const chain='Extracted by pdf-rendered-pages → image-ocr';
  await expect(findings.filter({hasText:'Extracted by pdf-text'})).toHaveCount(1);
  await expect(findings.filter({hasText:chain})).toHaveCount(2);
  await expect(page.locator('#errors')).toBeEmpty();
  await findings.filter({hasText:chain}).filter({hasText:'utilize'}).click();
  await expect(page.locator('.lab-evidence mark')).toHaveText('utilize');
  await expect(page.locator('.segment-list')).toContainText('PDF page 2: OCR word: utilize');
  await page.getByRole('tab',{name:'Original file',exact:true}).click();
  await expect(page.locator('.pdf-pagination')).toContainText('Page 2 of 2');
  // The box covers the word: 78 x 24 pixels near (384, 159) on the rendered page.
  const box=page.locator('.page-evidence rect');
  await expect(box).toHaveCount(1);
  expect(Math.abs(Number(await box.getAttribute('x'))-384)).toBeLessThan(10);
  expect(Math.abs(Number(await box.getAttribute('y'))-159)).toBeLessThan(10);
  await page.getByRole('button',{name:'Previous PDF page',exact:true}).click();
  await expect(box).toHaveCount(0);
  await page.locator('.native-examples > summary').click();
  await expect(page.locator('.example-command')).toContainText('examples/pdf/scanned.json');
});

test('a page that OCR cannot read leaves the run incomplete and keeps other findings', async ({page,context}) => {
  await context.route('**/eng.traineddata.gz',route=>route.abort());
  await page.goto('./');
  await page.locator('#examples').selectOption('scanned');
  await run(page);
  await expect(page.locator('.finding')).toHaveCount(1);
  await expect(page.locator('#status')).toHaveText('1 finding · 1 failed');
  await expect(page.locator('#errors')).toContainText('Page 2 extraction failed');
});

test('cancellation and capability switches reject late model results', async ({page}) => {
  await page.route('https://huggingface.co/**', route => new Promise(resolve=>setTimeout(async()=>{await route.abort();resolve();},1000)));
  await open(page,'Across artifacts');
  await page.locator('#run-checks').click();
  await page.getByRole('button',{name:'Cancel',exact:true}).click();
  await expect(page.locator('.results-panel').first()).toContainText('Cancelled before this file completed');
  await page.locator('#examples').selectOption('records');
  await run(page);
  await expect(page.locator('.finding')).toHaveCount(2);
});

test('extracted text is literal prose, including Markdown syntax and suppression-looking text', async ({page}) => {
  await page.goto('./');
  const report=await page.evaluate(async()=>{
    const engine=await import('./engine/engine.js');await engine.default();
    // The public engine entry exposes the real native bindings for parity checks.
    return engine.lintExtracted('`Visible — text`\n<!-- omnicaliber-disable omnicaliber/no-em-dash -->\nMore — text.', JSON.stringify({rules:{'omnicaliber/no-em-dash':{}}}));
  });
  expect(report.findings.filter(finding=>finding.rule_id==='omnicaliber/no-em-dash')).toHaveLength(2);
});

for (const action of ['cancel', 'switch']) {
  test(`OCR ${action} terminates its worker during language initialization`, async ({page,context}) => {
    let release;
    const held = new Promise(resolve => {release = resolve;});
    let requested;
    const loading = new Promise(resolve => {requested = resolve;});
    await context.route('**/eng.traineddata.gz', async route => {requested();await held;await route.abort();});
    try {
      await open(page,'Images & charts');
          await page.locator('#run-checks').click();
      await loading;
      expect(page.workers().filter(worker=>worker.url().endsWith('/runtime/tesseract-worker.js')).length).toBeGreaterThan(0);
      if (action === 'cancel') {
        await page.getByRole('button',{name:'Cancel',exact:true}).click();
        await expect(page.locator('.results-panel').first()).toContainText('Cancelled before this file completed');
      } else {
        await page.getByRole('button',{name:'Cancel',exact:true}).click();
        await page.locator('#examples').selectOption('records');
      }
      await expect.poll(() => page.workers().filter(worker=>worker.url().endsWith('/runtime/tesseract-worker.js')).length).toBe(0);
    } finally {release();}
  });
}

test('OCR language download failures settle and terminate the worker', async ({page,context}) => {
  const errors=[];
  page.on('pageerror',error=>errors.push(error.message));
  await context.route('**/eng.traineddata.gz',route=>route.abort());
  await open(page,'Images & charts');
  await page.locator('#run-checks').click();
  await expect(page.locator('#errors')).toContainText('OCR failed');
  await expect(page.locator('#run-checks')).toBeEnabled();
  await expect.poll(()=>page.workers().filter(worker=>worker.url().endsWith('/runtime/tesseract-worker.js')).length).toBe(0);
  expect(errors).toEqual([]);
});

test('a failed chart model preserves completed OCR findings from the same image',async({page,context})=>{
  await context.route('https://huggingface.co/**',route=>route.abort());
  await open(page,'Images & charts');
  await page.locator('.check-picker > summary').click();
  await page.locator('input[value="browser/chart-type"]').check();
  await run(page);
  await expect(page.locator('.finding')).toHaveCount(1);
  await expect(page.locator('#errors')).toContainText('Chart classification incomplete');
  await page.locator('#baseline-settings > summary').click();
  await expect(page.getByRole('button',{name:'Accept current findings',exact:true})).toBeDisabled();
  await expect(page.getByRole('button',{name:'Download baseline',exact:true})).toBeDisabled();
  await expect(page.locator('#baseline-settings')).toContainText('Some selected checks did not complete');
});
