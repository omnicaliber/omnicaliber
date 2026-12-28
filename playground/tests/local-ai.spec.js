import {test, expect} from '@playwright/test';

async function mockChrome(page, {availability='available', fail=false, pending=false}={}) {
  await page.addInitScript(({availability,fail,pending})=>{
    let state=availability;
    globalThis.chromeCalls={created:0,decided:0,destroyed:0,states:[]};
    globalThis.DecisionModel={
      availability:async()=>state,
      create:async({questions,signal,monitor})=>{
        chromeCalls.created++;
        if(fail) throw new Error('Local model could not load');
        state='available';
        if(monitor) {
          const target=new EventTarget();monitor(target);
          target.dispatchEvent(new ProgressEvent('downloadprogress',{loaded:1,total:1}));
        }
        return {
          decide:async(input,{signal})=>{
            chromeCalls.decided++;chromeCalls.states.push(input);
            if(pending) return new Promise((_,reject)=>signal.addEventListener('abort',()=>reject(new DOMException('Cancelled','AbortError')),{once:true}));
            return Object.fromEntries(questions.map(q=>[q.id,{id:q.id,label:'true',confidence:0.1,probabilities:q.type==='score'?{'0':0.1,'1':0.9}:q.id==='contradicted'?{true:0.02,false:0.98}:{true:0.98,false:0.02}}]));
          },
          destroy:()=>chromeCalls.destroyed++,
        };
      },
    };
  },{availability,fail,pending});
}
async function enableClaims(page) {
  await page.locator('.check-picker > summary').click();
  await page.locator('input[value="omnicaliber/fact-check"]').check();
}

test('missing local AI is visible with setup instructions and no automatic download',async({page})=>{
  await page.addInitScript(()=>{delete globalThis.DecisionModel;});
  await page.goto('./');
  await expect(page.locator('.ai-provider-states')).toContainText('Local AI: Unavailable');
  await expect(page.locator('.ai-provider-states')).toContainText('OpenRouter: Not configured');
  await page.getByRole('button',{name:'AI settings',exact:true}).click();
  await expect(page.getByRole('link',{name:'Enable local AI'})).toHaveAttribute('href','https://chromestatus.com/feature/5155080092385280');
  await expect(page.getByRole('dialog',{name:'AI settings'})).toContainText('chrome://flags/#decisions-api');
});

test('model preparation is explicit and makes the automatic fallback ready',async({page})=>{
  await mockChrome(page,{availability:'downloadable'});
  await page.goto('./');
  await page.locator('#examples').selectOption('markdown');
  await expect(page.locator('.ai-provider-states')).toContainText('Local AI: Download needed');
  await page.getByRole('button',{name:'AI settings',exact:true}).click();
  expect(await page.evaluate(()=>chromeCalls.created)).toBe(0);
  await expect(page.getByRole('link',{name:'Enable local AI'})).toHaveCount(0);
  await expect(page.locator('.checks-panel')).not.toContainText('chrome://flags');
  await page.getByRole('button',{name:'Download AI model',exact:true}).click();
  await expect(page.locator('.local-ai-status strong')).toHaveText('Local AI ready');
  expect(await page.evaluate(()=>chromeCalls)).toMatchObject({created:1,decided:0,destroyed:1});
  await page.getByRole('button',{name:'Close settings',exact:true}).click();
  await enableClaims(page);
  await expect(page.locator('input[value="omnicaliber/fact-check"]')).toBeChecked();
});

for(const sample of ['markdown','brand-ad','claims']) {
  test(`no-key claim review for ${sample} uses Chrome locally with model provenance`,async({page,context})=>{
    let remote=0;
    await context.route('https://openrouter.ai/**',route=>{remote++;return route.abort();});
    await mockChrome(page);
    await page.goto('./');
    if(sample==='markdown') await page.locator('#examples').selectOption('markdown');
    if(sample==='claims') {
      await page.getByRole('button',{name:'Inspect a claim'}).click();
      await expect(page.locator('#examples')).toHaveValue('claims');
    }
    if(sample==='brand-ad') {
      await page.locator('#examples').selectOption(sample);
      await expect(page.getByRole('heading',{name:'brand-ad.png',exact:true})).toBeVisible();
    }
    await expect(page.locator('.ai-provider-states')).toContainText('Local AI: Ready · In use');
    expect(await page.evaluate(()=>chromeCalls.created)).toBe(0);
    if(sample!=='claims') await enableClaims(page);
    await expect(page.locator('.run-toolbar')).toContainText('Uses Chrome Decisions API');
    await page.locator('#run-checks').click();
    await expect(page.locator('.run-toolbar')).toContainText('Run finished',{timeout:90000});
    await page.getByRole('tab',{name:'Semantic overlay',exact:true}).click();
    await expect(page.locator('.concept').filter({hasText:'AI completed'}).first()).toBeVisible();
    await page.getByRole('button',{name:'View Claim properties',exact:true}).first().click();
    await expect(page.locator('#concept-detail')).toContainText('chrome/decisions-api');
    const calls=await page.evaluate(()=>chromeCalls);
    expect(calls.decided).toBeGreaterThan(0);
    expect(calls.destroyed).toBe(calls.created);
    expect(remote).toBe(0);
  });
}

