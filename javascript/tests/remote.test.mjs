import assert from 'node:assert/strict';
import { execFile, spawnSync } from 'node:child_process';
import { once } from 'node:events';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { after, test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import { captureRemote, githubIssues } from '../src/remote.mjs';
import { runBatch } from '../src/remote-batch.mjs';
import {
  conditionData,
  readPolicies,
  selectTargets,
} from '../src/resource-policy.mjs';

const root = await mkdtemp(path.join(os.tmpdir(), 'remote-test-'));
after(() => rm(root, { recursive: true, force: true }));
const issueUrl = 'https://github.com/example/repo/issues/12';
const token = 'fixture-secret';
const issue = {
  node_id: 'issue12',
  title: 'Bug report',
  labels: [],
  state: 'open',
  body: null,
};
const base = '../examples/resource-policies/base.json';
const policies = '../examples/resource-policies/policies.json';
const executable = process.env.OMNICALIBER_BIN;
function replay(
  output,
  expected,
  config = '../examples/remote.json',
  policy,
  command = 'replay',
) {
  const result = spawnSync(
    process.execPath,
    [
      'src/remote-cli.mjs',
      command,
      output,
      '--lint',
      executable,
      '--config',
      config,
      ...(policy ? ['--resource-policy', policy] : []),
    ],
    { encoding: 'utf8', timeout: 15_000, killSignal: 'SIGKILL' },
  );
  assert.ifError(result.error);
  assert.equal(result.status, expected, result.stderr);
  return result.stdout + result.stderr;
}

test('issue edits keep identity, empty body is lintable, replay checks hashes', async () => {
  const output = path.join(root, 'issue');
  let calls = 0;
  const capture = (directory, data) =>
    captureRemote({
      source: 'github',
      url: `${issueUrl}?secret=${token}`,
      output: directory,
      token,
      request: async (url, options) => {
        calls++;
        assert.equal(
          url,
          'https://api.github.com/repos/example/repo/issues/12',
        );
        assert.equal(options.headers.Authorization, `Bearer ${token}`);
        assert.equal(options.redirect, 'error');
        return Response.json(data);
      },
    });
  const before = await capture(output, issue);
  assert.equal(before.complete, true, JSON.stringify(before.errors));
  assert.equal(await readFile(path.join(output, 'body.md'), 'utf8'), '');
  assert.ok(!JSON.stringify(before).includes(token));
  const edited = path.join(root, 'edited');
  const afterEdit = await capture(edited, {
    ...issue,
    body: '## Steps to reproduce\n\nOpen the app.',
    labels: [{ name: 'bug' }],
  });
  assert.equal(calls, 2);
  assert.equal(before.id, afterEdit.id);
  assert.equal(before.requestedUrl, afterEdit.requestedUrl);
  assert.notDeepEqual(before.artifacts, afterEdit.artifacts);
  if (!executable) {
    return;
  }
  const findings = replay(output, 1);
  assert.ok(findings.includes(issueUrl));
  assert.match(findings, /body.md.*required-sections/);
  assert.match(findings, /issue.json.*json-schema.*labels/);
  replay(edited, 0);
  await writeFile(path.join(output, 'body.md'), 'replacement');
  const incomplete = replay(output, 2);
  assert.match(incomplete, /Changed artifact/);
  assert.match(incomplete, /json-schema/);
});

test('failed or absent issue body cannot look like empty Markdown', async () => {
  for (const [name, response] of [
    ['denied', new Response(token, { status: 403 })],
    ['missing', Response.json({ ...issue, body: undefined })],
    ['pr', Response.json({ ...issue, pull_request: {} })],
  ]) {
    const output = path.join(root, name);
    const manifest = await captureRemote({
      source: 'github',
      url: issueUrl,
      output,
      request: async () => response,
    });
    assert.equal(manifest.complete, false);
    assert.ok(!JSON.stringify(manifest).includes(token));
    assert.ok(manifest.artifacts.every((file) => file.path !== 'body.md'));
    if (executable) {
      replay(output, 2);
    }
  }
  await assert.rejects(
    captureRemote({
      source: 'github',
      url: issueUrl.replace('github.com', 'github.com.invalid'),
      output: root,
    }),
    /issue URL/,
  );
});

const page = 'a'.repeat(32);
const parent = 'b'.repeat(32);
const child = 'c'.repeat(32);
const missing = 'd'.repeat(32);
function paragraph(id, text, hasChildren = false) {
  return {
    id,
    type: 'paragraph',
    has_children: hasChildren,
    paragraph: { rich_text: [{ plain_text: text }] },
  };
}
test('Notion pagination and missing subtree preserve a nested finding by block ID', async () => {
  const output = path.join(root, 'notion');
  const replies = new Map([
    [
      `pages/${page}`,
      {
        id: page,
        properties: {
          Name: { type: 'title', title: [{ plain_text: 'Notes' }] },
          Reviewed: { type: 'checkbox', checkbox: false },
          Published: { type: 'checkbox', checkbox: true },
        },
      },
    ],
    [
      `blocks/${page}/children?page_size=100`,
      {
        results: [paragraph(parent, 'First {{name}}', true)],
        has_more: true,
        next_cursor: 'a&b',
      },
    ],
    [
      `blocks/${page}/children?page_size=100&start_cursor=a%26b`,
      { results: [paragraph(missing, 'Second', true)], has_more: false },
    ],
    [
      `blocks/${parent}/children?page_size=100`,
      { results: [paragraph(child, 'Review — me')], has_more: false },
    ],
    [`blocks/${missing}/children?page_size=100`, null],
  ]);
  const manifest = await captureRemote({
    source: 'notion',
    url: `https://www.notion.so/Notes-${page}`,
    output,
    token,
    request: async (url) => {
      const key = url.replace('https://api.notion.com/v1/', '');
      const reply = replies.get(key);
      assert.ok(replies.delete(key));
      return reply
        ? Response.json(reply)
        : new Response(token, { status: 404 });
    },
  });
  assert.equal(replies.size, 0);
  assert.equal(manifest.complete, false);
  assert.deepEqual(manifest.errors, [`Children of ${missing}: HTTP 404`]);
  const properties = JSON.parse(
    await readFile(path.join(output, 'page.json'), 'utf8'),
  );
  assert.equal(properties.properties.Reviewed, false);
  assert.equal(
    await readFile(path.join(output, `${child}.txt`), 'utf8'),
    'Review — me',
  );
  if (!executable) {
    return;
  }
  const findings = replay(output, 2);
  assert.ok(findings.includes(`${child}.txt`));
  assert.match(findings, /no-em-dash/);
  assert.ok(findings.includes(missing));
  const report = replay(output, 2, base, policies);
  assert.match(report, /Policy published-notes .* applied/);
  assert.match(report, /prose-placeholder/);
  assert.ok(report.includes(missing));
});

test('a reordered block keeps its location and a truncated list stays incomplete', async () => {
  for (const truncated of [false, true]) {
    const output = path.join(root, truncated ? 'truncated' : 'complete');
    const results = [
      paragraph(child, 'Review — me'),
      paragraph(parent, 'A sibling'),
    ];
    if (truncated) {
      results.reverse();
    }
    const manifest = await captureRemote({
      source: 'notion',
      url: `https://www.notion.so/${page}`,
      token,
      output,
      request: async (url) =>
        Response.json(
          url.includes('/pages/')
            ? {
                id: page,
                properties: {
                  Name: { type: 'title', title: [{ plain_text: 'Review' }] },
                },
              }
            : { results, has_more: truncated, next_cursor: null },
        ),
    });
    assert.equal(manifest.complete, !truncated);
    if (truncated) {
      assert.match(manifest.errors.join(' '), /continuation/);
    }
    if (!executable) {
      continue;
    }
    const result = replay(output, truncated ? 2 : 1);
    assert.ok(result.includes(`${child}.txt`));
  }
});

test('a synced copy cannot certify coverage of another block', async () => {
  const output = path.join(root, 'synced');
  const manifest = await captureRemote({
    source: 'notion',
    url: `https://www.notion.so/${page}`,
    token,
    output,
    request: async (url) =>
      Response.json(
        url.includes('/pages/')
          ? {
              id: page,
              properties: {
                Name: { type: 'title', title: [{ plain_text: 'Page' }] },
              },
            }
          : {
              results: [
                {
                  id: child,
                  type: 'synced_block',
                  has_children: false,
                  synced_block: { synced_from: { block_id: missing } },
                },
              ],
              has_more: false,
            },
      ),
  });
  assert.equal(manifest.complete, false);
  assert.deepEqual(manifest.errors, [`Unresolved synced block at ${child}`]);
});

function captureArguments(source, url, output, config) {
  return [
    'src/remote-cli.mjs',
    source,
    url,
    '--output',
    output,
    '--lint',
    executable,
    '--config',
    config,
  ];
}

test('the Python ticket example checks both representations and replays offline', {
  skip: !executable,
}, async () => {
  let reads = 0;
  const ticket = {
    id: 'BUG-42',
    kind: 'bug',
    title: 'Bad — title',
    body: 'No steps',
  };
  const server = createServer((_request, response) => {
    reads++;
    response.end(JSON.stringify(ticket));
  });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const output = path.join(root, 'ticket');
  const partial = path.join(root, 'ticket-partial');
  const url = `http://127.0.0.1:${server.address().port}/ticket.json`;
  const capture = (directory) =>
    promisify(execFile)(
      process.execPath,
      [
        ...captureArguments(
          'sample/ticket',
          url,
          directory,
          '../examples/source-worker/source.json',
        ),
        '--resource-policy',
        policies,
      ],
      { timeout: 15_000, killSignal: 'SIGKILL' },
    );
  try {
    await assert.rejects(capture(output), (error) => {
      assert.equal(error.code, 1, error.stderr);
      assert.match(error.stdout, /Policy ticket-bug .* applied/);
      assert.match(
        error.stdout + error.stderr,
        /source-body\.md.*required-sections/,
      );
      assert.match(
        error.stdout + error.stderr,
        /source-metadata\.json.*no-em-dash/,
      );
      return true;
    });
    delete ticket.kind;
    await assert.rejects(capture(partial), (error) => {
      assert.equal(error.code, 2, error.stderr);
      assert.match(error.stderr, /Missing or invalid ticket kind/);
      assert.match(error.stderr, /Policy ticket-bug .* incomplete/);
      assert.match(error.stdout + error.stderr, /no-em-dash/);
      return true;
    });
  } finally {
    server.close();
  }
  assert.equal(reads, 2);
  assert.match(replay(partial, 2, base, policies), /no-em-dash/);
  const manifest = JSON.parse(
    await readFile(path.join(output, 'manifest.json'), 'utf8'),
  );
  assert.equal(manifest.id, 'BUG-42');
  assert.equal(manifest.complete, true);
  assert.match(
    replay(output, 1, base, policies),
    /source-body\.md.*required-sections/,
  );
  await writeFile(path.join(output, 'source-body.md'), 'changed');
  assert.match(replay(output, 2), /Changed artifact/);
});

test('MessagePack sources preserve partial findings and reject invalid responses', {
  skip: !executable,
}, async () => {
  const channel = new URL('../src/worker/channel.ts', import.meta.url);
  const script = `
    import {Channel} from '${channel.href}';
    const channel=new Channel(process.stdin, bytes=>process.stdout.write(bytes));
    const request=await channel.read();
    if(request.operation!=='fetch' || request.export!=='ticket') throw Error('Unexpected request');
    const mode=new URL(request.url).pathname;
    const artifact={name:'body',format:'md',content:'Missing steps'};
    const result={id:'42',scope:'body',errors:[],artifacts:[artifact]};
    if(mode==='/partial') result.errors.push('Title unavailable');
    if(mode==='/unsafe') artifact.name='../escape';
    if(mode==='/duplicate') result.artifacts.push(artifact);
    if(mode==='/empty') result.artifacts=[];
    if(mode==='/invalid') artifact.format='exe';
    if(mode==='/oversized') artifact.content='x'.repeat(8*1024*1024);
    if(mode==='/array') result.artifacts=[['body','md','text']];
    if(mode==='/object') artifact.format={md:null};
    if(mode==='/blank') result.scope=' ';
    if(mode==='/unsupported') result.extra='unknown';
    if(mode==='/timeout') await new Promise(resolve=>setTimeout(resolve,10000));
    if(mode==='/error') throw Error('fixture-secret');
    channel.write({protocol:2,id:'fixture',version:'1.0.0',request:request.request,
      export:mode==='/wrong'?'other':'ticket',result});
  `;
  const config = path.join(root, 'config.json');
  await writeFile(
    path.join(root, 'plugin.json'),
    JSON.stringify({
      id: 'fixture',
      version: '1.0.0',
      protocol: 2,
      command: [process.execPath, '--input-type=module', '-e', script],
      encoding: 'msgpack',
      fetchers: ['ticket'],
    }),
  );
  await writeFile(
    config,
    JSON.stringify({
      rules: {},
      plugins: [
        { manifest: 'plugin.json', version: '1.0.0', timeout_seconds: 2 },
      ],
    }),
  );
  for (const [id, target] of [
    ['fixture/ticket', `https://example.org/${'é'.repeat(1400)}`],
    ['fixture/unknown', 'https://example.org/complete'],
    ['fixture/ticket', 'https://example.org/complete?token=secret'],
  ]) {
    const rejected = spawnSync(
      executable,
      ['plugin', 'read-source', '--config', config, id, target],
      { encoding: 'utf8', timeout: 15_000, killSignal: 'SIGKILL' },
    );
    assert.ifError(rejected.error);
    assert.equal(rejected.status, 2);
    assert.equal(rejected.stdout, '');
    assert.ok(!rejected.stderr.includes('secret'));
  }
  for (const mode of [
    'partial',
    'complete',
    'unsafe',
    'duplicate',
    'empty',
    'invalid',
    'array',
    'object',
    'blank',
    'unsupported',
    'oversized',
    'wrong',
    'error',
    'timeout',
  ]) {
    const output = path.join(root, `msgpack-${mode}`);
    const result = spawnSync(
      process.execPath,
      captureArguments(
        'fixture/ticket',
        `https://example.org/${mode}`,
        output,
        config,
      ),
      { encoding: 'utf8', timeout: 15_000, killSignal: 'SIGKILL' },
    );
    assert.ifError(result.error);
    if (mode === 'complete') {
      assert.ok([0, 1].includes(result.status), result.stderr);
    } else {
      assert.equal(result.status, 2, result.stderr);
    }
    const evidence = await readFile(path.join(output, 'manifest.json'), 'utf8');
    assert.ok(!evidence.includes(token));
    const manifest = JSON.parse(evidence);
    assert.equal(manifest.complete, mode === 'complete');
    assert.equal(
      manifest.artifacts.length,
      ['partial', 'complete'].includes(mode) ? 1 : 0,
      result.stderr,
    );
    if (mode === 'complete') {
      const copy = 'source-body.txt';
      await writeFile(path.join(output, copy), 'Missing steps');
      manifest.artifacts.push({ ...manifest.artifacts[0], path: copy });
      await writeFile(
        path.join(output, 'manifest.json'),
        JSON.stringify(manifest),
      );
      assert.match(replay(output, 2), /Duplicate source artifact name/);
    }
    if (mode !== 'partial') {
      continue;
    }

    assert.deepEqual(manifest.errors, ['Title unavailable']);
    assert.match(replay(output, 2), /required-sections/);
  }
});

test('reject secret-bearing targets before worker selection', async () => {
  for (const url of [
    'https://user:pass@example.org',
    'https://example.org/?token=secret',
    'https://example.org/#secret',
    'file:///etc/passwd',
  ]) {
    await assert.rejects(
      captureRemote({
        source: 'sample/ticket',
        url,
        output: path.join(root, 'unused'),
      }),
      /Expected an HTTP/,
    );
  }
});

const checkIssue = (output, status) => replay(output, status, base, policies);

const select = (policy, data) =>
  selectTargets(
    policy,
    new Map([
      [policy.when.artifact, { data }],
      ['body.md', { file: 'body.md' }],
      ['a.txt', { file: 'a.txt' }],
      ['b.txt', { file: 'b.txt' }],
    ]),
    { source: policy.source, errors: [] },
  );

test('a label edit changes the body policy while the original capture stays replayable', {
  skip: !executable,
}, async () => {
  const capture = async (name, labels, body = null) => {
    const output = path.join(root, name);
    await captureRemote({
      source: 'github',
      url: issueUrl,
      output,
      request: async () => Response.json({ ...issue, labels, body }),
    });
    return output;
  };
  const feature = await capture('feature', ['debug']);
  const bug = await capture('bug', [{ name: 'bug' }]);
  const fixed = await capture(
    'fixed',
    ['bug'],
    '## Steps to reproduce\n\nOpen the dashboard.',
  );
  const report = checkIssue(bug, 1);
  assert.match(report, /Policy github-bug .* applied/);
  assert.match(report, /body\.md.*required-sections/);
  assert.doesNotMatch(report, /ticket-bug|published-notes/);
  assert.match(checkIssue(feature, 0), /Policy github-bug .* skipped/);
  assert.match(checkIssue(fixed, 0), /Policy github-bug .* applied/);
  const partial = await capture(
    'missing-labels',
    undefined,
    'Bad — punctuation',
  );
  const incomplete = checkIssue(partial, 2);
  assert.match(incomplete, /Missing verified metadata/);
  assert.match(incomplete, /no-em-dash/);
  await writeFile(path.join(bug, 'issue.json'), '{"labels":[]}');
  const changed = checkIssue(bug, 2);
  assert.match(changed, /Changed artifact/);
  assert.doesNotMatch(changed, /skipped|applied/);
  await writeFile(path.join(fixed, 'body.md'), 'changed');
  assert.match(checkIssue(fixed, 2), /Missing verified target/);
});

test('invalid resource selectors fail even for unrelated sources', async () => {
  const [policy] = await readPolicies(policies);
  const file = path.join(root, 'invalid-policies.json');
  for (const invalid of [
    [],
    [policy, policy],
    [{ ...policy, extra: true }],
    [{ ...policy, source: 'unknown' }],
    [{ ...policy, target: '../body.md' }],
    [{ ...policy, when: { ...policy.when, artifact: 'body.md' } }],
    [{ ...policy, when: { ...policy.when, pointer: '/field~2' } }],
    [{ ...policy, when: { ...policy.when, equals: true } }],
  ]) {
    await writeFile(file, JSON.stringify(invalid));
    await assert.rejects(readPolicies(file), /resource polic/);
  }
});

test('metadata selection requires observed typed values and handles escaped property names', async () => {
  const [bug, notes] = await readPolicies(policies);
  assert.deepEqual(select(bug, { labels: [] }), []);
  for (const labels of [null, 'bug', ['bug', false]]) {
    assert.throws(() => select(bug, { labels }), /field type/);
  }
  assert.throws(() => select(bug, {}), /Missing condition field/);
  assert.throws(() => select(bug), /Invalid condition JSON/);
  const escaped = {
    ...notes,
    when: { ...notes.when, pointer: '/properties/a~1b~0c', equals: false },
  };
  assert.deepEqual(select(escaped, { properties: { 'a/b~c': false } }), [
    'a.txt',
    'b.txt',
  ]);
  assert.throws(
    () => select(escaped, { properties: { 'a/b~c': 'false' } }),
    /field type/,
  );
  assert.throws(
    () =>
      select({ ...bug, when: { ...bug.when, pointer: '/constructor' } }, {}),
    /Missing condition field/,
  );
});

test('a missing property leaves other policies and ordinary checks reportable', {
  skip: !executable,
}, async () => {
  const output = path.join(root, 'multi-policy');
  const file = path.join(root, 'mixed.json');
  const [bug] = await readPolicies(policies);
  await writeFile(
    file,
    JSON.stringify([
      { ...bug, id: 'missing-config', config: 'unavailable.json' },
      { ...bug, id: 'unknown', when: { ...bug.when, pointer: '/absent' } },
      bug,
    ]),
  );
  await captureRemote({
    source: 'github',
    url: issueUrl,
    output,
    request: async () =>
      Response.json({ ...issue, labels: ['bug'], body: 'Bad — punctuation' }),
  });
  const report = replay(output, 2, base, file);
  assert.match(
    report,
    /Policy missing-config .* incomplete: lint execution failed/,
  );
  assert.match(report, /Policy unknown .* incomplete: Missing condition field/);
  assert.match(report, /Policy github-bug .* applied/);
  assert.match(report, /required-sections/);
  assert.match(report, /no-em-dash/);
});

test('malformed worker metadata cannot decide a policy', {
  skip: !executable,
}, async () => {
  const output = path.join(root, 'bad-worker-json');
  await captureRemote({
    source: 'sample/ticket',
    url: 'https://example.org/ticket',
    output,
    readSource: () => ({
      id: '42',
      scope: 'ticket',
      artifacts: [
        { name: 'metadata', format: 'json', content: '{' },
        { name: 'body', format: 'md', content: 'Bad — punctuation' },
      ],
      errors: [],
    }),
  });
  const report = replay(output, 2, base, policies);
  assert.match(
    report,
    /Policy ticket-bug .* incomplete: Invalid condition JSON/,
  );
  assert.match(report, /no-em-dash/);
  assert.doesNotMatch(report, /required-sections/);
});

const parseCondition = (text) => conditionData(new TextEncoder().encode(text));

test('a condition cannot depend on duplicate keys even with different JSON escapes', () => {
  assert.equal(
    parseCondition(String.raw`{"kind":"bug","k\u0069nd":"feature"}`),
    undefined,
  );
  assert.equal(
    parseCondition('{"outer":{"field":true, "field" : false}}'),
    undefined,
  );
  const valid = {
    first: { kind: 'bug' },
    second: { kind: 'feature' },
    title: '{"kind":"bug"}',
  };
  assert.deepEqual(parseCondition(JSON.stringify(valid)), valid);
});

test('a truncated Notion title leaves checkbox policies available on replay', {
  skip: !executable,
}, async () => {
  const output = path.join(root, 'short-title');
  const file = path.join(root, 'title.json');
  const [, notes] = await readPolicies(policies);
  await writeFile(
    file,
    JSON.stringify([
      {
        ...notes,
        id: 'title',
        when: { artifact: 'page.json', pointer: '/title', equals: 'published' },
      },
      notes,
    ]),
  );
  await captureRemote({
    source: 'notion',
    url: `https://www.notion.so/${page}`,
    token,
    output,
    request: async (url) =>
      Response.json(
        url.includes('/pages/')
          ? {
              id: page,
              properties: {
                Name: {
                  type: 'title',
                  title: Array.from({ length: 25 }, () => ({
                    type: 'mention',
                    plain_text: 'x',
                  })),
                },
                Published: { type: 'checkbox', checkbox: true },
              },
            }
          : { results: [paragraph(child, 'Hello {{name}}')], has_more: false },
      ),
  });
  const report = replay(output, 2, base, file);
  assert.match(report, /Policy title .* incomplete: Page title/);
  assert.match(report, /Policy published-notes .* applied/);
  assert.match(report, /prose-placeholder/);
});

const listed = { ...issue, number: 12, labels: ['bug'] };
const other = { ...issue, number: 13, node_id: 'issue13', title: 'One — two' };
const nextPage = {
  headers: { link: '<https://example.invalid/>; rel="next"' },
};
const batchFile = (output) => path.join(output, 'batch.json');
const replayBatch = (output, status, policy) =>
  replay(output, status, base, policy, 'replay-batch');

test('batch uses list evidence, follows PR-only pages and replays changed policies offline', async () => {
  const output = path.join(root, 'batch');
  const requests = [];
  const inventory = githubIssues(
    'example/repo',
    token,
    async (url, options) => {
      requests.push([url, options.redirect, options.headers.Authorization]);
      return requests.length === 1
        ? Response.json([{ pull_request: {} }], nextPage)
        : Response.json([listed, listed]);
    },
  );
  assert.equal(await runBatch(output, inventory, () => 0), 0);
  assert.deepEqual(
    requests,
    [1, 2].map((number) => [
      `https://api.github.com/repos/example/repo/issues?state=open&sort=created&direction=asc&per_page=100&page=${number}`,
      'error',
      `Bearer ${token}`,
    ]),
  );
  const saved = await readFile(batchFile(output), 'utf8');
  assert.ok(!saved.includes(token));
  const batch = JSON.parse(saved);
  assert.equal(batch.items.length, 1);
  assert.equal(batch.items[0].status, 0);
  if (!executable) {
    return;
  }

  replayBatch(output, 0);
  assert.match(replayBatch(output, 1, policies), /required-sections/);
  assert.equal(await readFile(batchFile(output), 'utf8'), saved);
});

test('incomplete discovery survives replay and broken captures leave independent findings', async () => {
  const output = path.join(root, 'partial-batch');
  let calls = 0;
  const inventory = githubIssues('example/repo', token, async () =>
    ++calls === 1
      ? Response.json([listed, { ...listed, body: 'edit' }, other], nextPage)
      : new Response(null, { status: 429 }),
  );
  assert.equal(await runBatch(output, inventory, () => 0), 2);
  assert.equal(calls, 2);
  const batch = JSON.parse(await readFile(batchFile(output), 'utf8'));
  assert.equal(batch.discoveryComplete, false);
  assert.equal(batch.count, 2);
  assert.deepEqual(batch.errors, [
    `Conflicting revisions of ${issueUrl}`,
    'HTTP 429',
  ]);
  if (!executable) {
    return;
  }
  assert.match(replayBatch(output, 2, policies), /required-sections/);
  await writeFile(path.join(output, '1', 'manifest.json'), '{}');
  const report = replayBatch(output, 2);
  assert.match(report, /Changed artifact/);
  assert.match(report, /no-em-dash/);
  await rm(path.join(output, '1'), { recursive: true });
  assert.match(replayBatch(output, 2), /no-em-dash/);
});

test('an empty collection requires successful enumeration and limits stop requests', async () => {
  for (const [name, response, status, expected] of [
    ['empty', Response.json([]), 0, 1],
    ['denied', new Response(null, { status: 403 }), 2, 1],
    ['limit', Response.json([{ pull_request: {} }], nextPage), 2, 100],
  ]) {
    let calls = 0;
    const inventory = githubIssues('example/repo', token, async () => {
      calls++;
      return response.clone();
    });
    const output = path.join(root, `batch-${name}`);
    assert.equal(await runBatch(output, inventory, assert.fail), status);
    assert.equal(calls, expected);
    if (executable) {
      replayBatch(output, status);
    }
  }
});

test('a capped Notion query can return a final page with useful evidence', async () => {
  const output = path.join(root, 'notion-batch');
  const url = `https://notion.so/${page}`;
  const calls = [];
  const request = async (endpoint) => {
    calls.push(endpoint);
    if (endpoint === 'query') {
      return Response.json({
        results: [{ id: page, url }],
        has_more: false,
        request_status: {
          type: 'incomplete',
          incomplete_reason: 'query_result_limit_reached',
        },
      });
    }
    if (endpoint.endsWith(page)) {
      return Response.json({
        id: page,
        properties: { Name: { type: 'title', title: [] } },
      });
    }
    return Response.json({
      results: [paragraph(child, 'Text')],
      has_more: false,
    });
  };
  const inventory = {
    scope: 'mock data source',
    async *discover() {
      const response = await request('query');
      const data = await response.json();
      for (const item of data.results) {
        yield {
          ...item,
          revision: 'fixture',
          capture: (directory) =>
            captureRemote({
              source: 'notion',
              url: item.url,
              output: directory,
              request,
              token,
            }),
        };
      }
      if (data.request_status.type === 'incomplete') {
        yield { error: data.request_status.incomplete_reason };
      }
    },
  };
  let checked = 0;
  assert.equal(
    await runBatch(output, inventory, (manifest) => {
      if (manifest.complete) {
        checked++;
      }
      return 0;
    }),
    2,
  );
  assert.equal(checked, 1);
  assert.equal(calls.length, 3);
  assert.match(
    await readFile(batchFile(output), 'utf8'),
    /query_result_limit_reached/,
  );
});

test('missing issue evidence leaves discovery complete and the batch incomplete', async () => {
  const output = path.join(root, 'missing-batch-body');
  const inventory = githubIssues('example/repo', token, async () =>
    Response.json([{ ...listed, body: undefined }, other]),
  );
  assert.equal(
    await runBatch(output, inventory, (manifest) =>
      manifest.complete ? 1 : 2,
    ),
    2,
  );
  const batch = JSON.parse(await readFile(batchFile(output), 'utf8'));
  assert.equal(batch.discoveryComplete, true);
  assert.deepEqual(
    batch.items.map((item) => item.status),
    [2, 1],
  );
  if (!executable) {
    return;
  }
  const report = replayBatch(output, 2);
  assert.match(report, /Missing issue body/);
  assert.match(report, /no-em-dash/);
  assert.match(report, /discovery complete, checked 1\/2/);
});

test('zero GitHub quota only prevents discovery when another page remains', async () => {
  for (const more of [true, false]) {
    let requests = 0;
    const inventory = githubIssues('example/repo', token, async () => {
      requests++;
      return Response.json([listed], {
        headers: {
          'x-ratelimit-remaining': '0',
          ...(more && nextPage.headers),
        },
      });
    });
    const output = path.join(root, `quota-${more}`);
    let checked = 0;
    const status = await runBatch(output, inventory, () => {
      checked++;
      return 0;
    });
    assert.equal(requests, 1);
    assert.equal(checked, 1);
    assert.equal(status, more ? 2 : 0);
  }
});

test('a final capture that exceeds the discovery deadline is still checked', async (t) => {
  const output = path.join(root, 'slow-save');
  let now = Date.now();
  t.mock.method(Date, 'now', () => now);
  const source = githubIssues('example/repo', token, async () =>
    Response.json([listed]),
  );
  const inventory = {
    scope: source.scope,
    async *discover() {
      for await (const item of source.discover()) {
        yield {
          ...item,
          async capture(directory) {
            const manifest = await item.capture(directory);
            now += 90_001;
            return manifest;
          },
        };
      }
    },
  };
  const checked = [];
  const status = await runBatch(output, inventory, (manifest) => {
    checked.push(manifest.id);
    return 0;
  });
  assert.equal(status, 2);
  assert.deepEqual(checked, [listed.node_id]);
  const batch = JSON.parse(await readFile(batchFile(output), 'utf8'));
  assert.deepEqual(batch.errors, ['Discovery deadline reached']);
});

test('evaluation failures do not prevent retrying a saved issue', async () => {
  const output = path.join(root, 'batch-retry');
  const inventory = githubIssues('example/repo', token, async () =>
    Response.json([listed]),
  );
  const status = await runBatch(output, inventory, () => {
    throw new Error('Batch deadline reached');
  });
  assert.equal(status, 2);
  const batch = JSON.parse(await readFile(batchFile(output), 'utf8'));
  assert.equal(batch.items[0].evaluationError, 'Batch deadline reached');
  assert.equal(await runBatch(output, undefined, () => 1), 1);
});

test('matching inline evidence fills the original slot in either listing order', async () => {
  const source = 'fixture/tickets';
  const first = { id: 'A', url: 'https://example.org/A', revision: '1' };
  const second = { id: 'B', url: 'https://example.org/B', revision: '2' };
  function inline(item) {
    return {
      ...item,
      capture: (output) =>
        captureRemote({
          source,
          output,
          url: item.url,
          readSource: () => ({
            id: item.id,
            scope: 'body',
            artifacts: [{ name: 'body', format: 'md', content: item.id }],
            errors: [],
          }),
        }),
    };
  }
  for (const [order, items] of [
    [0, [first, inline(second), inline(first)]],
    [1, [inline(first), inline(second), first]],
  ]) {
    const output = path.join(root, `mixed-${order}`);
    let reads = 0;
    const status = await runBatch(
      output,
      {
        scope: { source },
        async *discover() {
          yield* items;
        },
        retrieve() {
          reads++;
        },
      },
      () => 0,
    );
    assert.equal(status, 0);
    assert.equal(reads, 0);
    assert.equal(
      await readFile(path.join(output, '1', 'source-body.md'), 'utf8'),
      'A',
    );
    assert.equal(
      await readFile(path.join(output, '2', 'source-body.md'), 'utf8'),
      'B',
    );
  }
});

test('a deferred resource is retrieved once and replay never invokes discovery', async () => {
  const output = path.join(root, 'deferred');
  let calls = 0;
  const inventory = {
    scope: { source: 'fixture/tickets' },
    async *discover() {
      for (const position of [1, 2]) {
        yield {
          id: 'ticket',
          url: 'https://example.org/ticket',
          listing: { position },
        };
      }
    },
    async retrieve(entry, folder) {
      calls++;
      await captureRemote({
        source: inventory.scope.source,
        url: entry.url,
        output: folder,
        readSource: () => ({
          id: entry.id,
          scope: 'body',
          artifacts: [{ name: 'body', format: 'md', content: 'hello' }],
          errors: [],
        }),
      });
    },
  };
  assert.equal(await runBatch(output, inventory, () => 1), 1);
  const batch = JSON.parse(await readFile(batchFile(output), 'utf8'));
  assert.deepEqual(batch.items[0].listings, [{ position: 1 }, { position: 2 }]);
  assert.equal(await runBatch(output, undefined, () => 0), 0);
  assert.equal(calls, 1);
  await assert.rejects(
    runBatch(output, undefined, assert.fail, { format: 'other' }),
    /Invalid batch/,
  );
});

function sourceCommand(language, log, responses) {
  if (language === 'python') {
    const sdk = fileURLToPath(new URL('../../python', import.meta.url));
    return [
      'python3',
      '-c',
      `
import json, sys
sys.path.insert(0, ${JSON.stringify(sdk)})
from omnicaliber_worker import Fetcher, Worker

def read(operation, url):
    with open(${JSON.stringify(log)}, 'a') as stream:
        print(operation, url, file=stream)
    with open(${JSON.stringify(responses)}) as stream:
        return json.load(stream)[url]

tickets = Fetcher(lambda url: read('fetch', url), lambda url: read('enumerate', url))
Worker('sample', '1.0.0', {'tickets': tickets}).serve()
`,
    ];
  }
  const sdk = new URL('../src/worker.ts', import.meta.url);
  return [
    process.execPath,
    '--input-type=module',
    '-e',
    String.raw`
import { appendFile, readFile } from 'node:fs/promises';
import { Fetcher, Worker } from '${sdk}';

async function read(operation, url) {
  await appendFile(${JSON.stringify(log)}, operation + ' ' + url + '\n');
  return JSON.parse(await readFile(${JSON.stringify(responses)}, 'utf8'))[url];
}

const tickets = new Fetcher({
  fetch: url => read('fetch', url),
  enumerate: url => read('enumerate', url),
});
await new Worker('sample', '1.0.0', { tickets }).serve();
`,
  ];
}

async function checkCollection(language) {
  const directory = await mkdtemp(path.join(root, language));
  const log = path.join(directory, 'calls.txt');
  const config = path.join(directory, 'enumerate.json');
  const plugin = path.join(directory, 'enumerator.json');
  const responses = path.join(directory, 'responses.json');
  const evidence = {
    id: 'A',
    scope: 'title',
    artifacts: [{ name: 'title', format: 'md', content: 'One — two' }],
    errors: [],
  };
  const first = {
    id: 'A',
    url: 'https://example.org/A',
    revision: '1',
    evidence,
  };
  const second = { id: 'B', url: 'https://example.org/B', revision: '2' };
  const all = {
    scope: 'tickets',
    items: [first, second, second],
    errors: [],
  };
  await writeFile(
    responses,
    JSON.stringify({
      [second.url]: {
        ...evidence,
        id: 'B',
        artifacts: [{ name: 'body', format: 'md', content: 'clean' }],
      },
      'https://example.org/all': all,
      'https://example.org/partial': {
        scope: 'tickets',
        errors: ['Page unavailable'],
        items: [
          ...all.items,
          { ...first, id: 'C' },
          { ...second, url: 'file:///not-allowed' },
          { ...second, revision: '3' },
        ],
      },
      'https://example.org/empty': { ...all, items: [] },
      'https://example.org/invalid': { scope: 'tickets', items: all.items },
    }),
  );
  await writeFile(
    plugin,
    JSON.stringify({
      id: 'sample',
      version: '1.0.0',
      protocol: 2,
      command: sourceCommand(language, log, responses),
      encoding: language === 'javascript' ? 'msgpack' : undefined,
      fetchers: ['tickets', 'single'],
      enumerators: ['tickets'],
    }),
  );
  await writeFile(
    config,
    JSON.stringify({
      plugins: [
        { manifest: 'enumerator.json', version: '1.0.0', timeout_seconds: 3 },
      ],
      rules: { 'omnicaliber/no-em-dash': { severity: 'error' } },
    }),
  );
  for (const [name, status] of [
    ['single', 2],
    ['all', 1],
    ['partial', 2],
    ['empty', 0],
    ['invalid', 2],
  ]) {
    const output = path.join(directory, `collection-${name}`);
    const source = name === 'single' ? 'sample/single' : 'sample/tickets';
    const result = spawnSync(
      process.execPath,
      [
        ...captureArguments(
          source,
          `https://example.org/${name}`,
          output,
          config,
        ),
        '--enumerate',
      ],
      { encoding: 'utf8', timeout: 15_000, killSignal: 'SIGKILL' },
    );
    assert.ifError(result.error);
    assert.equal(result.status, status, result.stderr);
    const batch = JSON.parse(await readFile(batchFile(output), 'utf8'));
    assert.equal(batch.discoveryComplete, status !== 2);
    if (name === 'partial' || name === 'all') {
      assert.equal(batch.count, 2);
      assert.deepEqual(
        batch.items.map((item) => item.status),
        [1, 0],
      );
      assert.match(
        replay(output, status, config, undefined, 'replay-batch'),
        /no-em-dash/,
      );
    }
    if (name !== 'partial') {
      continue;
    }

    assert.match(result.stderr, /Page unavailable/);
    assert.match(result.stderr, /mismatched evidence identity/);
    assert.match(result.stderr, /Conflicting revisions/);
  }
  const calls = await readFile(log, 'utf8');
  assert.deepEqual(calls.trim().split('\n'), [
    'enumerate https://example.org/all',
    'fetch https://example.org/B',
    'enumerate https://example.org/partial',
    'fetch https://example.org/B',
    'enumerate https://example.org/empty',
    'enumerate https://example.org/invalid',
  ]);
}

for (const language of ['python', 'javascript']) {
  test(
    `${language} enumerates inline evidence and retrieves deferred items once`,
    {
      skip: !executable,
    },
    () => checkCollection(language),
  );
}

test('the TypeScript ticket worker checks the whole list with one HTTP request', {
  skip: !executable,
}, async () => {
  const tickets = await readFile(
    '../examples/source-worker/tickets.json',
    'utf8',
  );
  const requests = [];
  const server = createServer((request, response) => {
    requests.push(request.url);
    response.end(tickets);
  });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const output = path.join(root, 'tickets');
  const url = `http://127.0.0.1:${server.address().port}/tickets.json`;
  try {
    await promisify(execFile)(
      process.execPath,
      [
        ...captureArguments(
          'board/ticket',
          url,
          output,
          '../examples/source-worker/source.json',
        ),
        '--enumerate',
        '--resource-policy',
        policies,
      ],
      { timeout: 15_000, killSignal: 'SIGKILL' },
    );
  } finally {
    server.close();
  }
  assert.deepEqual(requests, ['/tickets.json']);
  const batch = JSON.parse(await readFile(batchFile(output), 'utf8'));
  assert.deepEqual(
    batch.items.map((item) => item.id),
    ['BUG-42', 'IDEA-7'],
  );
  assert.match(
    replay(output, 0, base, policies, 'replay-batch'),
    /checked 2\/2/,
  );
});
