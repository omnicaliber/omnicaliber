import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import Ajv from 'ajv';
import { parse } from 'yaml';

const read = (file) => readFileSync(new URL(file, import.meta.url), 'utf8');
const schema = JSON.parse(read('public/setup-cache.schema.json'));
const validate = new Ajv().compile(schema);
const action = parse(read('../github/setup-cache/action.yml'));
const inputs = schema.definitions.inputs.properties;
assert.deepEqual(Object.keys(inputs).sort(), Object.keys(action.inputs).sort());
for (const [name, field] of Object.entries(action.inputs)) {
  assert.equal(String(inputs[name].default), field.default, name);
  assert.ok(inputs[name].description, name);
}

function example(file) {
  const block = read(file).match(/^ *```yaml\n([\s\S]*?)^ *```/m);
  assert.ok(block, file);
  return parse(block[1]);
}

const steps = example('src/content/docs/how-to/github-cache.md');
const workflow = (steps) => ({ jobs: { check: { steps } } });
const check = (options) => validate(workflow([{ ...steps[0], with: options }]));
assert.equal(validate(example('../github/setup-cache/README.md')), true);
assert.equal(validate(workflow(steps)), true);
assert.equal(
  check({
    publish: `\${{ github.ref == 'refs/heads/main' }}`,
    'allow-public': 'false',
  }),
  true,
);
for (const options of [
  { publish: 'sometimes' },
  { 'allow-public': 1 },
  { namespace: ' ' },
  { namespace: 'one\ntwo' },
  { token: '' },
  { unknown: true },
]) {
  assert.equal(check(options), false, JSON.stringify(options));
}
const unrelated = { uses: 'actions/checkout@v7', with: { path: 'src' } };
assert.equal(validate(workflow([unrelated])), true);
