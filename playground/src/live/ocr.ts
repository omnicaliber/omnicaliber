import type { Page } from 'tesseract.js';

export interface Recognizer {
  recognize: (image: Blob) => Promise<Page>;
  close: () => void;
}

// One worker reads every image of a run; loading the language data dominates
// the cost of a page. The caller closes it.
export async function openRecognizer(
  signal: AbortSignal,
  progress: (message: string) => void,
): Promise<Recognizer> {
  signal.throwIfAborted();
  const base = new URL('runtime/', document.baseURI).href;
  // Own the pinned Tesseract worker before initialization; createWorker hides
  // this handle until loading finishes and can leave language failures pending.
  const worker = new Worker(`${base}tesseract-worker.js`);
  let pending:
    | { resolve: (value: unknown) => void; reject: (error: Error) => void }
    | undefined;
  let jobId = 0;
  const fail = (error: Error) => {
    worker.terminate();
    pending?.reject(error);
    pending = undefined;
  };
  const abort = () => fail(new Error('Cancelled. Run again to retry.'));
  signal.addEventListener('abort', abort, { once: true });
  worker.addEventListener('error', () =>
    fail(new Error('The OCR worker failed. Run again to retry.')),
  );
  worker.addEventListener('messageerror', () =>
    fail(new Error('The OCR worker returned unreadable data.')),
  );
  worker.addEventListener('message', ({ data: message }) => {
    if (message.jobId !== String(jobId)) {
      return;
    }
    switch (message.status) {
      case 'progress': {
        progress(
          `${message.data.status}: ${Math.round(message.data.progress * 100)}%`,
        );
        break;
      }
      case 'reject': {
        fail(new Error(`OCR failed: ${String(message.data)}`));
        break;
      }
      case 'resolve': {
        pending?.resolve(message.data);
        pending = undefined;
        break;
      }
    }
  });
  const job = (action: string, payload: unknown): Promise<unknown> => {
    signal.throwIfAborted();
    return new Promise((resolve, reject) => {
      pending = { resolve, reject };
      worker.postMessage({
        workerId: 'ocr',
        jobId: String(++jobId),
        action,
        payload,
      });
    });
  };
  const close = () => {
    signal.removeEventListener('abort', abort);
    worker.terminate();
  };
  try {
    await job('load', { options: { lstmOnly: true, corePath: base } });
    await job('loadLanguage', {
      langs: 'eng',
      options: { langPath: base, gzip: true, lstmOnly: true },
    });
    await job('initialize', { langs: 'eng', oem: 1, config: {} });
  } catch (error) {
    close();
    throw error;
  }
  return {
    recognize: async (image) =>
      (await job('recognize', {
        image: new Uint8Array(await image.arrayBuffer()),
        options: {},
        output: { blocks: true, text: true },
      })) as Page,
    close,
  };
}
