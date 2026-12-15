import {
  type Document,
  type DocumentFinding,
  documentRule,
  Worker,
} from '../src/worker.ts';

function* check(document: Document): Generator<DocumentFinding> {
  const data = document.data;
  if (!(data && typeof data === 'object' && 'owner' in data)) {
    return;
  }

  yield document.keyFinding('/owner', 'Rename owner to team.');
  if (data.owner === '') {
    yield document.fieldFinding('/owner', 'Give the team name.');
  }
}

await new Worker('typescript-owner', '1.0.0', {
  check: documentRule({ options: (value) => value, check }),
}).serve();
