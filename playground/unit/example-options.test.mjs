import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import test from 'node:test';
import init, {listRules, validateRuleOptions} from '../generated/engine.js';
import {defaultOptions} from '../src/checks.ts';
import {acronymOptions, documentPolicyOptions, initialSettings} from '../src/config.ts';

await init({module_or_path: await readFile(new URL('../generated/engine_bg.wasm', import.meta.url))});
const catalog = listRules();

test('every native rule has example options accepted by its real validator', () => {
  for (const rule of catalog) {
    assert.doesNotThrow(() => validateRuleOptions(rule.id, defaultOptions(rule)), rule.id);
  }
});

// These checks need the project's own settings.
const projectSpecific = [
  'omnicaliber/front-matter-schema',
  'omnicaliber/email-address-policy',
  'omnicaliber/required-sections',
  'omnicaliber/name-sets',
];

const suppressionChecks = ['omnicaliber/suppression-reason', 'omnicaliber/unused-suppression'];

test('defaults select local content checks with frequency instead of the em-dash ban', () => {
  const expected = catalog.filter(rule => rule.availability.available &&
    rule.services.length === 0 && !suppressionChecks.includes(rule.id) &&
    rule.id !== 'omnicaliber/no-em-dash' && !projectSpecific.includes(rule.id)).map(rule => rule.id);
  assert.deepEqual([...initialSettings.enabled].sort(), expected.sort());
});

test('default and example settings options pass their rule validators', () => {
  const settings = [
    ...Object.entries(initialSettings.options),
    ...Object.entries(documentPolicyOptions),
    ...Object.values(acronymOptions).map(options => ['omnicaliber/acronym-expansion', options]),
  ];
  for (const [id, options] of settings) {
    assert.doesNotThrow(() => validateRuleOptions(id, options), id);
  }
});
