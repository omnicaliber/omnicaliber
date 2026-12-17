import {test, expect} from '@playwright/test';

const issues = {
  'microsoft/TypeScript/issues/202': {state: 'open'},
  'golang/go/issues/43651': {state: 'closed', state_reason: 'completed'},
  'golang/go/issues/71203': {state: 'closed', state_reason: 'not_planned'},
};

// GitHub answers from fixtures; no test reaches the network.
async function mockGitHub(context, {fail = false} = {}) {
  const requests = [];
  await context.route('https://api.github.com/**', (route) => {
    const path = new URL(route.request().url()).pathname.replace('/repos/', '');
    requests.push(path);
    if (fail) {
      return route.abort();
    }
    const issue = issues[path];
    return route.fulfill({
      status: issue ? 200 : 404,
      contentType: 'application/json',
      headers: {'Access-Control-Allow-Origin': '*', ETag: `"${path}"`},
      body: JSON.stringify(issue ?? {message: 'Not Found'}),
    });
  });
  return requests;
}

for (const example of ['todo-markdown', 'todo-code']) {
  test(`${example} reports resolved, not-planned, malformed, and expired TODOs`, async ({page, context}) => {
    const requests = await mockGitHub(context);
    await page.goto('./');
    await page.locator('#examples').selectOption(example);
    await page.locator('#run-checks').click();
    await expect(page.getByText('Run finished', {exact: false})).toBeVisible();
    await expect(page.locator('#errors')).toBeEmpty();
    const findings = page.locator('.finding');
    await expect(findings.filter({hasText: 'golang/go#43651 was closed as completed'})).toHaveCount(1);
    await expect(findings.filter({hasText: 'golang/go#71203 was closed as not planned'})).toHaveCount(1);
    await expect(findings.filter({hasText: 'issue reference is malformed'})).toHaveCount(1);
    await expect(findings.filter({hasText: 'was due on 2026-03-01'})).toHaveCount(1);
    await expect(findings.filter({hasText: 'TypeScript#202'})).toHaveCount(0);
    await expect(findings.filter({hasText: '2099-01-01'})).toHaveCount(0);
    expect(new Set(requests)).toEqual(new Set(Object.keys(issues)));

    // The page session reuses observations, so a second run sends no requests.
    const sent = requests.length;
    await page.locator('#run-checks').click();
    await expect(page.getByText('Run finished', {exact: false})).toBeVisible();
    await expect(findings.filter({hasText: 'golang/go#43651 was closed as completed'})).toHaveCount(1);
    expect(requests.length).toBe(sent);
  });
}

test('a network failure leaves issue TODOs not checked', async ({page, context}) => {
  await mockGitHub(context, {fail: true});
  await page.goto('./');
  await page.locator('#examples').selectOption('todo-markdown');
  await page.locator('#run-checks').click();
  await expect(page.getByText('Run finished', {exact: false})).toBeVisible();
  await expect(page.locator('#errors')).toContainText('golang/go#43651 was not checked');
  await expect(page.locator('.finding').filter({hasText: 'was closed'})).toHaveCount(0);
  // Dates need no network.
  await expect(page.locator('.finding').filter({hasText: 'was due on 2026-03-01'})).toHaveCount(1);
});

test('world-claim TODOs run the gate with local AI and list verification as not run', async ({page, context}) => {
  let remote = 0;
  await context.route('https://openrouter.ai/**', (route) => {remote++; return route.abort();});
  await page.addInitScript(() => {
    globalThis.decided = [];
    globalThis.DecisionModel = {
      availability: async () => 'available',
      create: async ({questions}) => ({
        decide: async (input) => {
          globalThis.decided.push({input, questions: questions.map((q) => q.id)});
          return Object.fromEntries(questions.map((q) => [q.id, {id: q.id, label: 'true', confidence: 0.97, probabilities: q.type === 'score' ? {'0': 0.1, '1': 0.9} : {true: 0.97, false: 0.03}}]));
        },
        destroy: () => {},
      }),
    };
  });
  await page.goto('./');
  await page.locator('#examples').selectOption('todo-world');
  await page.locator('#run-checks').click();
  await expect(page.locator('.run-toolbar')).toContainText('Run finished', {timeout: 90000});
  await expect(page.locator('.finding', {hasText: 'world'})).toHaveCount(0);
  const errors = page.locator('#errors');
  await expect(errors).toContainText('"Safari supports the Popover API" was not checked: verification needs a web-grounded verifier');
  await expect(errors).toContainText('"Bun ships HTTP/3" was not checked');
  const conditions = ['Safari supports the Popover API', 'our Q3 migration finishes', 'Bun ships HTTP/3'];
  const gate = await page.evaluate(() => globalThis.decided.map(({input, questions}) => ({claim: JSON.parse(input).claim, questions})));
  const todos = gate.filter(({claim}) => conditions.includes(claim));
  expect(todos.map(({claim}) => claim).sort()).toEqual([...conditions].sort());
  for (const {questions} of todos) {
    expect(questions).toEqual(['open_world_suitable', 'salience']);
  }
  expect(remote).toBe(0);

  await page.locator('.native-examples summary').click();
  const card = page.locator('.walkthrough');
  await expect(card).toContainText('Find the TODOs the world has caught up with.');
  await expect(card.locator('.example-command')).toHaveText('omnicaliber check --config examples/todo-conditions/policy.json examples/todo-conditions/compat-notes.md');
  await expect(card).toContainText('Recorded output, 2026-12-10');
});

test('a failed local model still names each unchecked condition', async ({page}) => {
  await page.addInitScript(() => {
    globalThis.DecisionModel = {
      availability: async () => 'available',
      create: async () => ({decide: async () => {throw new Error('The model stopped responding.');}, destroy: () => {}}),
    };
  });
  await page.goto('./');
  await page.locator('#examples').selectOption('todo-world');
  await page.locator('#run-checks').click();
  await expect(page.locator('.run-toolbar')).toContainText('Run finished', {timeout: 90000});
  for (const condition of ['Safari supports the Popover API', 'Bun ships HTTP/3']) {
    await expect(page.locator('#errors .result-item', {hasText: condition})).toContainText('The model stopped responding.');
  }
});

test('a file that no enabled check applies to is not run', async ({page}) => {
  await page.goto('./');
  await page.locator('#examples').selectOption('sync-code');
  await expect(page.locator('.file-queue button')).toHaveCount(2);
  await page.locator('#files').setInputFiles([
    {name: 'a.ts', mimeType: 'text/plain', buffer: Buffer.from('const a = 1;\n')},
    {name: 'b.csv', mimeType: 'text/csv', buffer: Buffer.from('id\n1\n')},
  ]);
  await page.locator('#run-checks').click();
  await page.locator('.file-queue').getByRole('button', {name: /b\.csv/}).click();
  await expect(page.locator('#status')).toHaveText('Not run');
  await expect(page.locator('.results-panel').first()).toContainText('No enabled checks apply to this file');
  await expect(page.locator('#errors')).toBeEmpty();
});
