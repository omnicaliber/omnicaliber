// A local prose rule in plain JavaScript; wire offsets are UTF-8 bytes.
// Workers run as a bare `node`, so this reads JSON from stdin and writes the
// response to stdout without importing a package.
import process from 'node:process';
import { LocatedText } from '../../javascript/src/located-text.ts';

function check(request) {
  const text = request.prose.text;
  const located = new LocatedText(text);
  const phrase = request.options.phrase;
  if (!phrase) {
    throw new Error('phrase must not be empty');
  }
  const findings = [];
  let offset = 0;
  for (;;) {
    const start = text.indexOf(phrase, offset);
    if (start < 0) {
      break;
    }
    const end = start + phrase.length;
    offset = end;
    findings.push({
      span: located.span(start, end),
      message: 'Avoid this phrase',
    });
  }
  return { findings };
}

let input = '';
process.stdin.setEncoding('utf-8');
process.stdin.on('data', (chunk) => {
  input += chunk;
});
process.stdin.on('end', () => {
  const request = JSON.parse(input);
  if (request.protocol !== 1 || request.operation !== 'check') {
    throw new Error('expected protocol-1 check request');
  }
  const response = {
    protocol: 1,
    id: 'js-phrases',
    version: '1.0.0',
    result: check(request),
  };
  process.stdout.write(JSON.stringify(response));
});
