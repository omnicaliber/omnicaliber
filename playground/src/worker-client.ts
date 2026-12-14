import type {
  RequestInput,
  RunRequest,
  WorkerRequest,
  WorkerResponse,
} from './types';
export class WorkerClient {
  private worker?: Worker;
  private sequence = 0;
  private failure?: string;
  private pending = new Map<number, (response: WorkerResponse) => void>();
  constructor() {
    this.worker = this.start();
  }
  private start() {
    const worker = new Worker(new URL('worker.ts', import.meta.url), {
      type: 'module',
    });
    worker.addEventListener(
      'message',
      ({ data }: MessageEvent<WorkerResponse>) => {
        this.pending.get(data.id)?.(data);
        this.pending.delete(data.id);
      },
    );
    worker.addEventListener('error', () => {
      if (worker !== this.worker) {
        return;
      }
      // Wasm can't unwind a panic, so malformed input can stop the engine. The
      // next request starts another worker, so one file doesn't block the rest.
      worker.terminate();
      this.worker = undefined;
      this.settle(
        'The engine failed to load, or stopped on this input. Edit the input or reload the page to retry.',
      );
    });
    return worker;
  }
  private settle(error: string) {
    for (const [id, resolve] of this.pending) {
      resolve({ id, error });
    }
    this.pending.clear();
  }
  request(input: RequestInput): Promise<WorkerResponse> {
    const id = ++this.sequence;
    if (this.failure) {
      return Promise.resolve({ id, error: this.failure });
    }
    this.worker ??= this.start();
    const { worker } = this;
    return new Promise((resolve) => {
      this.pending.set(id, resolve);
      worker.postMessage({ ...input, id } satisfies RunRequest);
    });
  }
  cancel() {
    this.worker?.postMessage({ type: 'cancel' } satisfies WorkerRequest);
  }
  dispose() {
    this.cancel();
    this.worker?.terminate();
    this.failure = 'The worker client was disposed.';
    this.settle(this.failure);
  }
}
