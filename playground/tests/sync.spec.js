import {test, expect} from '@playwright/test';

test('code files report a value mismatch against each other', async ({page}) => {
  await page.goto('./');
  await page.locator('#examples').selectOption('sync-code');
  await expect(page.locator('.file-queue button')).toHaveCount(2);
  await page.locator('#run-checks').click();
  await expect(page.locator('.finding')).toHaveCount(1);
  await expect(page.locator('.finding')).toContainText('is 10000000 here but 20000000 in `web/src/limits.ts#MAX_UPLOAD_BYTES`');
  await page.locator('.file-queue').getByRole('button', {name: /web\/src\/limits\.ts/}).click();
  await expect(page.locator('#errors')).toBeEmpty();
  await expect(page.locator('.finding')).toHaveCount(1);
  await expect(page.locator('.finding')).toContainText('is 20000000 here but 10000000 in `server/src/limits.rs#MAX_UPLOAD_BYTES`');
  await page.getByRole('tab', {name: 'Edit source', exact: true}).click();
  await page.locator('#editor').fill('// omnicaliber-sync: /server/src/limits.rs#MAX_UPLOAD_BYTES\nexport const MAX_UPLOAD_BYTES = 10_000_000;\n');
  await page.locator('#run-checks').click();
  await expect(page.getByText('Run finished', {exact: false})).toBeVisible();
  await expect(page.locator('.finding')).toHaveCount(0);
  await page.locator('.file-queue').getByRole('button', {name: /server\/src\/limits\.rs/}).click();
  await expect(page.locator('.finding')).toHaveCount(0);
});

test('config files report a value mismatch and a missing key', async ({page}) => {
  await page.goto('./');
  await page.locator('#examples').selectOption('sync-config');
  await page.locator('#run-checks').click();
  await expect(page.locator('.finding')).toHaveCount(2);
  await expect(page.locator('.finding').first()).toContainText('is 10000000 here but 20000000 in `limits.json#upload.max_bytes`');
  await expect(page.locator('.finding').last()).toContainText('`limits.json` declares no `upload.max_files`');
  await page.locator('.file-queue').getByRole('button', {name: /limits\.json/}).click();
  await expect(page.locator('#errors')).toBeEmpty();
  await expect(page.locator('.finding')).toHaveCount(0);
});

test('co-change is a native walkthrough with recorded output', async ({page}) => {
  await page.goto('./');
  await page.locator('#examples').selectOption('sync-code');
  await page.locator('.native-examples summary').click();
  const card = page.locator('.walkthrough');
  await expect(card).toContainText('Update both sides of a linked block.');
  await expect(card).toContainText("but `docs/events.md#event-list` didn't");
  await expect(card.locator('.example-command')).toHaveText('omnicaliber check --base main server/events.py');
});

test('block consistency is unavailable without an AI provider', async ({page}) => {
  await page.addInitScript(() => {delete globalThis.DecisionModel;});
  await page.goto('./');
  await page.locator('#examples').selectOption('sync-blocks');
  await expect(page.locator('.file-queue button')).toHaveCount(2);
  await page.locator('.check-picker > summary').click();
  const row = page.locator('[data-rule="omnicaliber/sync-consistency"]');
  await expect(row).toContainText('Unavailable');
  await expect(row.locator('input')).toBeDisabled();
  await page.locator('#run-checks').click();
  await expect(page.getByText('Run finished', {exact: false})).toBeVisible();
  await expect(page.locator('.finding')).toHaveCount(0);
  await expect(page.locator('#coverage')).toContainText('not run · AI provider unavailable');
  await expect(page.locator('#status')).toHaveText('1 not run');
  await expect(page.locator('#not-run')).toContainText('sync consistency needs an AI provider');
});

