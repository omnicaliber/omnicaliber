// Generate standalone SDK limits from the normalized protocol schema.
import { readFileSync, writeFileSync } from 'node:fs';

const schema = JSON.parse(readFileSync('worker-protocol-v1.json', 'utf8'));
const maximum = schema.$defs.StructuredRecords.properties.records.maxItems;
if (!Number.isSafeInteger(maximum) || maximum < 1) {
  throw new Error('StructuredRecords.records requires a positive maxItems');
}
writeFileSync(
  '../../python/omnicaliber_worker/_limits.py',
  `"""Generated from worker-protocol-v1.json; do not edit."""\n\nMAX_RECORDS = ${maximum}\n`,
);
writeFileSync(
  'typescript/limits.ts',
  `// Generated from worker-protocol-v1.json; do not edit.\nexport const MAX_RECORDS = ${maximum};\n`,
);
