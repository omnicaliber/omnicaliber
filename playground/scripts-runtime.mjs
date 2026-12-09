import {copyFileSync, mkdirSync, readdirSync} from 'node:fs';
const output = new URL('./public/runtime/', import.meta.url);
mkdirSync(output, {recursive:true});
for (const [directory, pattern] of [
  ['tesseract.js-core', /^tesseract-core.*\.(wasm|js)$/],
  ['onnxruntime-web/dist', /^ort-wasm-simd-threaded\.asyncify\.(mjs|wasm)$/],
]) {
  const source = new URL(`./node_modules/${directory}/`, import.meta.url);
  for (const file of readdirSync(source)) if (pattern.test(file)) copyFileSync(new URL(file,source),new URL(file,output));
}
copyFileSync(new URL('./node_modules/tesseract.js/dist/worker.min.js',import.meta.url),new URL('tesseract-worker.js',output));
copyFileSync(new URL('./node_modules/@tesseract.js-data/eng/4.0.0_best_int/eng.traineddata.gz',import.meta.url),new URL('eng.traineddata.gz',output));
