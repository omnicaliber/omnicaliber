import { chromeModel, chromeTransport } from './chrome-decisions';
import init, { BrowserRun } from './engine';
import type { Config, FileResult, RunOptions } from './types';

export async function runChrome(
  source: string,
  config: Config,
  options: RunOptions,
  signal: AbortSignal,
): Promise<FileResult> {
  await init();
  signal.throwIfAborted();
  const errors: string[] = [];
  const run = new BrowserRun();
  try {
    const result = await run.execute(
      source,
      {
        ...config,
        decisions: { ...config.decisions, model: chromeModel, max_retries: 0 },
      },
      {
        source: 'Chrome Decisions API runs on device without API charges.',
        budget_usd: 0,
        models: {
          [chromeModel]: {
            per_request: 0,
            input_per_million: 0,
            output_per_million: 0,
            bytes_per_token: 4,
            output_tokens: 0,
          },
        },
      },
      false,
      chromeTransport(signal, (error) => {
        errors.push(error);
      }),
      { ...options, signal },
    );
    return {
      id: 0,
      result,
      error: [...new Set(errors)].join('\n') || undefined,
    };
  } finally {
    run.free();
  }
}
