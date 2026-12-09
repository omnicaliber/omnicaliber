import {test, expect} from '@playwright/test';

test.describe('downloaded local models',()=>{
  test.skip(process.env.RUN_BROWSER_MODELS !== '1','Opt in to model downloads with RUN_BROWSER_MODELS=1.');
  test.setTimeout(240000);
  for (const [name,sample,expected] of [['Across artifacts','relationships','CONTRADICTION'],['Audio','audio','omnicaliber/repeated-sentence'],['Images & charts','chart','a pie chart']]) {
    test(`${name} runs actual quantized inference without uploading input`,async({page,context})=>{
      const uploads=[];
      context.on('request',request=>{if(request.method()!=='GET'&&request.method()!=='HEAD')uploads.push(request.url());});
      await page.goto('./');
      await page.locator('#examples').selectOption(sample);
      await page.locator('#run-checks').click();
      await expect(page.locator('.run-toolbar')).toContainText('Run finished',{timeout:220000});
      await expect(page.locator('#inspection')).toContainText(expected);
      if(name==='Audio') {
        await page.locator('#inspection .finding').first().click();
        await expect(page.getByRole('button',{name:/^Seek to /}).first()).toBeVisible();
      } else {
        const values=await page.locator('.score-list dd').allTextContents();
        expect(values.every(value=>Number.isFinite(Number.parseFloat(value)))).toBe(true);
        expect(values.reduce((sum,value)=>sum+Number.parseFloat(value),0)).toBeCloseTo(100,0);
      }
      await page.locator('.run-details > summary').click();
      console.log(name,await page.locator('.run-details').innerText());
      expect(uploads).toEqual([]);
    });
  }
});
