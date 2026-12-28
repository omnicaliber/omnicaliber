// Measure the built engine in desktop Chrome and a throttled mobile-sized viewport.
import {chromium} from '@playwright/test';
import {readFileSync, readdirSync} from 'node:fs';
import {gzipSync} from 'node:zlib';
const browser = await chromium.launch({channel: process.env.PLAYWRIGHT_CHANNEL});
const observations = [];
for (const [name, viewport, rate] of [['desktop', {width: 1360, height: 900}, 1], ['mobile viewport, 4x CPU throttle', {width: 390, height: 844}, 4]]) {
  const context = await browser.newContext({viewport});
  const page = await context.newPage();
  const session = await context.newCDPSession(page);
  await session.send('Emulation.setCPUThrottlingRate', {rate});
  const start = performance.now();
  await page.goto(process.env.DEMO_URL || 'http://127.0.0.1:4173/');
  await page.locator('#run-checks').click();
  await page.locator('.finding').first().waitFor();
  const readyMs = performance.now() - start;
  const timings = await page.evaluate(async () => {
    const engine = await import('./engine/engine.js');
    const exports = await engine.default();
    const source = 'A clear sentence — with source evidence.\n'.repeat(256);
    const config = {rules: {'omnicaliber/no-em-dash': {}, 'omnicaliber/repeated-sentence': {}, 'omnicaliber/unused-suppression': {}}};
    engine.lint(source, config);
    const samples = [];
    for (let i = 0; i < 30; i++) { const start = performance.now(); engine.lint(source, config); samples.push(performance.now() - start); }
    samples.sort((a, b) => a - b);
    return {inputBytes: new TextEncoder().encode(source).length, medianLintMs: samples[15], p95LintMs: samples[28], wasmMemoryBytes: exports.memory.buffer.byteLength};
  });
  observations.push({name, readyMs, ...timings});
  await context.close();
}
await browser.close();
const assets = new URL('./dist/assets/', import.meta.url);
const wasm = readFileSync(new URL(readdirSync(assets).find(name => name.endsWith('.wasm')), assets));
console.log(JSON.stringify({wasmBytes: wasm.length, gzipBytes: gzipSync(wasm).length, observations}, null, 2));