test('a configured OpenRouter key wins even when Chrome is ready',async({page,context})=>{
  let remote=0;
  await context.route('https://openrouter.ai/**',route=>{remote++;return route.fulfill({status:401,body:'{}'});});
  await mockChrome(page);
  await page.goto('./');
  await page.locator('#examples').selectOption('markdown');
  await page.locator('#openrouter-settings').click();
  await page.locator('#key').fill('fixture-key');
  await page.getByRole('button',{name:'Close settings',exact:true}).click();
  await expect(page.locator('.ai-provider-states')).toContainText('OpenRouter: Configured · In use');
  await expect(page.locator('.ai-provider-states')).toContainText('Local AI: Ready');
  await expect(page.locator('.ai-provider-states')).not.toContainText('Local AI: Ready · In use');
  await enableClaims(page);
  await page.locator('#run-checks').click();
  await expect(page.locator('.run-toolbar')).toContainText('Run finished');
  expect(remote).toBeGreaterThan(0);
  expect(await page.evaluate(()=>chromeCalls.created)).toBe(0);
  await expect(page.locator('#errors')).not.toBeEmpty();
});

test('local model failures remain visible beside deterministic findings',async({page})=>{
  await mockChrome(page,{fail:true});
  await page.goto('./');
  await page.locator('#examples').selectOption('markdown');
  await enableClaims(page);
  await page.locator('#run-checks').click();
  await expect(page.locator('.run-toolbar')).toContainText('Run finished');
  await expect(page.locator('.finding')).not.toHaveCount(0);
  await expect(page.locator('#errors')).toContainText('Local model could not load');
  await page.getByRole('tab',{name:'Semantic overlay',exact:true}).click();
  await expect(page.locator('#overlay-status')).toHaveText('Analysis incomplete');
});

test('cancelling local AI releases sessions and permits a later local run',async({page})=>{
  await mockChrome(page,{pending:true});
  await page.goto('./');
  await page.locator('#examples').selectOption('markdown');
  await enableClaims(page);
  await page.locator('#run-checks').click();
  await expect.poll(()=>page.evaluate(()=>chromeCalls.decided)).toBeGreaterThan(0);
  await page.getByRole('button',{name:'Cancel',exact:true}).click();
  await expect(page.locator('.run-toolbar')).toContainText('Cancelled');
  expect(await page.evaluate(()=>chromeCalls.destroyed)).toBeGreaterThan(0);
  for (const id of ['fact-check','unslop-decision-model','ubiquitous-language-decision-model']) {
    const checkbox=page.locator(`input[value="omnicaliber/${id}"]`);
    if(await checkbox.count()) await checkbox.uncheck();
  }
  await page.locator('#run-checks').click();
  await expect(page.locator('.run-toolbar')).toContainText('Run finished');
  await expect(page.locator('.finding')).not.toHaveCount(0);
});


test('model setup can be cancelled without starting an AI check',async({page})=>{
  await page.addInitScript(()=>{
    globalThis.preparationAborted=false;
    globalThis.DecisionModel={
      availability:async()=>'downloadable',
      create:({signal})=>new Promise((_,reject)=>signal.addEventListener('abort',()=>{
        preparationAborted=true;
        reject(new DOMException('Cancelled','AbortError'));
      },{once:true})),
    };
  });
  await page.goto('./');
  await page.getByRole('button',{name:'AI settings',exact:true}).click();
  await page.getByRole('button',{name:'Download AI model',exact:true}).click();
  await expect(page.locator('.local-ai-status')).toContainText('Setting up local AI');
  await page.getByRole('button',{name:'Cancel setup',exact:true}).click();
  await expect(page.getByRole('button',{name:'Download AI model',exact:true})).toBeVisible();
  expect(await page.evaluate(()=>preparationAborted)).toBe(true);
  await expect(page.locator('.local-ai-status [role=alert]')).toHaveCount(0);
});

