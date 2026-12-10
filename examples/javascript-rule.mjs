// Plain JavaScript can also define rules over the same Rust-backed snapshot.
import { Document, run } from '../javascript/src/index.ts';

const banHello = {
  *check(document) {
    for (const node of document.nodes) {
      if (node.kind === 'text' && node.text === 'hello') {
        yield {
          ruleId: 'project/ban-hello',
          message: 'Say hi',
          location: document.location(node.start, node.end),
        };
      }
    }
  },
};
const { report } = run(
  new Document('**hello**'),
  { 'project/ban-hello': banHello },
  { path: 'hello.md' },
);
console.log(report.gate, report.artifacts[0].findings);
