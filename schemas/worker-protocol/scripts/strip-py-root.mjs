// datamodel-codegen emits a root alias (`Model: TypeAlias = Any`) for a schema
// whose root is only a $defs bag. Keep TypeAlias when named record aliases use it.
// Usage: node strip-py-root.mjs <file>
import { readFileSync, writeFileSync } from "node:fs";

const file = process.argv[2];
let text = readFileSync(file, "utf8");
text = text.replace(/\n*(?:^|\n)Model: TypeAlias = Any\n/, "\n");
text = text.replace(/from typing import ([^\n]*)/, (line, names) => {
  const kept = names
    .split(",")
    .map((n) => n.trim())
    .filter((n) => n !== "TypeAlias" || /: TypeAlias =/.test(text));
  return `from typing import ${kept.join(", ")}`;
});
writeFileSync(file, text);
console.log(`stripped root alias -> ${file}`);
