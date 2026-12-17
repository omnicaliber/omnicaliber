import assert from 'node:assert/strict';
import { test } from 'node:test';
import { evaluateOrdering } from '../src/index.ts';
import { documentRule, Worker } from '../src/worker.ts';

test('a procedure worker maps event indices to prose findings', async () => {
  const worker = new Worker('test', '1', {
    steps: documentRule({
      options: (value) => value,
      check(document) {
        const steps = Array.from(
          document.prose.matchAll(/\b(setup|teardown)\b/gu),
          (match) => ({
            start: match.index,
            end: match.index + match[0].length,
            proposition: match[0],
          }),
        );
        const [report] = evaluateOrdering({
          events: steps.map(({ proposition }) => ({ proposition })),
          complete: true,
          checks: [
            {
              scope: 'global',
              pattern: {
                kind: 'precedence',
                cause: 'setup',
                effect: 'teardown',
              },
            },
          ],
        });
        assert.deepEqual(report.inconclusive, []);
        return report.violations.map((index) => {
          assert.notEqual(index, null);
          const step = steps[Number(index)];
          return document.proseFinding(
            step.start,
            step.end,
            'Run setup first.',
          );
        });
      },
    }),
  });
  const [answer] = await Array.fromAsync(
    worker.respond({
      protocol: 2,
      request: 1,
      operation: 'check',
      root: '/project',
      checks: [{ export: 'steps', options: {} }],
      snapshot: { digest: 'digest', byte_length: 26 },
      prose: { text: 'é teardown setup teardown', words: 4 },
    }),
  );
  assert.deepEqual(answer.result, {
    findings: [
      {
        location: { kind: 'prose', span: { start: 3, end: 11 } },
        message: 'Run setup first.',
      },
    ],
  });
});

test('a batch keeps unknown results separate and rejects unsafe ticks', () => {
  const reports = evaluateOrdering({
    events: [{ proposition: 'a' }, { proposition: 'b' }],
    complete: false,
    checks: [
      { scope: 'global', pattern: { kind: 'existence', proposition: 'c' } },
      {
        scope: { after: 'a' },
        pattern: {
          kind: 'response',
          stimulus: 'a',
          response: 'b',
          within: { bytes: 1 },
        },
      },
    ],
  });
  assert.deepEqual(
    reports.map((report) => report.inconclusive),
    [[null], [0]],
  );
  assert.throws(
    () =>
      evaluateOrdering({
        events: [{ proposition: 'a', at: { bytes: NaN } }],
        complete: true,
        checks: [],
      }),
    RangeError,
  );
});

test('a fourth flash on the inclusive window boundary exceeds the limit', () => {
  const [report] = evaluateOrdering({
    events: [0, 300, 750, 1000].map((milliseconds) => ({
      proposition: 'flash',
      at: { milliseconds },
    })),
    complete: true,
    checks: [
      {
        scope: 'global',
        pattern: {
          kind: 'within_window',
          proposition: 'flash',
          window: { milliseconds: 1000 },
          at_most: 3,
        },
      },
    ],
  });
  assert.deepEqual(report, { violations: [3], inconclusive: [] });
});

test('only an omitted bound allows unbounded precedence', () => {
  const events = [{ proposition: 'setup' }, { proposition: 'teardown' }];
  const pattern = {
    kind: 'precedence',
    cause: 'setup',
    effect: 'teardown',
  } as const;
  const [report] = evaluateOrdering({
    events,
    complete: true,
    checks: [{ scope: 'global', pattern }],
  });
  assert.deepEqual(report, { violations: [], inconclusive: [] });
  assert.throws(
    () =>
      evaluateOrdering({
        events,
        complete: true,
        checks: [
          {
            scope: 'global',
            pattern: { ...pattern, within: JSON.parse('null') },
          },
        ],
      }),
    /null/u,
  );
});
