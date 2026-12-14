// A local prose rule in plain JavaScript, using the worker SDK from this
// repository. Workers run as a bare `node`, which needs no installed package.
import { documentRule, Worker } from '../../javascript/src/worker.ts';

function* avoid(document, phrase) {
  let start = document.prose.indexOf(phrase);
  while (start >= 0) {
    const end = start + phrase.length;
    yield document.proseFinding(start, end, 'Avoid this phrase');
    start = document.prose.indexOf(phrase, end);
  }
}

await new Worker('js-phrases', '1.0.0', {
  avoid: documentRule({
    options({ phrase }) {
      if (typeof phrase !== 'string' || !phrase) {
        throw new Error('phrase must not be empty');
      }
      return phrase;
    },
    check: avoid,
  }),
}).serve();
