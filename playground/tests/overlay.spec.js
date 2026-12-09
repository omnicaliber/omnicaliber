import {test, expect} from '@playwright/test';

async function openClaims(page, source) {
  await page.goto('./');
  await expect(page.locator('#version')).toContainText('Wasm');
  await page.getByRole('tab', {name:'Edit source',exact:true}).click();
  await page.locator('#editor').fill(source);
  await page.locator('#run-checks').click();
  await page.getByRole('tab', {name:'Semantic overlay',exact:true}).click();
  await expect(page.locator('.run-toolbar')).toContainText('Run finished');
}

test('automatic extraction inspects real claims with zero findings, fragments, filters, and no requests', async ({page, context}) => {
  let remoteRequests = 0;
  await context.route('https://openrouter.ai/**', async route => { remoteRequests++; await route.abort(); });
  await openClaims(page, '🦀 The **café** &amp; tower are in Paris. Another fact.');
  await expect(page.locator('.concept').filter({hasText:'Claim ·'})).toHaveCount(2);
  await expect(page.locator('.finding')).toHaveCount(0);
  await page.locator('.concept').filter({hasText:'Claim ·'}).first().click();
  await expect(page.getByRole('tab', {name:'Semantic overlay',exact:true})).toHaveAttribute('aria-selected','true');
  await expect(page.locator('.document-panel #source')).toBeVisible();
  await expect(page.locator('#inspection-semantic .overlay-panel')).toBeVisible();
  await expect(page.locator('#inspection-results')).not.toBeVisible();
  await expect(page.locator('.document-panel .overlay-panel')).toHaveCount(0);
  await expect(page.locator('#source mark')).toHaveCount(3);
  expect(await page.locator('#source mark').allTextContents()).toEqual(['🦀 The ', 'café', ' &amp; tower are in Paris.']);
  await expect(page.locator('#concept-detail')).toHaveCount(0);
  await page.getByRole('button',{name:'View Claim properties',exact:true}).first().click();
  await expect(page.locator('#concept-detail')).toContainText('Not evaluated (not_requested)');
  await page.getByRole('button',{name:'Close properties',exact:true}).click();
  await page.getByLabel('Item type').selectOption('claim/Claim@1');
  await page.getByLabel('Analysis status').selectOption('not_requested');
  await page.locator('#editor').evaluate(el => {
    el.setSelectionRange(el.value.indexOf('Another'), el.value.length);
    el.dispatchEvent(new KeyboardEvent('keyup', {key:'ArrowRight', bubbles:true}));
  });
  await expect(page.locator('.concept').filter({hasText:'Claim ·'})).toHaveCount(1);
  await expect(page.locator('.concept').filter({hasText:'Claim ·'})).toContainText('Another fact.');
  await page.getByRole('button', {name:'Clear source selection filter'}).click();
  await expect(page.locator('.concept').filter({hasText:'Claim ·'})).toHaveCount(2);
  await page.locator('#exports > summary').click();
  const downloading = page.waitForEvent('download');
  await page.locator('#download-findings').click();
  const stream = await (await downloading).createReadStream(); const chunks=[];
  for await (const chunk of stream) chunks.push(chunk);
  expect(Buffer.concat(chunks).toString()).not.toContain('"overlay"');
  expect(remoteRequests).toBe(0);
  await page.locator('.check-picker > summary').click();
  await page.locator('input[value="omnicaliber/prose-placeholder"]').check();
  await page.locator('#run-checks').click();
  await page.getByRole('tab', {name:'Semantic overlay',exact:true}).click();
  await expect(page.locator('.concept').filter({hasText:'Claim ·'})).toHaveCount(2);
  await expect(page.locator('#concept-detail')).toHaveCount(0);
  await expect(page.locator('#source mark')).toHaveCount(0);
});

