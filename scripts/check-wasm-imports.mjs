// Fail when a wasm module imports from `env`. A C symbol that the archiver
// failed to index becomes such an import and only fails when the engine loads.
import { readFileSync } from 'node:fs';

const [file] = process.argv.slice(2);
if (!file) {
  console.error('usage: node scripts/check-wasm-imports.mjs FILE.wasm');
  process.exit(2);
}
const missing = WebAssembly.Module.imports(
  new WebAssembly.Module(readFileSync(file)),
)
  .filter((entry) => entry.module === 'env')
  .map((entry) => entry.name);
if (missing.length > 0) {
  console.error(`unresolved C symbols in ${file}: ${missing.join(', ')}`);
  process.exit(1);
}
