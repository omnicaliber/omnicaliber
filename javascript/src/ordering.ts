import { createRequire } from 'node:module';

const native: { evaluateOrdering(input: string): string } = createRequire(
  import.meta.url,
)('../native.node');

export type OrderingMetric =
  | { milliseconds: number }
  | { bytes: number }
  | { frames: number };

export interface OrderingEvent {
  proposition: string;
  subject?: string;
  at?: OrderingMetric;
}

export interface OrderingCheck {
  scope: 'global' | { before: string } | { after: string };
  pattern:
    | { kind: 'absence' | 'existence'; proposition: string }
    | { kind: 'bounded_existence'; proposition: string; at_most: number }
    | {
        kind: 'within_window';
        proposition: string;
        // eslint-disable-next-line unicorn/prefer-global-this -- Rust pattern field name
        window: OrderingMetric;
        at_most: number;
      }
    | {
        kind: 'precedence';
        cause: string;
        effect: string;
        within?: OrderingMetric;
      }
    | {
        kind: 'response';
        stimulus: string;
        response: string;
        within?: OrderingMetric;
      };
}

export interface OrderingReport {
  violations: (number | null)[];
  inconclusive: (number | null)[];
}

// Each report lists event indices or null for a missing occurrence.
export function evaluateOrdering(batch: {
  events: readonly OrderingEvent[];
  complete: boolean;
  checks: readonly OrderingCheck[];
}): OrderingReport[] {
  const input = JSON.stringify(batch, (_, value: unknown) => {
    if (typeof value === 'number' && !Number.isSafeInteger(value)) {
      throw new RangeError(
        'Ordering counts and coordinates must be safe integers',
      );
    }
    return value;
  });
  return JSON.parse(native.evaluateOrdering(input)) as OrderingReport[];
}
