import { chromeModel, chromeTransport } from './chrome-decisions';
import init, { BrowserRun } from './engine';
import type { Config, FileResult, RunOptions, Unresolved } from './types';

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
    const causes = [...new Set(errors)];
    return {
      id: 0,
      result: {
        ...result,
        // The engine names the wire format's provider and not the cause. Keep
        // the rest, which says what wasn't checked. With several causes, the
        // page can't tell which applies, so it lists them separately.
        unresolved: result.unresolved.map((item: Unresolved) => ({
          ...item,
          message: item.message.replace('OpenRouter transport failure', () =>
            causes.length === 1 ? causes[0] : "Chrome's model request failed",
          ),
        })),
      },
      error: causes.join('\n') || undefined,
    };
  } finally {
    run.free();
  }
}
