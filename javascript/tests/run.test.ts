import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import {
  Document,
  EmDashFrequency,
  type Finding,
  listRules,
  NoEmDash,
  run,
} from '../src/index.ts';

// A custom callback finding for the first em dash.
function emDashFinding(document: Document): Finding {
  const start = Buffer.from(document.source).indexOf('—');
  return {
    ruleId: 'custom/dash',
    message: 'Avoid em dashes.',
    location: document.location(start, start + 3),
  };
}

test('Rust owns baseline matching and preserves partial callback findings', () => {
  const document = new Document('An example—aside.');
  // Built-in em-dash findings are warnings; the callback's error gates.
  const rules = {
    'omnicaliber/no-em-dash': new NoEmDash(),
    'custom/dash': {
      *check(source: Document) {
        yield emDashFinding(source);
      },
    },
  };
  const initial = run(document, rules, {
    path: 'input.md',
    generateBaseline: true,
  });
  assert.equal(initial.report.gate, 'findings');
  assert.deepEqual(
    initial.report.artifacts[0].findings
      .map((finding) => finding.severity)
      .toSorted((a, b) => a.localeCompare(b)),
    ['error', 'warning'],
  );
  const accepted = run(document, rules, {
    path: 'input.md',
    baseline: JSON.stringify(initial.baseline),
  });
  assert.equal(accepted.report.gate, 'clean');
  assert.ok(
    accepted.report.artifacts[0].findings.every((finding) => finding.accepted),
  );
  const partial = run(
    document,
    {
      'custom/partial': {
        *check(source: Document) {
          yield emDashFinding(source);
          throw new Error('failed after yielding');
        },
      },
    },
    { path: 'input.md', generateBaseline: true },
  );
  assert.equal(partial.report.completion, 'partial');
  assert.equal(partial.report.gate, 'error');
  assert.equal(partial.report.artifacts[0].findings.length, 1);
  assert.equal(partial.baseline, null);
  assert.ok(partial.baseline_error);
});

test('invalid numeric confidence preserves valid siblings and prevents baselines', () => {
  const document = new Document('a—b');
  const original = emDashFinding(document);
  for (const confidence of [NaN, Infinity, -Infinity]) {
    const result = run(
      document,
      {
        'project/check': {
          *check() {
            yield original;
            yield { ...original, confidence };
            yield original;
          },
        },
      },
      { path: 'input.md', generateBaseline: true },
    );
    assert.equal(result.report.completion, 'partial');
    assert.equal(result.report.gate, 'error');
    assert.equal(result.report.artifacts[0].findings.length, 2);
    assert.equal(result.report.artifacts[0].failures.length, 1);
    assert.equal(result.baseline, null);
    assert.ok(result.baseline_error);
  }
});

test('frequency measurements survive shared result capture', () => {
  const document = new Document('a—b');
  const location = document.location(1, 4);
  const result = run(
    document,
    {
      'custom/frequency': {
        *check() {
          yield {
            ruleId: 'custom/frequency',
            message: 'Too frequent.',
            location,
            frequency: {
              count: 1,
              words: 2,
              per1000Words: 500,
              maxPer1000Words: 0,
              locations: [location],
            },
          };
        },
      },
    },
    { path: 'input.md' },
  );
  assert.deepEqual(result.report.artifacts[0].findings[0].frequency, {
    count: 1,
    words: 2,
    rate: 500,
    per: 1000,
    maximum: 0,
    exceeded: true,
    occurrences: null,
  });
});

test('Rust evaluates built-in frequency handles', () => {
  const result = run(
    new Document('a—b'),
    { 'omnicaliber/em-dash-frequency': new EmDashFrequency(0) },
    { path: 'input.md' },
  );
  const [finding, ...extra] = result.report.artifacts[0].findings;
  assert.deepEqual(extra, []);
  assert.deepEqual(finding.producer, { runner: 'builtin' });
  assert.ok(finding.frequency);
  assert.deepEqual(
    [finding.frequency.count, finding.frequency.per, finding.frequency.maximum],
    [1, 1000, 0],
  );
  assert.equal(finding.frequency.rate, 1000 / finding.frequency.words);
  assert.equal(finding.frequency.exceeded, true);
});

