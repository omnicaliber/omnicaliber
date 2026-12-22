// Normalize the @typespec/json-schema bundle into a single-file draft-2020-12
// schema with internal $defs refs, then close the response payload models so
// generated Rust matches the host's deny_unknown_fields contract.
//
// Usage: node scripts/normalize.mjs <emitted-bundle> <output>
import { readFileSync, writeFileSync } from "node:fs";

const [, , input, output] = process.argv;
const src = JSON.parse(readFileSync(input, "utf8"));

// Response payloads the host deserializes strictly. Request/response envelopes
// use allOf (`extends`) composition, where additionalProperties:false would
// wrongly reject a subtype's own properties, so they stay open.
const CLOSED = new Set([
  "InputIdentity",
  "InputReference",
  "InputFinding",
  "InputsChecked",
  "InputsPlanned",
  "PlannedInput",
  "HeadingFact",
  "HeadingFacts",
  "EmailAddressFact",
  "EmailAddresses",
  "StringValue",
  "DecimalValue",
  "BooleanValue",
  "NullValue",
  "MissingValue",
  "FieldLocation",
  "ScalarField",
  "StructuredFields",
  "StructuredRecords",
  "ProjectedRecord",
  "ReferenceMatch",
  "ReferenceTarget",
  "FileReferences",
  "ResolvedReference",
  "DirectoryReference",
  "MissingReference",
  "AmbiguousReference",
  "UnavailableReference",
  "Span",
  "Snapshot",
  "Prose",
  "FrontMatter",
  "ParsedData",
  "DataLocation",
  "ProseLocation",
  "SourceLocation",
  "DeclarationLocation",
  "FileLocation",
  "Finding",
  "Checked",
  "Fact",
  "Collected",
  "FactReference",
  "FileReference",
  "SetFinding",
  "Compared",
  "MappedText",
  "Adapted",
  "Enumerated",
  "ListedResource",
  "Fetched",
  "FetchedArtifact",
  "ReportResult",
]);

const defs = {};
const strip = (def) => {
  delete def.$schema;
  delete def.$id;
  return def;
};

// Phase 1: hoist every def into one top-level map, including helper defs the
// emitter nests under their user (e.g. Record<unknown>). This fully completes
// before any rewriting, so a hoisted def still gets its own refs rewritten in
// phase 2 regardless of discovery order.
const hoistNested = (node) => {
  if (Array.isArray(node)) return node.forEach(hoistNested);
  if (!node || typeof node !== "object") return;
  if (node.$defs) {
    for (const [name, def] of Object.entries(node.$defs)) {
      defs[name] = strip(def);
      hoistNested(def);
    }
    delete node.$defs;
  }
  for (const value of Object.values(node)) hoistNested(value);
};
for (const [name, def] of Object.entries(src.$defs ?? {})) defs[name] = strip(def);
for (const def of Object.values({ ...defs })) hoistNested(def);

// Phase 2: rewrite file-relative refs into internal $defs refs and narrow
// integer-valued consts; runs over the complete def map.
const rewrite = (node) => {
  if (Array.isArray(node)) return node.forEach(rewrite);
  if (!node || typeof node !== "object") return;
  if (typeof node.$ref === "string" && node.$ref.endsWith(".json")) {
    node.$ref = `#/$defs/${node.$ref.replace(/\.json$/, "")}`;
  }
  // Plain record maps have no composed properties. Normalize their value schema
  // for generators that do not implement unevaluatedProperties.
  if (node.type === "object" && node.unevaluatedProperties &&
      Object.keys(node.properties ?? {}).length === 0 && !node.allOf) {
    node.additionalProperties = node.unevaluatedProperties;
    delete node.unevaluatedProperties;
  }
  // TypeSpec emits numeric literals (e.g. `protocol: 2`) as number/const, which
  // typify maps to f64. An integer-valued const is conceptually an integer, so
  // narrow it to keep the generated Rust honest.
  if (node.type === "number" && Number.isInteger(node.const)) {
    node.type = "integer";
  }
  for (const value of Object.values(node)) rewrite(value);
};
for (const def of Object.values(defs)) rewrite(def);

for (const name of CLOSED) {
  if (defs[name]) defs[name].additionalProperties = false;
}

// typify reads a string const as any string. Finding locations and references differ
// only by `kind`, so spell it as a one-value enum, which the generated type enforces.
for (const { $ref } of [
  ...defs.ReferenceMatch.properties.resolution.anyOf,
  ...defs.Finding.properties.location.anyOf,
  ...defs.Fact.properties.location.anyOf,
  ...defs.SetFinding.properties.primary.anyOf,
]) {
  const { kind } = defs[$ref.replace("#/$defs/", "")].properties;
  if (kind.enum) continue;
  kind.enum = [kind.const];
  delete kind.const;
}

const normalized = {
  $schema: "https://json-schema.org/draft/2020-12/schema",
  $id: src.$id ?? "worker-protocol-v2.json",
  $defs: defs,
};
writeFileSync(output, `${JSON.stringify(normalized, null, 2)}\n`);
console.log(`normalized ${Object.keys(defs).length} definitions -> ${output}`);
