import babelParser from '@babel/eslint-parser';
import unicorn from 'eslint-plugin-unicorn';

export default [
  {
    files: [
      'javascript/**/*.ts',
      'playground/src/**/*.ts',
      'playground/src/**/*.tsx',
      'playground/vite.config.ts',
      'javascript/**/*.mjs',
      'examples/**/*.mjs',
      'eslint.config.mjs',
    ],
    ...unicorn.configs.recommended,
    rules: {
      ...unicorn.configs.recommended.rules,
      // Native parent IDs use null; Biome permits the nullish comparison idiom.
      'unicorn/no-null': 'off',
      // Biome owns literal formatting.
      'unicorn/number-literal-case': 'off',
    },
    languageOptions: {
      parser: babelParser,
      ecmaVersion: 'latest',
      sourceType: 'module',
      parserOptions: {
        requireConfigFile: false,
        babelOptions: {
          babelrc: false,
          configFile: false,
          parserOpts: { plugins: ['typescript', 'jsx'] },
        },
      },
    },
    linterOptions: { reportUnusedDisableDirectives: 'error' },
  },
];