test('claims are owned by each input even when files have identical bytes', async ({page}) => {
  await openClaims(page, 'A fact.');
  await page.locator('#files').setInputFiles(['first.md','second.md'].map(name => ({name,mimeType:'text/markdown',buffer:Buffer.from('A fact.')})));
  await page.locator('#run-checks').click();
  await page.getByRole('tab', {name:'Semantic overlay',exact:true}).click();
  await expect(page.locator('.concept').filter({hasText:'Claim ·'})).toHaveCount(1);
  await page.locator('.concept').filter({hasText:'Claim ·'}).click();
  await expect(page.locator('#source mark')).toHaveCount(1);
  await page.getByRole('button', {name:/second.md/}).click();
  await expect(page.locator('.concept').filter({hasText:'Claim ·'})).toHaveCount(1);
  await expect(page.locator('#concept-detail')).toHaveCount(0);
  await expect(page.locator('#source mark')).toHaveCount(0);
  await expect(page.locator('.concept').filter({hasText:'Claim ·'})).toHaveCount(1);
  await page.getByRole('tab', {name:'Edit source',exact:true}).click();
  await page.locator('#editor').fill('');
  await page.locator('#run-checks').click();
  await page.getByRole('tab', {name:'Semantic overlay',exact:true}).click();
  await expect(page.locator('.concept').filter({hasText:'Claim ·'})).toHaveCount(0);
  await expect(page.locator('#overlay-status')).toHaveText('0 of 0 items');
  await expect(page.locator('#concepts')).toContainText('No overlay items yet');
});

test('real Wasm preserves failed and suppressed claims and evaluates gated verdicts', async ({page}) => {
  await page.goto('./');
  const result = await page.evaluate(async () => {
    const engine = await import('./engine/engine.js'); await engine.default();
    const config = {rules:{'omnicaliber/fact-check':{}},decisions:{max_retries:0}};
    const assumptions = {source:'test',budget_usd:1,models:{'typesafe/jev-1.14':{per_request:0.001,input_per_million:0,output_per_million:0,bytes_per_token:4,output_tokens:0}}};
    let calls=0;
    const response = status => body => {
      calls++;
      return {cancel:()=>{},response:Promise.resolve({head:{status,retry_after:null},body:async()=>JSON.stringify({answers:Object.fromEntries(Object.entries(body.questions).map(([id,q])=>[id,q.type==='score'?{type:'score',score:0.9}:{type:'noul',noul:id==='contradicted'||id==='prior_contradicted'?0.02:0.98}]))})})};
    };
    const run = new engine.BrowserRun();
    const success=await run.execute('The **café** is in Paris.',config,assumptions,false,response(200));
    const failed=await run.execute('A different fact.',config,assumptions,false,response(401));
    const suppressed=await run.execute('<!-- omnicaliber-disable-next-line omnicaliber/fact-check -->\nPrivate fact.',config,assumptions,false,response(200));
    run.free(); return {success,failed,suppressed,calls};
  });
  expect(result.calls).toBe(3);
  expect(result.success.overlay.captures[0].concepts[0]).toMatchObject({status:'completed',verification:'supported',properties:{open_world_suitable:{value:true},salience:{value:0.9}}});
  expect(result.failed.findings).toHaveLength(0);
  expect(result.failed.overlay.captures[0]).toMatchObject({extraction:'present',concepts:[{status:'failed',verification:'not_requested'}]});
  expect(result.suppressed.overlay.captures[0]).toMatchObject({extraction:'present',suppressed_candidates:1,concepts:[]});
});