test('block consistency reports the out-of-date list with local AI', async ({page, context}) => {
  let remote = 0;
  await context.route('https://openrouter.ai/**', (route) => {remote++; return route.abort();});
  await page.addInitScript(() => {
    globalThis.decided = [];
    globalThis.DecisionModel = {
      availability: async () => 'available',
      create: async ({questions}) => ({
        decide: async (input) => {
          globalThis.decided.push(input);
          return Object.fromEntries(questions.map((q) => [q.id, {id: q.id, label: 'true', confidence: 0.97, probabilities: q.type === 'score' ? {'0': 0.1, '1': 0.9} : {true: 0.97, false: 0.03}}]));
        },
        destroy: () => {},
      }),
    };
  });
  await page.goto('./');
  await page.locator('#examples').selectOption('sync-blocks');
  await page.locator('#run-checks').click();
  await expect(page.locator('.run-toolbar')).toContainText('Run finished', {timeout: 90000});
  const findings = page.locator('.finding');
  await expect(findings).toHaveCount(1);
  await expect(findings).toContainText('This block and `docs/guide/events.md#event-list` disagree');
  const states = await page.evaluate(() => globalThis.decided.map((input) => JSON.stringify(input)));
  expect(states.some((state) => state.includes('archived'))).toBe(true);
  expect(remote).toBe(0);
});

async function runWithModel(page, decide) {
  await page.addInitScript(`globalThis.DecisionModel = {
    availability: async () => 'available',
    create: async ({questions}) => ({decide: async () => (${decide})(questions), destroy: () => {}}),
  }`);
  await page.goto('./');
  await page.locator('#examples').selectOption('sync-blocks');
  await page.locator('#run-checks').click();
  await expect(page.locator('.run-toolbar')).toContainText('Run finished', {timeout: 90000});
}

test('an unsure model is shown as not determined instead of an error', async ({page}) => {
  await runWithModel(page, "(questions) => Object.fromEntries(questions.map((q) => [q.id, {id: q.id, label: 'false', confidence: 0.7, probabilities: {true: 0.3, false: 0.7}}]))");
  await expect(page.locator('#status')).toHaveText('1 not determined');
  await expect(page.locator('#errors')).toBeEmpty();
  await expect(page.locator('.finding')).toHaveCount(0);
  const item = page.locator('#undetermined button');
  await expect(item).toHaveCount(1);
  await expect(item).toContainText('Line 3');
  await expect(item).toContainText('whether this block and `docs/guide/events.md#event-list` agree');
  await expect(item).not.toContainText('0.300');
  await expect(item.locator('.linked-text')).toContainText('docs/guide/events.md');
  await expect(item.locator('.linked-text')).toContainText('Line 6');
  await expect(item.locator('.linked-text code')).toHaveText('- `created`\n- `deleted`');
  await expect(page.locator('.model-note')).toContainText('may not be able to decide it');
  await item.click();
  await expect(page.locator('#source mark')).toContainText('archived');
  // An undecided check isn't a completed one, so there's nothing to accept.
  await page.locator('#baseline-settings > summary').click();
  await expect(page.getByRole('button', {name: 'Accept current findings'})).toBeDisabled();
  await page.locator('.run-details > summary').click();
  await expect(page.locator('#coverage')).toContainText('violation 0.300, sufficiency 0.300');
});

test('a failed model call names its check and cause once', async ({page}) => {
  await runWithModel(page, "() => {throw new Error('The model stopped responding.')}");
  await expect(page.locator('#status')).toHaveText('1 failed');
  await expect(page.locator('#undetermined')).toHaveCount(0);
  await expect(page.locator('#errors .result-item')).toHaveCount(1);
  await expect(page.locator('#errors')).toContainText('sync consistency');
  await expect(page.locator('#errors')).toContainText('The model stopped responding.');
});