test('semantic revisions and duplicates prevent acceptance transfer', () => {
  const document = new Document('An example—aside.');
  const rules = {
    'omnicaliber/no-em-dash': new NoEmDash(),
    'custom/dash': {
      *check(source: Document) {
        yield emDashFinding(source);
      },
    },
  };
  const initial = run(document, rules, {
    path: 'input.md',
    semantics: 'v1',
    generateBaseline: true,
  });
  const baseline = JSON.stringify(initial.baseline);
  const changed = run(document, rules, {
    path: 'input.md',
    semantics: 'v2',
    baseline,
  });
  // The caller's revision covers its own callbacks, not built-in rules.
  assert.deepEqual(
    Object.fromEntries(
      changed.report.artifacts[0].findings.map((finding) => [
        finding.rule_id,
        finding.accepted,
      ]),
    ),
    { 'omnicaliber/no-em-dash': true, 'custom/dash': false },
  );
  const duplicate = run(
    new Document('An example—aside.\nAn example—aside.'),
    rules,
    { path: 'input.md', semantics: 'v1', baseline },
  );
  assert.equal(duplicate.report.version, 4);
  assert.ok(
    duplicate.report.artifacts[0].findings.every(
      (finding) => !finding.accepted,
    ),
  );
  assert.ok(duplicate.report.artifacts[0].comparison);
});

test('reserved identities require the matching SDK-owned handle before callbacks run', () => {
  const document = new Document('a—b');
  let wasCalled = false;
  const callback = {
    *check() {
      wasCalled = true;
      yield emDashFinding(document);
    },
  };
  for (const id of [
    'omnicaliber/no-em-dash',
    'no-em-dash',
    'builtin/no-em-dash',
  ]) {
    assert.throws(() =>
      run(document, { [id]: callback }, { path: 'input.md' }),
    );
    assert.equal(wasCalled, false);
  }
  assert.throws(() =>
    run(document, { 'project/renamed': new NoEmDash() }, { path: 'input.md' }),
  );
  assert.throws(() =>
    run(
      document,
      { 'omnicaliber/em-dash-frequency': new NoEmDash() },
      { path: 'input.md' },
    ),
  );
});

test('subclass callbacks cannot inherit first-party provenance', () => {
  class Custom extends NoEmDash {
    *check() {
      yield* [];
      throw new Error('must not execute');
    }
  }
  assert.throws(
    () =>
      run(
        new Document('text'),
        { 'omnicaliber/no-em-dash': new Custom() },
        { path: 'input.md' },
      ),
    /reserved/,
  );
});

test('metadata listing exposes rule-owned schemas without evaluating rules', () => {
  const catalog = listRules();
  const expected = JSON.parse(
    readFileSync(
      new URL('../../schemas/rules-native.json', import.meta.url),
      'utf8',
    ),
  ) as { id: string }[];
  assert.deepEqual(
    catalog.map((rule) => rule.id),
    expected.map((rule) => rule.id),
  );
  assert.equal(new Set(catalog.map((rule) => rule.id)).size, catalog.length);
  const preferred = catalog.find(
    (rule) => rule.id === 'omnicaliber/preferred-terms',
  );
  assert.ok(preferred?.availability.available);
  assert.ok(preferred.options_schema.properties);
  assert.ok(preferred.summary);
});

test('configured built-in options change SDK baseline semantics', () => {
  const document = new Document('An example—aside.');
  const execute = (maximum: number) =>
    run(
      document,
      { 'omnicaliber/em-dash-frequency': new EmDashFrequency(maximum) },
      { path: 'input.md' },
    );
  assert.notDeepEqual(
    execute(1).report.artifacts[0].evaluation_identities,
    execute(2).report.artifacts[0].evaluation_identities,
  );
});