test('real Wasm reports a strong false prior without calling the verifier', async ({page}) => {
  await page.goto('./');
  const result = await page.evaluate(async () => {
    const engine = await import('./engine/engine.js'); await engine.default();
    const assumptions = {source:'test',budget_usd:1,models:{'typesafe/jev-1.14':{per_request:0.001,input_per_million:0,output_per_million:0,bytes_per_token:4,output_tokens:0}}};
    const answers = {open_world_suitable:0.98,prior_contradicted:0.97,supported:0.98,contradicted:0.02};
    let calls=0;
    const respond = body => {
      calls++;
      return {cancel:()=>{},response:Promise.resolve({head:{status:200,retry_after:null},body:async()=>JSON.stringify({answers:Object.fromEntries(Object.entries(body.questions).map(([id,q])=>[id,q.type==='score'?{type:'score',score:0.9}:{type:'noul',noul:answers[id]}]))})})};
    };
    const run = new engine.BrowserRun();
    try {
      const gated=await run.execute('The sky is green.',{rules:{'omnicaliber/fact-check':{}},decisions:{max_retries:0}},assumptions,false,respond);
      const gatedCalls=calls;
      const verified=await run.execute('The sky is green.',{rules:{'omnicaliber/fact-check':{options:{fact_check:{prior_contradiction_threshold:null}}}},decisions:{max_retries:0}},assumptions,false,respond);
      return {gated,gatedCalls,verified,verifiedCalls:calls-gatedCalls};
    } finally {run.free();}
  });
  expect(result.gatedCalls).toBe(1);
  expect(result.gated.overlay.captures[0].concepts[0]).toMatchObject({verification:'prior_contradicted',properties:{prior_contradicted:{value:0.97}}});
  expect(result.gated.findings).toHaveLength(1);
  expect(result.gated.findings[0]).toMatchObject({rule_id:'omnicaliber/fact-check'});
  expect(result.gated.findings[0].message).toContain('The verifier was not called');
  expect(result.verifiedCalls).toBe(2);
  expect(result.verified.overlay.captures[0].concepts[0]).toMatchObject({verification:'supported'});
});

test('editing invalidates an in-flight overlay and rejects its late result', async ({page, context}) => {
  let arrived;
  const started = new Promise(resolve => {arrived=resolve;});
  let release;
  const held = new Promise(resolve => {release=resolve;});
  await context.route('https://openrouter.ai/**', async route => { arrived(); await held; await route.fulfill({status:401,body:'{}'}).catch(()=>{}); });
  await openClaims(page,'An old fact.');
  await page.locator('#openrouter-settings').click();
  await page.locator('#key').fill('test-key');
  await page.getByRole('button',{name:'Close settings',exact:true}).click();
  await page.locator('.check-picker > summary').click();
  await page.locator('input[value="omnicaliber/fact-check"]').check();
  await page.locator('#run-checks').click();
  await page.getByRole('tab', {name:'Semantic overlay',exact:true}).click();
  await started;
  await page.getByRole('button',{name:'Cancel',exact:true}).click();
  await page.locator('#openrouter-settings').click();
  await page.locator('#clear-key').click();
  await page.getByRole('button',{name:'Close settings',exact:true}).click();
  await page.getByRole('tab', {name:'Edit source',exact:true}).click();
  await page.locator('#editor').fill('New text.');
  release();
  await page.locator('#run-checks').click();
  await page.getByRole('tab', {name:'Semantic overlay',exact:true}).click();
  await expect(page.locator('#run-checks')).toBeEnabled();
  await expect(page.locator('.concept').filter({hasText:'Claim ·'})).toHaveCount(1);
  await expect(page.locator('.concept').filter({hasText:'Claim ·'})).toContainText('New text.');
  await expect(page.locator('.concept').filter({hasText:'Claim ·'})).toContainText('AI not run');
  await expect(page.locator('#source mark')).toHaveCount(0);
});

test('explicit runs update candidates without filtering by the caret', async ({page}) => {
  await openClaims(page, '');
  await page.getByRole('tab', {name:'Edit source',exact:true}).click();
  await page.locator('#editor').pressSequentially('A typed fact.');
  await expect(page.locator('.concept')).toHaveCount(0);
  await page.locator('#run-checks').click();
  await page.getByRole('tab', {name:'Semantic overlay',exact:true}).click();
  await expect(page.locator('.concept').filter({hasText:'Claim ·'})).toHaveCount(1);
  await expect(page.locator('.concept').filter({hasText:'Claim ·'})).toContainText('A typed fact.');
});


