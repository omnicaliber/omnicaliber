import type { Request, Response, Result } from './types';

export function execute(
  request: Request,
  signal: AbortSignal,
  progress: (message: string) => void,
): Promise<Result> {
  return new Promise((resolve, reject) => {
    const worker = new Worker(new URL('worker.ts', import.meta.url), {
      type: 'module',
    });
    const finish = () => {
      signal.removeEventListener('abort', abort);
      worker.terminate();
    };
    const abort = () => {
      finish();
      reject(new Error('Cancelled. Run again to retry.'));
    };
    signal.addEventListener('abort', abort, { once: true });
    if (signal.aborted) {
      abort();
      return;
    }
    worker.addEventListener('error', () => {
      finish();
      reject(
        new Error('The local worker failed. Reload the page and try again.'),
      );
    });
    worker.addEventListener('message', ({ data }: MessageEvent<Response>) => {
      if ('progress' in data) {
        progress(data.progress);
        return;
      }
      finish();
      if ('error' in data) {
        reject(new Error(data.error));
      } else {
        resolve(data.result);
      }
    });
    worker.postMessage({
      request,
      assetBase: new URL('runtime/', document.baseURI).href,
    });
  });
}