test('explicit local choice overrides a configured OpenRouter key',async({page,context})=>{
  let remote=0;
  await context.route('https://openrouter.ai/**',route=>{remote++;return route.abort();});
  await mockChrome(page);
  await page.goto('./');
  await page.locator('#examples').selectOption('markdown');
  await page.locator('#openrouter-settings').click();
  await page.locator('#key').fill('fixture-key');
  await page.getByRole('button',{name:'Close settings',exact:true}).click();
  await page.getByRole('combobox',{name:'AI provider',exact:true}).selectOption('local');
  await expect(page.locator('.ai-provider-states')).toContainText('Local AI: Ready · In use');
  await expect(page.locator('.ai-provider-states')).not.toContainText('OpenRouter: Configured · In use');
  await enableClaims(page);
  await page.locator('#run-checks').click();
  await expect(page.locator('.run-toolbar')).toContainText('Run finished');
  expect(await page.evaluate(()=>chromeCalls.decided)).toBeGreaterThan(0);
  expect(remote).toBe(0);
});

test('explicit OpenRouter choice requires a key even when local AI is ready',async({page})=>{
  await mockChrome(page);
  await page.goto('./');
  await page.locator('#examples').selectOption('markdown');
  await page.getByRole('combobox',{name:'AI provider',exact:true}).selectOption('openrouter');
  await page.locator('.check-picker > summary').click();
  await expect(page.locator('input[value="omnicaliber/fact-check"]')).toBeDisabled();
  await page.locator('#run-checks').click();
  await expect(page.locator('.run-toolbar')).toContainText('Run finished');
  expect(await page.evaluate(()=>chromeCalls.created)).toBe(0);
  await page.getByRole('combobox',{name:'AI provider',exact:true}).selectOption('automatic');
  await expect(page.locator('input[value="omnicaliber/fact-check"]')).toBeEnabled();
});

test('AI defaults stay checked while unavailable and activate without another click',async({page})=>{
  await page.addInitScript(()=>{delete globalThis.DecisionModel;});
  await page.goto('./');
  await page.locator('#examples').selectOption('markdown');
  await page.locator('.check-picker > summary').click();
  const claims=page.locator('input[value="omnicaliber/fact-check"]');
  await expect(claims).toBeChecked();
  await expect(claims).toBeDisabled();
  await page.locator('#run-checks').click();
  await expect(page.locator('.run-toolbar')).toContainText('Run finished');
  await expect(page.locator('#coverage')).toContainText('not run · AI provider unavailable');
  await page.locator('#openrouter-settings').click();
  await page.locator('#key').fill('fixture-key');
  await page.getByRole('button',{name:'Close settings',exact:true}).click();
  await expect(claims).toBeChecked();
  await expect(claims).toBeEnabled();
  await claims.uncheck();
  await page.getByRole('combobox',{name:'AI provider',exact:true}).selectOption('local');
  await expect(claims).not.toBeChecked();
  await expect(claims).toBeDisabled();
  await page.getByRole('combobox',{name:'AI provider',exact:true}).selectOption('automatic');
  await expect(claims).not.toBeChecked();
  await expect(claims).toBeEnabled();
});

