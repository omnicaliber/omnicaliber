import { readFileSync } from 'node:fs';
import Ajv from 'ajv/dist/2020.js';

const schema = new URL('../schemas/omnicaliber.schema.json', import.meta.url);
const ajv = new Ajv({ strict: false, validateFormats: false });
const validate = ajv.compile(JSON.parse(readFileSync(schema, 'utf8')));
const results = JSON.parse(readFileSync(0, 'utf8')).map((example) => {
  try {
    const config = JSON.parse(example);
    return validate(config) ? null : ajv.errorsText(validate.errors);
  } catch (error) {
    return error.message;
  }
});
process.stdout.write(JSON.stringify(results));
