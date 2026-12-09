import {
  lint_extracted,
  lint_records,
  validateRuleOptions,
} from '../generated/engine';
import init, { BrowserRun, lint, listRules } from './engine';
import type { DecisionTransport, WorkerRequest, WorkerResponse } from './types';

function startWorker() {
  const ready = init();
  let active: AbortController | undefined;
  let epoch = 0;
  globalThis.addEventListener(
    'message',
    async ({ data }: MessageEvent<WorkerRequest>) => {
      if (data.type === 'cancel') {
        epoch++;
        active?.abort();
        return;
      }
      const { id } = data;
      const started = epoch;
      try {
        await ready;
        if (data.type === 'catalog') {
          globalThis.postMessage({
            id,
            catalog: listRules(),
          } satisfies WorkerResponse);
          return;
        }
        if (data.type === 'validate') {
          const validation: Record<string, string> = {};
          for (const [rule, options] of Object.entries(data.options)) {
            try {
              validateRuleOptions(rule, options);
            } catch (error) {
              validation[rule] = String(error);
            }
          }
          globalThis.postMessage({ id, validation } satisfies WorkerResponse);
          return;
        }
        const { source, config } = data;
        if (['local', 'extracted', 'records'].includes(data.type)) {
          let result: import('./types').LintResult;
          if (data.type === 'extracted') {
            result = lint_extracted(
              source,
              JSON.stringify(config),
              data.options,
            );
          } else if (data.type === 'records') {
            result = await lint_records(
              source,
              data.format ?? 'jsonl',
              JSON.stringify(config),
              data.options,
            );
          } else {
            result = lint(source, config, data.options);
          }
          globalThis.postMessage({ id, result } satisfies WorkerResponse);
          return;
        }
        if (data.type !== 'remote' && data.type !== 'plan') {
          return;
        }
        if (started !== epoch) {
          throw 'Decision run cancelled.';
        }
        if (active && data.type === 'remote') {
          throw new Error('A decision run is already active.');
        }
        const run = new BrowserRun();
        const controller = new AbortController();
        if (data.type === 'remote') {
          active = controller;
        }
        let key = data.key;
        data.key = '';
        try {
          const request: DecisionTransport = (body) => {
            if (!key) {
              throw new Error('No key');
            }
            const attempt = new AbortController();
            const abort = () => attempt.abort();
            controller.signal.addEventListener('abort', abort, { once: true });
            if (controller.signal.aborted) {
              abort();
            }
            const response = (async () => {
              const headers = await fetch(
                'https://openrouter.ai/api/alpha/decisions',
                {
                  method: 'POST',
                  redirect: 'error',
                  credentials: 'omit',
                  headers: {
                    'Content-Type': 'application/json',
                    Authorization: `Bearer ${key}`,
                  },
                  body: JSON.stringify(body),
                  signal: attempt.signal,
                },
              );
              return {
                head: {
                  status: headers.status,
                  retry_after: headers.headers.get('Retry-After'),
                },
                // Rust publishes retry cooldowns before requesting the body.
                body: () => headers.text(),
              };
            })();
            return {
              response,
              cancel: () => {
                controller.signal.removeEventListener('abort', abort);
                abort();
              },
            };
          };
          const result = await run.execute(
            source,
            config,
            data.assumptions,
            data.type === 'plan',
            request,
            { ...data.options, signal: controller.signal },
          );
          globalThis.postMessage({ id, result } satisfies WorkerResponse);
        } finally {
          key = '';
          controller.abort();
          run.free();
          if (active === controller) {
            active = undefined;
          }
        }
      } catch (error) {
        // Rust errors contain no credentials. JavaScript exceptions stay generic.
        globalThis.postMessage({
          id,
          error:
            typeof error === 'string'
              ? error
              : 'The engine could not complete this request.',
        } satisfies WorkerResponse);
      }
    },
  );
}
startWorker();