test('overlay showcases parser structure, properties, parents and source without fetching targets', async ({page, context}) => {
  const external = [];
  await context.route('https://example.com/**', async route => { external.push(route.request().url()); await route.abort(); });
  await page.goto('./');
  await page.getByRole('tab', {name:'Edit source',exact:true}).click();
  await page.locator('#editor').fill('# 🦀 Heading\n\nRead [the guide](https://example.com/guide "Guide").\n\n![Diagram](https://example.com/diagram.png)\n\n- One item\n\n```rust\nlet x = 1;\n```');
  await page.locator('#run-checks').click();
  await page.getByRole('tab', {name:'Semantic overlay',exact:true}).click();
  await page.getByLabel('Item type').selectOption('markdown/Heading');
  await expect(page.locator('.concept')).toHaveCount(1);
  await page.locator('.concept').click();
  await page.getByRole('button',{name:'View Heading properties',exact:true}).click();
  await expect(page.locator('#concept-detail')).toContainText('level');
  await expect(page.locator('#concept-detail dd')).toHaveText('1');
  await expect(page.locator('#source mark')).toContainText('# 🦀 Heading');
  await page.getByRole('button',{name:'Close properties',exact:true}).click();
  await page.getByLabel('Item type').selectOption('markdown/Link');
  await page.locator('.concept').click();
  await page.getByRole('button',{name:'View Link properties',exact:true}).click();
  await expect(page.locator('#concept-detail')).toContainText('https://example.com/guide');
  await expect(page.locator('#source mark')).toHaveText('[the guide](https://example.com/guide "Guide")');
  await page.getByRole('button', {name:'Inspect parser parent'}).click();
  await expect(page.locator('#drawer-title')).toHaveText('Paragraph properties');
  await page.getByRole('button',{name:'Close properties',exact:true}).click();
  await page.getByLabel('Item type').selectOption('markdown/Image');
  await page.locator('.concept').click();
  await page.getByRole('button',{name:'View Image properties',exact:true}).click();
  await expect(page.locator('#concept-detail')).toContainText('https://example.com/diagram.png');
  await page.getByRole('button',{name:'Close properties',exact:true}).click();
  await page.getByLabel('Item type').selectOption('markdown/CodeBlock');
  await page.locator('.concept').click();
  await page.getByRole('button',{name:'View Code Block properties',exact:true}).click();
  await expect(page.locator('#concept-detail')).toContainText('rust');
  await page.getByRole('button',{name:'Close properties',exact:true}).click();
  await page.getByRole('tab', {name:'Edit source',exact:true}).click();
  await page.locator('#editor').fill('## Updated heading');
  await page.locator('#run-checks').click();
  await page.getByRole('tab', {name:'Semantic overlay',exact:true}).click();
  await page.getByLabel('Item type').selectOption('markdown/Heading');
  await expect(page.locator('.concept')).toContainText('Updated heading');
  await expect(page.locator('#concept-detail')).toHaveCount(0);
  expect(external).toEqual([]);
});


test('default overlay reports engine errors and recovers after editing', async ({page}) => {
  await page.goto('./');
  await page.getByRole('tab', {name:'Edit source',exact:true}).click();
  await page.locator('#editor').fill('x'.repeat(256 * 1024 + 1));
  await page.locator('#run-checks').click();
  await page.getByRole('tab', {name:'Semantic overlay',exact:true}).click();
  await expect(page.locator('#overlay-status')).toHaveText('Analysis incomplete');
  await expect(page.locator('.overlay-panel [role="alert"]')).toContainText('256');
  await expect(page.locator('.concept')).toHaveCount(0);
  await page.getByRole('tab', {name:'Edit source',exact:true}).click();
  await page.locator('#editor').fill('# Recovered');
  await page.locator('#run-checks').click();
  await page.getByRole('tab', {name:'Semantic overlay',exact:true}).click();
  await expect(page.locator('.concept').filter({hasText:'Heading ·'})).toHaveCount(1);
  await expect(page.locator('.overlay-panel [role="alert"]')).toHaveCount(0);
});

