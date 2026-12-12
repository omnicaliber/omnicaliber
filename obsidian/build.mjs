import { execFileSync } from 'node:child_process';
import { copyFileSync, mkdirSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { build } from 'esbuild';

const directory = fileURLToPath(new URL('.', import.meta.url));
const root = path.resolve(directory, '..');
const { target_directory: target } = JSON.parse(
  execFileSync(
    'cargo',
    ['metadata', '--locked', '--format-version=1', '--no-deps'],
    { cwd: root },
  ),
);
// The linked grammars need the wasm32 C toolchain settings (ADR 0051).
execFileSync(
  'bash',
  [
    '-c',
    'source scripts/wasm-c-toolchain.sh && exec cargo build --locked -p omnicaliber-browser --target wasm32-unknown-unknown',
  ],
  { cwd: root, stdio: 'inherit' },
);
execFileSync(
  'node',
  [
    'scripts/check-wasm-imports.mjs',
    path.join(target, 'wasm32-unknown-unknown/debug/omnicaliber_browser.wasm'),
  ],
  { cwd: root, stdio: 'inherit' },
);
mkdirSync(path.join(directory, 'generated'), { recursive: true });
execFileSync(
  'wasm-bindgen',
  [
    path.join(target, 'wasm32-unknown-unknown/debug/omnicaliber_browser.wasm'),
    '--target',
    'web',
    '--out-dir',
    path.join(directory, 'generated'),
    '--out-name',
    'engine',
  ],
  { stdio: 'inherit' },
);
// esbuild imports raw bytes, rather than the Wasm exports described by wasm-bindgen.
writeFileSync(
  path.join(directory, 'generated/engine_bg.wasm.d.ts'),
  'declare const bytes: Uint8Array<ArrayBuffer>;\nexport default bytes;\n',
);
await build({
  absWorkingDir: directory,
  entryPoints: ['src/main.ts'],
  bundle: true,
  external: ['obsidian', '@codemirror/state', '@codemirror/view'],
  format: 'cjs',
  platform: 'browser',
  target: 'es2022',
  loader: { '.wasm': 'binary' },
  // The module is compiled from bundled bytes; no asset URL or fetch is needed.
  define: { 'import.meta.url': '""' },
  outfile: path.join(directory, 'dist/main.js'),
});
copyFileSync(
  path.join(directory, 'manifest.json'),
  path.join(directory, 'dist/manifest.json'),
);

copyFileSync(
  path.join(directory, 'styles.css'),
  path.join(directory, 'dist/styles.css'),
);
