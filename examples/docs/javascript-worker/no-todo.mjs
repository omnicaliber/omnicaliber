// Report each TODO in a document's prose.
import { documentRule, Worker } from 'omnicaliber-javascript/worker';

function* noTodo(document) {
  let start = document.prose.indexOf('TODO');
  while (start >= 0) {
    const end = start + 'TODO'.length;
    yield document.proseFinding(start, end, 'Resolve the TODO.');
    start = document.prose.indexOf('TODO', end);
  }
}

const rule = documentRule({ options: (value) => value, check: noTodo });
await new Worker('project', '1.0.0', { 'no-todo': rule }).serve();