test('results and semantic overlay share the source beside one inspector', async ({page}) => {
  await page.goto('./');
  await page.locator('#run-checks').click();
  await page.locator('.finding').first().click();
  await expect(page.locator('#source mark')).not.toHaveCount(0);
  const results = page.getByRole('tab', {name:'Results',exact:true});
  const semantic = page.getByRole('tab', {name:'Semantic overlay',exact:true});
  await results.focus();
  await page.keyboard.press('ArrowRight');
  await expect(semantic).toBeFocused();
  await expect(page.locator('#inspection-results')).not.toBeVisible();
  await page.getByLabel('Item type').selectOption('markdown/Heading');
  await page.locator('.concept').first().click();
  await expect(page.locator('#source mark')).toContainText('A closer look');
  await expect(page.locator('#concept-detail')).toHaveCount(0);
  await expect(page.locator('.document-panel')).toBeVisible();
  await results.click();
  await expect(page.locator('#inspection-semantic')).not.toBeVisible();
  await page.locator('.finding').first().click();
  await expect(page.locator('#source mark')).toHaveText('—');
  await expect(page.locator('.document-panel .overlay-panel')).toHaveCount(0);
});

for (const width of [1440, 390]) {
  test(`semantic properties drawer preserves source selection and returns focus at ${width}px`, async ({page}) => {
    await page.setViewportSize({width,height:844});
    await openClaims(page, '# Heading');
    await page.getByLabel('Item type').selectOption('markdown/Heading');
    const properties=page.getByRole('button',{name:'View Heading properties',exact:true});
    await properties.click();
    const drawer=page.getByRole('dialog',{name:'Heading properties',exact:true});
    await expect(drawer).toBeVisible();
    await expect(drawer.locator('dd')).toHaveText('1');
    const close=page.getByRole('button',{name:'Close properties',exact:true});
    await close.focus();
    await page.keyboard.press('Shift+Tab');
    expect(await drawer.evaluate(element=>element.contains(document.activeElement))).toBe(true);
    await page.keyboard.press('Escape');
    await expect(drawer).toHaveCount(0);
    await expect(properties).toBeFocused();
    await expect(page.locator('#source mark')).toHaveText('# Heading');
    await expect(page.locator('.overlay-extraction')).not.toHaveAttribute('open','');
    await expect(page.getByText('Extraction scope',{exact:true})).toHaveCount(0);
    expect(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth)).toBe(true);
  });
}

for (const sample of ['brand-ad', 'pdf', 'docx']) {
  test(`extracted claims navigate source evidence for ${sample}`, async ({page}) => {
    test.setTimeout(90000);
    await page.goto('./');
    await page.locator('#examples').selectOption(sample);
    await page.locator('#run-checks').click();
    await expect(page.locator('.run-toolbar')).toContainText('Run finished', {timeout:80000});
    await page.getByRole('tab', {name:'Semantic overlay',exact:true}).click();
    const claims = page.locator('.concept').filter({hasText:'Claim ·'});
    await expect(claims).not.toHaveCount(0);
    await claims.first().click();
    if (sample === 'brand-ad') {
      await expect(page.locator('.image-evidence rect')).not.toHaveCount(0);
      await page.getByRole('tab', {name:'Extracted text',exact:true}).click();
    }
    await expect(page.locator('.lab-evidence mark')).not.toHaveCount(0);
    await expect(page.locator('.overlay-panel')).toContainText('Claims come from extracted text');
    await page.getByRole('button', {name:'View Claim properties',exact:true}).first().click();
    await expect(page.locator('#concept-detail')).toContainText('Not evaluated');
  });
}

