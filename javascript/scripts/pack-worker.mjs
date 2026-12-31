import { execFileSync } from 'node:child_process';
import {
  copyFileSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const sdk = path.join(root, 'javascript');
const distribution = path.join(root, 'dist', 'javascript');
const { version, engines, dependencies } = JSON.parse(
  readFileSync(path.join(sdk, 'package.json'), 'utf8'),
);
mkdirSync(distribution, { recursive: true });
const stage = mkdtempSync(path.join(distribution, 'stage-'));
try {
  execFileSync(
    path.join(sdk, 'node_modules/.bin/tsc'),
    [
      '--ignoreConfig',
      '--strict',
      '--module',
      'NodeNext',
      '--target',
      'ES2024',
      '--types',
      'node',
      '--rewriteRelativeImportExtensions',
      '--declaration',
      '--rootDir',
      root,
      '--outDir',
      stage,
      'src/worker.ts',
    ],
    { cwd: sdk, stdio: 'inherit', timeout: 60_000 },
  );
  for (const name of ['LICENSE', 'NOTICE']) {
    copyFileSync(path.join(root, name), path.join(stage, name));
  }
  writeFileSync(
    path.join(stage, 'package.json'),
    JSON.stringify({
      name: 'omnicaliber-worker',
      version,
      license: 'Apache-2.0',
      type: 'module',
      exports: './javascript/src/worker.js',
      engines,
      dependencies: { '@msgpack/msgpack': dependencies['@msgpack/msgpack'] },
    }),
  );
  execFileSync('npm', ['pack', '--pack-destination', distribution], {
    cwd: stage,
    stdio: 'inherit',
    timeout: 60_000,
  });
} finally {
  rmSync(stage, { recursive: true, force: true });
}
