import {
  BrowserRun as NativeRun,
  lint as nativeLint,
  lintAsync as nativeLintAsync,
} from '../generated/engine';
import type {
  Assumptions,
  Config,
  DecisionTransport,
  LintResult,
  RunOptions,
} from './types';

// Rust validates the inputs and serializes this contract; parity fixtures verify it.
export function lint(
  source: string,
  config: Config,
  options?: RunOptions,
): LintResult {
  return nativeLint(source, config, options) as LintResult;
}
// Also awaits linked-source rules that look up GitHub issues.
export async function lintAsync(
  source: string,
  config: Config,
  options?: RunOptions,
): Promise<LintResult> {
  return (await nativeLintAsync(source, config, options)) as LintResult;
}
export class BrowserRun {
  private native = new NativeRun();
  cancel() {
    this.native.cancel();
  }
  free() {
    this.native.free();
  }
  // Aborting resolves with partial findings and accounting; the run stays cancelled.
  async execute(
    source: string,
    config: Config,
    assumptions: Assumptions,
    isPlanning: boolean,
    transport: DecisionTransport,
    { signal, ...options }: RunOptions & { signal?: AbortSignal } = {},
  ): Promise<LintResult> {
    const abort = () => this.native.cancel();
    signal?.addEventListener('abort', abort, { once: true });
    if (signal?.aborted) {
      abort();
    }
    try {
      return await (this.native.execute(
        source,
        config,
        assumptions,
        isPlanning,
        transport,
        options,
      ) as Promise<LintResult>);
    } finally {
      signal?.removeEventListener('abort', abort);
    }
  }
}

export {
  lint_extracted as lintExtracted,
  listRules,
  setIssueTransport,
} from '../generated/engine';
export { default } from './initialize';