test('remote extracted claims use literal prose and preserve failed evaluations', async ({page}) => {
  await page.goto('./');
  const result = await page.evaluate(async () => {
    const engine = await import('./engine/engine.js'); await engine.default();
    const config = {rules:{'omnicaliber/fact-check':{}},decisions:{max_retries:0}};
    const assumptions = {source:'test',budget_usd:1,models:{'typesafe/jev-1.14':{per_request:0.001,input_per_million:0,output_per_million:0,bytes_per_token:4,output_tokens:0}}};
    const run = new engine.BrowserRun();
    const source = '`Paris is in France.`';
    const respond = status => body => ({cancel:()=>{},response:Promise.resolve({head:{status,retry_after:null},body:async()=>JSON.stringify({answers:Object.fromEntries(Object.entries(body.questions).map(([id,q])=>[id,q.type==='score'?{type:'score',score:0.9}:{type:'noul',noul:id==='contradicted'||id==='prior_contradicted'?0.02:0.98}]))})})});
    try {
      const success = await run.execute(source,config,assumptions,false,respond(200),{extracted_text:true});
      const failed = await run.execute(source,config,assumptions,false,respond(401),{extracted_text:true});
      return {success,failed};
    } finally {run.free();}
  });
  expect(result.success.representation).toBe('extracted-text');
  expect(result.success.overlay.captures).toHaveLength(1);
  expect(result.success.overlay.captures[0].concepts[0]).toMatchObject({status:'completed',verification:'supported'});
  expect(result.failed.overlay.captures[0].concepts[0]).toMatchObject({status:'failed'});
});

test('audio claim selection retains transcript intervals and seeks the recording', async ({page}) => {
  await page.addInitScript(() => {
    const NativeWorker = window.Worker;
    window.Worker = class extends NativeWorker {
      postMessage(message, ...rest) {
        if (message?.request?.task === 'audio') {
          const text = 'Our brand guarantees results.';
          queueMicrotask(() => this.dispatchEvent(new MessageEvent('message', {data:{result:{
            model:'test transcript fixture',
            extraction:{text,segments:[{start:0,end:text.length,label:'Transcript 1–2s',time:[1,2]}],omissions:['Fixture transcript; recognition is not tested.']},
          }}})));
          return;
        }
        super.postMessage(message, ...rest);
      }
    };
  });
  await page.goto('./');
  await page.locator('#examples').selectOption('audio');
  await page.locator('#run-checks').click();
  await expect(page.locator('.run-toolbar')).toContainText('Run finished');
  await page.getByRole('tab', {name:'Semantic overlay',exact:true}).click();
  await page.locator('.concept').filter({hasText:'Claim ·'}).first().click();
  await expect(page.locator('.lab-evidence mark')).toHaveText('Our brand guarantees results.');
  await page.getByRole('button', {name:'Seek to 1.0s',exact:true}).click();
  await expect(page.locator('audio')).toBeVisible();
  await expect.poll(() => page.locator('audio').evaluate(audio => audio.currentTime)).toBe(1);
});

test('PDF checks send extracted claims to the enabled remote verifier', async ({page,context}) => {
  let calls = 0;
  await context.route('https://openrouter.ai/**', async route => {
    const body = route.request().postDataJSON();
    if ('supported' in body.questions) calls++;
    await route.fulfill({status:200,contentType:'application/json',body:JSON.stringify({answers:Object.fromEntries(Object.entries(body.questions).map(([id,q])=>[id,q.type==='score'?{type:'score',score:0.9}:{type:'noul',noul:id==='contradicted'||id==='prior_contradicted'?0.02:0.98}]))})});
  });
  await page.goto('./');
  await page.locator('#examples').selectOption('pdf');
  await page.locator('#openrouter-settings').click();
  await page.locator('#key').fill('fixture-key');
  await page.getByRole('button',{name:'Close settings',exact:true}).click();
  await page.locator('.check-picker > summary').click();
  await page.locator('input[value="omnicaliber/fact-check"]').check();
  await page.locator('#run-checks').click();
  await expect(page.locator('.run-toolbar')).toContainText('Run finished');
  await page.getByRole('tab',{name:'Semantic overlay',exact:true}).click();
  await expect(page.locator('.concept').filter({hasText:'AI completed'}).first()).toBeVisible();
  expect(calls).toBeGreaterThan(0);
});
