// Report each TODO in a document's prose.
import { text as readStdin } from 'node:stream/consumers';
import { LocatedText } from 'omnicaliber-javascript/worker';

const request = JSON.parse(await readStdin(process.stdin));
const text = request.prose.text;
const located = new LocatedText(text);
const findings = [];
let start = text.indexOf('TODO');
while (start >= 0) {
  const span = located.span(start, start + 'TODO'.length);
  findings.push({ span, message: 'Resolve the TODO.' });
  start = text.indexOf('TODO', start + 1);
}

const response = {
  protocol: 1,
  id: 'project',
  version: '1.0.0',
  result: { findings },
};
process.stdout.write(JSON.stringify(response));
