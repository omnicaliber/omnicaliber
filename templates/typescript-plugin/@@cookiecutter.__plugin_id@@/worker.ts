import { type Document, documentRule, Worker } from 'omnicaliber-javascript/worker';

function* noTodo(document: Document) {
  for (const match of document.prose.matchAll(/TODO/g)) {
    const start = match.index;
    yield document.proseFinding(start, start + match[0].length, 'Resolve the TODO.');
  }
}

const rule = documentRule({ options: (value) => value, check: noTodo });
await new Worker('@@cookiecutter.__plugin_id@@', '1.0.0', { 'no-todo': rule }).serve();
