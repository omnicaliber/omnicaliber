import { readFileSync } from 'node:fs';
import { Document, EmDashFrequency, lint, NoEmDash } from './index.ts';

function expandTabs(text: string): string {
  let column = 0;
  return [...text]
    .map((char) => {
      if (char === '\t') {
        const spaces = 4 - (column % 4);
        column += spaces;
        return ' '.repeat(spaces);
      }
      column++;
      return char;
    })
    .join('');
}

const [path, option, value, ...extra] = process.argv.slice(2);
const isFrequencyMode =
  option === '--max-em-dashes-per-1000-words' &&
  value !== undefined &&
  value.trim() !== '';
if (!path || extra.length > 0 || (option !== undefined && !isFrequencyMode)) {
  console.error(
    'Usage: node src/cli.ts FILE.md [--max-em-dashes-per-1000-words LIMIT] (or bun)',
  );
  process.exitCode = 2;
} else {
  try {
    const rule = isFrequencyMode
      ? new EmDashFrequency(Number(value))
      : new NoEmDash();
    // Fatal decoding preserves the original source contract, including CRLF.
    const source = new TextDecoder('utf-8', {
      fatal: true,
      ignoreBOM: true,
    }).decode(readFileSync(path));
    const findings = lint(new Document(source), [rule]);
    for (const finding of findings) {
      const loc = finding.location;
      console.log(
        `${path}:${loc.line}:${loc.column}: ${finding.ruleId}: ${finding.message}`,
      );
      const locations = finding.frequency?.locations ?? [finding.location];
      for (const loc of locations) {
        if (finding.frequency) {
          console.log(`  ${path}:${loc.line}:${loc.column}`);
        }
        console.log(`  ${expandTabs(loc.context)}`);
        console.log(
          `  ${' '.repeat([...expandTabs(loc.prefix)].length)}${'^'.repeat([...loc.sourceText].length)}`,
        );
        console.log(
          `  UTF-8 bytes [${loc.start}, ${loc.end}): ${JSON.stringify(loc.sourceText)}`,
        );
      }
    }
    process.exitCode = findings.length > 0 ? 1 : 0;
  } catch (error) {
    console.error(`${path}: ${error instanceof Error ? error.message : error}`);
    process.exitCode = 2;
  }
}
