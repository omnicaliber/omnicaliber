import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { defineConfig } from 'vite';
export default defineConfig({
  base: './',
  plugins: [
    {
      name: 'development-csp',
      apply: 'serve',
      // Vite injects development styles and its HMR client; production retains the CSP.
      transformIndexHtml: (html) =>
        html.replace(/<meta http-equiv="Content-Security-Policy"[^>]*>/, ''),
    },
  ],
  define: {
    __REVISION__: JSON.stringify(
      execFileSync('git', ['rev-parse', '--short', 'HEAD'], {
        encoding: 'utf8',
      }).trim(),
    ),
  },
  oxc: { jsx: { importSource: 'preact' } },
  worker: { format: 'es' },
  build: {
    manifest: true,
    rollupOptions: {
      preserveEntrySignatures: 'strict',
      input: {
        app: fileURLToPath(new URL('index.html', import.meta.url)),
        engine: fileURLToPath(new URL('src/engine.ts', import.meta.url)),
      },
      output: {
        entryFileNames: (chunk) =>
          chunk.name === 'engine'
            ? 'engine/engine.js'
            : 'assets/[name]-[hash].js',
      },
    },
  },
});