test('unavailable AI configuration cannot block local checks and is revalidated when ready',async({page})=>{
  await mockChrome(page);
  await page.goto('./');
  await page.locator('#examples').selectOption('markdown');
  await page.locator('.check-picker > summary').click();
  await page.locator('[data-rule="omnicaliber/ubiquitous-language-decision-model"] .configure-check').click();
  await page.getByLabel('Options for omnicaliber/ubiquitous-language-decision-model').fill('{');
  await page.getByRole('button',{name:'Close settings',exact:true}).click();
  await expect(page.locator('#run-checks')).toBeDisabled();
  await page.getByRole('combobox',{name:'AI provider',exact:true}).selectOption('openrouter');
  await expect(page.locator('#run-checks')).toBeEnabled();
  await page.locator('#run-checks').click();
  await expect(page.locator('.run-toolbar')).toContainText('Run finished');
  await expect(page.locator('#coverage')).toContainText('not run · AI provider unavailable');
  expect(await page.evaluate(()=>chromeCalls.created)).toBe(0);
  await page.getByRole('combobox',{name:'AI provider',exact:true}).selectOption('local');
  await expect(page.locator('#run-checks')).toBeDisabled();
  await expect(page.locator('.checks-panel')).toContainText('Needs configuration');
});
test('the line limit reports with local AI on records and on MDX that does not parse',async({page})=>{
  await mockChrome(page);await page.goto('./');
  await page.locator('#examples').selectOption('markdown');
  await expect(page.locator('.ai-provider-states')).toContainText('Local AI: Ready');
  await expect(page.locator('#files')).toBeEnabled();
  await page.locator('#files').setInputFiles([
    {name:'values.yaml',mimeType:'text/plain',buffer:Buffer.from('id: 1\nstart: 2026-01-01\nend: 2026-01-02\nlower: 1\nupper: 2\n'+'# More.\n'.repeat(496))},
    {name:'broken.yaml',mimeType:'text/plain',buffer:Buffer.from('a: [\n'.repeat(501))},
    {name:'broken.mdx',mimeType:'text/plain',buffer:Buffer.from('Text.\n'.repeat(500)+'\n<Tab>\n')},
  ]);
  await expect(page.locator('.file-queue button')).toHaveCount(3);
  await page.locator('#run-checks').click();
  await expect(page.locator('.run-toolbar')).toContainText('Run finished',{timeout:30000});
  for(const [name,fails] of [['values.yaml',false],['broken.yaml',true],['broken.mdx',true]]) {
    await page.locator('.file-queue').getByRole('button',{name}).click();
    await expect(page.locator('.finding').filter({hasText:'above the configured limit of 500'})).toHaveCount(1);
    if(fails) await expect(page.locator('#errors')).not.toBeEmpty();
    else await expect(page.locator('#errors')).toBeEmpty();
  }
});
test('an MDX parser crash stops the worker and not the page that runs local AI',async({page})=>{
  await mockChrome(page);await page.goto('./');
  await page.locator('#examples').selectOption('markdown');
  await expect(page.locator('.ai-provider-states')).toContainText('Local AI: Ready');
  await expect(page.locator('#files')).toBeEnabled();
  await page.locator('#files').setInputFiles([
    // The same panicking input as in formats.spec.js.
    {name:'crash.mdx',mimeType:'text/plain',buffer:Buffer.from('a\n\n[<>a](c)\n')},
    {name:'next.mdx',mimeType:'text/plain',buffer:Buffer.from('The product saves every customer ten hours each week.\n')},
  ]);
  await expect(page.locator('.file-queue button')).toHaveCount(2);
  await page.locator('#run-checks').click();
  await expect(page.locator('.run-toolbar')).toContainText('Run finished',{timeout:30000});
  await expect(page.locator('#errors')).toContainText('The engine failed to load, or stopped on this input');
  await page.locator('.file-queue').getByRole('button',{name:/next\.mdx/}).click();
  await expect(page.locator('#errors')).toBeEmpty();
  expect(await page.evaluate(()=>chromeCalls.decided)).toBeGreaterThan(0);
});
test('a crash in a linked MDX file stops the worker and not the page that runs local AI',async({page})=>{
  await mockChrome(page);await page.goto('./');
  await page.locator('#examples').selectOption('markdown');
  await expect(page.locator('.ai-provider-states')).toContainText('Local AI: Ready');
  await expect(page.locator('#files')).toBeEnabled();
  await page.locator('#files').setInputFiles([
    {name:'guide.md',mimeType:'text/plain',buffer:Buffer.from('<!-- omnicaliber-sync-begin: /page.mdx#events -->\n- created\n<!-- omnicaliber-sync-end -->\n\nThe product saves every customer ten hours each week.\n')},
    {name:'page.mdx',mimeType:'text/plain',buffer:Buffer.from('a\n\n[<>a](c)\n')},
  ]);
  await expect(page.locator('.file-queue button')).toHaveCount(2);
  await page.locator('#run-checks').click();
  await expect(page.locator('.run-toolbar')).toContainText('Run finished',{timeout:30000});
  await page.locator('.file-queue').getByRole('button',{name:/guide\.md/}).click();
  await expect(page.locator('#errors')).toContainText('The engine failed to load, or stopped on this input');
});
