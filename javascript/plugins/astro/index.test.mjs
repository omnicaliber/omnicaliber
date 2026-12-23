import assert from 'node:assert/strict';
import { Buffer } from 'node:buffer';
import { execFileSync } from 'node:child_process';
import process from 'node:process';
import test from 'node:test';
import manifest from './plugin.json' with { type: 'json' };

function run(sources, options = {}) {
  const input = sources
    .map((source, request) =>
      JSON.stringify({
        operation: 'adapt',
        request,
        protocol: 2,
        export: 'prose',
        source,
        options,
        snapshot: { index: request },
      }),
    )
    .join('\n');
  const output = execFileSync(process.execPath, manifest.command.slice(1), {
    cwd: new URL('.', import.meta.url),
    input,
    encoding: 'utf8',
    timeout: 10_000,
  });
  const replies = output
    .trim()
    .split('\n')
    .map((line) => JSON.parse(line));
  assert.equal(replies.length, sources.length);
  for (const [index, reply] of replies.entries()) {
    assert.equal(reply.id, manifest.id);
    assert.equal(reply.version, manifest.version);
    assert.equal(reply.protocol, manifest.protocol);
    assert.equal(reply.export, 'prose');
    assert.equal(reply.request, index);
    if (reply.result) {
      assert.deepEqual(reply.result.snapshot, { index });
    }
  }
  return replies;
}

function located(source, options) {
  const [reply] = run([source], options);
  assert.equal(reply.error, undefined);
  const bytes = Buffer.from(source);
  return reply.result.fragments
    .filter(Boolean)
    .map(({ text, span }) => [
      text,
      bytes.subarray(span.start, span.end).toString(),
    ]);
}

test('template copy inside expressions, UTF-8 byte offsets and entity spelling', () => {
  const source =
    '---\r\n// 😀\r\nconst a = "omit";\r\n---\r\n<Page title="omit">Café &amp; tea{items.map(i => <b>Buy</b>)}</Page>';
  assert.deepEqual(located(source), [
    ['Café ', 'Café '],
    ['&', '&amp;'],
    [' tea', ' tea'],
    ['Buy', 'Buy'],
  ]);
});

test('skip code, hidden content, HTML comments, styles and data scripts', () => {
  const source =
    '<pre>code</pre><!-- omit --><p hidden>hide</p><div hidden="hidden">omit</div><style>p{color:red}</style><script type="application/ld+json">{"text":"omit"}</script><script>const a="omit"</script><p>Show</p>';
  assert.deepEqual(located(source), [['Show', 'Show']]);
});

test('opt in to comments, named attributes and selected array fields', () => {
  const source =
    '---\n// 😀\nconst cards = [{id:"skip", "label":"Hello\\nthere"}] as const;\n---\n<Card title="Café" id="skip" alt={variable}/>{/*note*/}<script>// client\n</script>';
  assert.deepEqual(
    located(source, {
      comments: true,
      attributes: ['title', 'alt'],
      fields: ['cards[*].label'],
    }),
    [
      [' 😀', ' 😀'],
      ['Hello\nthere', String.raw`Hello\nthere`],
      ['Café', 'Café'],
      ['note', 'note'],
      [' client', ' client'],
    ],
  );
});

test('parse and selection failures stay with the affected request', () => {
  const replies = run(
    [
      '<p>bad</div>',
      '---\nconst x: = ;\n---\n<p>ok</p>',
      '---\nconst cards=[{label:getText()}]\n---',
      '---\nconst cards=[{label:"a", ...props}]\n---',
      '<p>Good</p>',
    ],
    { fields: ['cards[*].label'] },
  );
  assert.match(replies[0].error, /closing tag/i);
  assert.match(replies[1].error, /unexpected token/i);
  assert.match(replies[2].error, /string literal/);
  assert.match(replies[3].error, /unambiguous/);
  assert.equal(replies[4].result.fragments.at(-1).text, 'Good');
});

test('HTML hidden is case insensitive and component props have no HTML semantics', () => {
  assert.deepEqual(
    located(
      '<p HIDDEN>omit</p><Card hidden>Title</Card><p hidden={flag}>Conditional</p>',
    ),
    [
      ['Title', 'Title'],
      ['Conditional', 'Conditional'],
    ],
  );
});

test('destructuring a selected name fails, but reading a key of the same name does not', () => {
  const patterns = [
    '{cards}',
    '[cards]',
    '{x: {cards = []}}',
    '[,,...cards]',
    '{cards: other}',
  ];
  const replies = run(
    patterns.map(
      (pattern) => `---\nconst ${pattern} = data;\n---\n<p>Title</p>`,
    ),
    { fields: ['cards[*].label'] },
  );
  const failures = replies.slice(0, -1);
  for (const reply of failures) {
    assert.match(reply.error, /array literal/);
  }
  assert.equal(replies.at(-1).result.fragments.at(-1).text, 'Title');
});
