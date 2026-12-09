import type { Page } from 'tesseract.js';

export async function recognizeImage(
  file: File,
  signal: AbortSignal,
  progress: (message: string) => void,
): Promise<Page> {
  const image = new Uint8Array(await file.arrayBuffer());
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
  try {
    await job('load', { options: { lstmOnly: true, corePath: base } });
    await job('loadLanguage', {
      langs: 'eng',
      options: { langPath: base, gzip: true, lstmOnly: true },
    });
    await job('initialize', { langs: 'eng', oem: 1, config: {} });
    return (await job('recognize', {
      image,
      options: {},
      output: { blocks: true, text: true },
    })) as Page;
  } finally {
    signal.removeEventListener('abort', abort);
    worker.terminate();
  }
}
