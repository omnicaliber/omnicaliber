import init, { lint } from '../generated/engine';
import bytes from '../generated/engine_bg.wasm';

export interface Finding {
  producer: { runner: 'browser' };
  rule_id: string;
  message: string;
  severity: 'error' | 'warning' | 'info';
  line: number;
  utf16: { start: number; end: number };
}
export interface Result {
  findings: Finding[];
  errors: string[];
  coverage: { status: string }[];
}

export async function initialize(): Promise<void> {
  // Chromium limits synchronous Wasm initialization to modules smaller than 8 MB.
  await init({ module_or_path: bytes });
}

export function check(source: string): Result {
  return lint(
    source,
    {
      rules: {
        'omnicaliber/no-em-dash': {},
        'omnicaliber/repeated-sentence': {},
        'omnicaliber/prose-placeholder': {},
        // The plugin has no settings, so nobody could turn these defaults off.
        'omnicaliber/front-matter-truncated-value': { enabled: false },
        'omnicaliber/suppression-reason': { enabled: false },
        'omnicaliber/unused-suppression': { enabled: false },
      },
    },
    undefined,
  ) as Result;
}