test('Python and TOML files compare values by meaning', async ({page}) => {
  await page.goto('./');
  await page.locator('#examples').selectOption('sync-python');
  await expect(page.locator('.file-queue button')).toHaveCount(2);
  await page.locator('#run-checks').click();
  await expect(page.locator('.finding')).toHaveCount(1);
  await expect(page.locator('.finding')).toContainText('is 30 here but 60 in `deploy/worker.toml#worker.timeout_seconds`');
  // `10_000_000` and `1e7` agree, so that link is checked without an error.
  await expect(page.locator('#errors')).toBeEmpty();
  await page.locator('.file-queue').getByRole('button', {name: /deploy\/worker\.toml/}).click();
  await expect(page.locator('#errors')).toBeEmpty();
  await expect(page.locator('.finding')).toHaveCount(1);
  await expect(page.locator('.finding')).toContainText('is 60 here but 30 in `worker/settings.py#TIMEOUT_SECONDS`');
});

test('list sync preserves source order and counts repeated coupons', async ({page}) => {
  await page.goto('./');
  await page.locator('#examples').selectOption('sync-lists');
  await page.locator('#run-checks').click();
  const findings = page.locator('.finding');
  await expect(findings).toHaveCount(2);
  await expect(findings.filter({hasText: 'STEPS'})).toContainText('First difference at index 1');
  await expect(findings.filter({hasText: 'COUPONS'})).toContainText('Count of "SAVE5": 2 in `checkout.ts#coupons`, 1 in `checkout.py#COUPONS`');
  await expect(findings.filter({hasText: 'STEPS'})).toContainText('["cart", "payment", "shipping"], `checkout.py#STEPS` = ["cart", "shipping", "payment"]');
  await expect(findings.filter({hasText: 'COUPONS'})).toContainText('["SAVE5", "SHIP", "SAVE5"], `checkout.py#COUPONS` = ["SHIP", "SAVE5"]');

  await page.getByRole('tab', {name: 'Edit source', exact: true}).click();
  const editor = page.locator('#editor');
  const source = await editor.inputValue();
  await editor.fill(source.replace('"payment", "shipping"', '"shipping", "payment"').replace('"SHIP", "SAVE5"', '"SHIP"'));
  await page.locator('#run-checks').click();
  await expect(page.locator('.run-toolbar')).toContainText('Run finished');
  await expect(page.locator('#errors')).toBeEmpty();
  await expect(findings).toHaveCount(0);
});

test('nested sync compares only the linked retry delay', async ({page}) => {
  await page.goto('./');
  await page.locator('#examples').selectOption('sync-nested');
  await page.locator('#run-checks').click();
  await expect(page.locator('#errors')).toBeEmpty();
  await expect(page.locator('.finding')).toHaveCount(1);
  await expect(page.locator('.finding')).toContainText('is 250 here but 500 in `settings.py#HTTP.retry.delay_ms`');
  await expect(page.locator('.finding .linked-text code')).toHaveText('500');
  await page.getByRole('tab', {name: 'Edit source', exact: true}).click();
  const editor = page.locator('#editor');
  await editor.fill((await editor.inputValue()).replace('delayMs: 250', 'delayMs: 500'));
  await page.locator('#run-checks').click();
  await expect(page.locator('.run-toolbar')).toContainText('Run finished');
  await expect(page.locator('#errors')).toBeEmpty();
  await expect(page.locator('.finding')).toHaveCount(0);
});

for (const [sample, missing, peer, reverse] of [
  ['names-registry', 'tracking-pixel', 'README.md', 'popup-block'],
  ['names-options', '--quiet', 'reference.md', null],
  ['names-code', 'tracking-pixel', 'rules.py', null],
]) {
  test(`compare name sets in ${sample}`, async ({page}) => {
    await page.goto('./');
    await page.locator('#examples').selectOption(sample);
    const files = page.getByRole('navigation', {name: 'Loaded files'});
    await expect(files.getByRole('button')).toHaveCount(2, {timeout: 15000});
    await page.locator('#run-checks').click();
    const finding = page.locator('.finding');
    await expect(finding).toHaveCount(1);
    await expect(finding).toContainText(missing);
    await expect(finding).toContainText(peer);
    await files.getByRole('button', {name: peer}).click();
    await expect(page.locator('#errors')).toBeEmpty();
    await expect(finding).toHaveCount(reverse ? 1 : 0);
    if (reverse) await expect(finding).toContainText(reverse);
  });
}
