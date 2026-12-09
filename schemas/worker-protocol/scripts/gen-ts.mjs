// Generate TypeScript bindings from the normalized schema.
//
// json-schema-to-typescript only emits types reachable from the root, so we
// wrap the $defs in a throwaway root that references every definition, compile,
// then drop the wrapper interface from the output.
//
// Usage: node scripts/gen-ts.mjs <normalized-schema> <output.ts>
import { readFileSync, writeFileSync } from "node:fs";
import { compile } from "json-schema-to-typescript";

const [, , input, output] = process.argv;
const schema = JSON.parse(readFileSync(input, "utf8"));

const ROOT = "WorkerProtocolRoot";
const wrapped = {
  ...schema,
  title: ROOT,
  type: "object",
  additionalProperties: false,
  properties: Object.fromEntries(
    Object.keys(schema.$defs).map((name) => [name, { $ref: `#/$defs/${name}` }]),
  ),
};

const banner =
  "Generated from schemas/worker-protocol/main.tsp via worker-protocol-v1.json. Do not edit by hand.";
let ts = await compile(wrapped, ROOT, {
  bannerComment: `/* eslint-disable */\n/** ${banner} */`,
  additionalProperties: false,
  style: { singleQuote: true },
});

// json-schema-to-typescript emits a declaration block per type, separated by
// blank lines. Split so we can drop the throwaway root and the numeric-suffix
// duplicates (e.g. `Snapshot1`) it mints for types reached via more than one
// path — both artifacts of the wrapper trick, not real protocol types.
const blocks = ts.split(/\n(?=\/\*\*|export (?:interface|type) )/);
const header = blocks.shift(); // eslint banner + file doc comment
const kept = [];
const dupes = [];
for (const block of blocks) {
  const name = block.match(/export (?:interface|type) (\w+)/)?.[1];
  if (!name || name === ROOT) continue;
  const base = name.match(/^(.*?)\d+$/)?.[1];
  if (base) dupes.push(base);
  kept.push(block);
}
// Collapse `Foo1` -> `Foo`, then drop the now-redundant duplicate declaration.
let body = kept.join("\n");
for (const base of new Set(dupes)) {
  body = body.replace(new RegExp(`\\b${base}\\d+\\b`, "g"), base);
}
const seen = new Set();
body = body
  .split(/\n(?=\/\*\*|export (?:interface|type) )/)
  .filter((block) => {
    const name = block.match(/export (?:interface|type) (\w+)/)?.[1];
    if (!name) return true;
    if (seen.has(name)) return false;
    seen.add(name);
    return true;
  })
  .join("\n");
writeFileSync(output, `${header.trimEnd()}\n\n${body.trimEnd()}\n`);
console.log(`generated TypeScript -> ${output}`);
