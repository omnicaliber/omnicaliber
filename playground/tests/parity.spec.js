import {test, expect} from '@playwright/test';
import fs from 'node:fs';
const fixtures = JSON.parse(fs.readFileSync(new URL('./native-results.json', import.meta.url)));
for (const {fixture, result} of fixtures) {
  test(`native/browser parity: ${fixture.name}`, async ({page}) => {
    await page.goto('./');
    const actual = await page.evaluate(async fixture => {
      const engine = await import('./engine/engine.js'); await engine.default();
      try { return {Ok: engine.lint(fixture.source, fixture.config)}; }
      catch (error) { return {Err: String(error)}; }
    }, fixture);
    expect(actual).toEqual(result);
  });
}
