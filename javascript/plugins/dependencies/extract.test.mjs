import assert from 'node:assert/strict';
import test from 'node:test';
import { extract } from './extract.mjs';

const request = (files, options = {}) => ({
  request_identity: 'fixture',
  files: Object.fromEntries(
    Object.entries(files).map(([name, source]) => [name, { source }]),
  ),
  terminals: ['native'],
  options,
});

test('re-exports, aliases, type imports, and original Unicode evidence', async () => {
  const source =
    '// café\nimport native from "native"; export const binding = native;';
  const result = await extract(
    request({
      'worker.ts':
        'export { binding as renamed } from "./helper.ts"; import type { Shape } from "native";',
      'helper.ts': source,
    }),
  );
  assert.ok(
    result.imports.some(
      (edge) => edge.source === 'worker.ts' && edge.target === 'helper.ts',
    ),
  );
  assert.ok(
    result.imports.some(
      (edge) => edge.target === 'native' && edge.kind === 'type-only',
    ),
  );
  const edge = result.imports.find(
    (edge) => edge.source === 'helper.ts' && edge.target === 'native',
  );
  assert.equal(
    Buffer.from(source).subarray(edge.span.start, edge.span.end).toString(),
    'import native from "native";',
  );
  assert.deepEqual(result.outcomes, []);
});

test('missing and dynamic imports plus parse failures retain known dependencies', async () => {
  const result = await extract(
    request({
      'worker.ts':
        'import n from "native"; import "./missing.ts"; import(name);',
      'broken.ts': 'const broken: = ;',
    }),
  );
  assert.ok(result.imports.some((edge) => edge.target === 'native'));
  assert.ok(
    result.nodes.some(
      (node) => node.id === 'missing.ts' && node.kind === 'unresolved',
    ),
  );
  assert.ok(
    result.outcomes.some((outcome) => outcome.reason.includes('computed')),
  );
  assert.ok(
    result.outcomes.some((outcome) => outcome.reason.includes('parser')),
  );
});

test('captured tsconfig paths resolve aliases', async () => {
  const result = await extract(
    request(
      {
        'worker.ts': 'export {x} from "@local/helper";',
        'lib/helper.ts': 'export const x=1;',
        'tsconfig.json': JSON.stringify({
          compilerOptions: { baseUrl: '.', paths: { '@local/*': ['lib/*'] } },
        }),
      },
      { tsconfig: 'tsconfig.json' },
    ),
  );
  assert.ok(result.imports.some((edge) => edge.target === 'lib/helper.ts'));
  assert.deepEqual(result.outcomes, []);
});

test('Node-prefixed builtins retain their source evidence', async () => {
  const result = await extract({
    request_identity: 'builtins',
    options: {},
    terminals: [],
    files: {
      'worker.ts': {
        source: "import { AsyncLocalStorage } from 'node:async_hooks';\n",
      },
    },
  });
  assert.deepEqual(result.outcomes, []);
  assert.equal(result.imports[0].target, 'node:async_hooks');
  assert.equal(
    result.nodes.find((node) => node.id === 'node:async_hooks').kind,
    'stdlib',
  );
});
