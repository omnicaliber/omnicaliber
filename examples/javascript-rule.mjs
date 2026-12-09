// Plain JavaScript can also define rules over the same Rust-backed snapshot.
import { Document, lint } from '../javascript/src/index.ts';

const banHello = {
  *check(document) {
    for (const node of document.nodes) {
      if (node.kind === 'text' && node.text === 'hello') {
        yield {
          ruleId: 'ban-hello',
          message: 'Say hi',
          location: document.location(node.start, node.end),
        };
      }
    }
  },
};
console.log(lint(new Document('**hello**'), [banHello]));
