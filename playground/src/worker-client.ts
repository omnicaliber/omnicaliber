import type {
  RequestInput,
  RunRequest,
  WorkerRequest,
  WorkerResponse,
} from './types';
export class WorkerClient {
  private worker = new Worker(new URL('worker.ts', import.meta.url), {
    type: 'module',
  });
  private sequence = 0;
  private failure?: string;
  private pending = new Map<number, (response: WorkerResponse) => void>();
  constructor() {
    this.worker.addEventListener(
      'message',
      ({ data }: MessageEvent<WorkerResponse>) => {
        this.pending.get(data.id)?.(data);
        this.pending.delete(data.id);
      },
    );
    this.worker.addEventListener('error', () => {
      this.failure =
        'The Wasm Worker failed to load or execute. Reload the page to retry.';
      for (const [id, resolve] of this.pending) {
        resolve({ id, error: this.failure });
      }
      this.pending.clear();
    });
  }
  request(input: RequestInput): Promise<WorkerResponse> {
    const id = ++this.sequence;
    if (this.failure) {
      return Promise.resolve({ id, error: this.failure });
    }
    return new Promise((resolve) => {
      this.pending.set(id, resolve);
      this.worker.postMessage({ ...input, id } satisfies RunRequest);
    });
  }
  cancel() {
    this.worker.postMessage({ type: 'cancel' } satisfies WorkerRequest);
  }
  dispose() {
    this.cancel();
    this.worker.terminate();
    this.failure = 'The worker client was disposed.';
    for (const [id, resolve] of this.pending) {
      resolve({ id, error: this.failure });
    }
    this.pending.clear();
  }
}
