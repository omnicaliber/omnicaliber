import { createRequire } from 'node:module';
import type { Location, Node } from './document.ts';

export interface NativeRuleFinding {
  ruleId: string;
  message: string;
  start: number;
  end: number;
  frequency?: {
    words: number;
    rate: number;
    maximum: number;
    spans: [number, number][];
  } | null;
}

export interface NativeSnapshot {
  readonly nodes: Node[];
  readonly text: string;
  readonly words: number;
  emDashFindings(maximum?: number): NativeRuleFinding[];
  sourceText(start: number, end: number): string;
  location(start: number, end: number): Omit<Location, 'start' | 'end'>;
  findLiteral(pattern: string): [number, number][];
  textRange(start: number, end: number): [number, number];
  spans(start: number, end: number): [number, number][];
  evaluate(
    ranges: readonly (readonly [number, number])[],
    per: number,
    maximum: number,
  ): {
    words: number;
    rate: number;
    exceeded: boolean;
    ranges: [number, number][];
  };
}

const native: {
  Snapshot: new (source: string) => NativeSnapshot;
  validateFrequency(per: number, maximum: number): void;
} = createRequire(import.meta.url)('../native.node');
export const NativeSnapshot = native.Snapshot;

export function checked<T>(action: () => T): T {
  try {
    return action();
  } catch (error) {
    throw new RangeError(
      error instanceof Error ? error.message : String(error),
    );
  }
}

export class FrequencyPolicy {
  readonly maximum: number;
  readonly per: number;

  constructor(maximum: number, per = 1000) {
    if (typeof maximum !== 'number' || typeof per !== 'number') {
      throw new RangeError('frequency values must be numbers');
    }
    checked(() => native.validateFrequency(per, maximum));
    this.maximum = maximum;
    this.per = per;
    Object.freeze(this);
  }
}

export interface Occurrence {
  /**
  UTF-8 source fragments; intervening markup is excluded.
  */
  readonly spans: readonly (readonly [number, number])[];
}

export interface FrequencyResult {
  readonly occurrences: readonly Occurrence[];
  readonly count: number;
  readonly words: number;
  readonly rate: number;
  readonly policy: FrequencyPolicy;
  readonly exceeded: boolean;
}

export class ProseView {
  readonly #native: NativeSnapshot;
  readonly #ranges = new WeakMap<Occurrence, readonly [number, number]>();

  readonly text: string;
  readonly words: number;

  constructor(snapshot: NativeSnapshot) {
    this.#native = snapshot;
    this.text = snapshot.text;
    this.words = snapshot.words;
    Object.freeze(this);
  }

  #occurrence(range: readonly [number, number]): Occurrence {
    const spans = checked(() => this.#native.spans(...range));
    const occurrence = Object.freeze({
      spans: Object.freeze(spans.map((span) => Object.freeze(span))),
    });
    this.#ranges.set(occurrence, range);
    return occurrence;
  }

  find(literal: string): readonly Occurrence[] {
    if (!literal.isWellFormed()) {
      throw new RangeError('pattern contains unpaired UTF-16 surrogates');
    }
    return Object.freeze(
      checked(() => this.#native.findLiteral(literal)).map((range) =>
        this.#occurrence(range),
      ),
    );
  }

  /**
  Map JavaScript UTF-16 indexes in text to original source fragments.
  */
  occurrence(start: number, end: number): Occurrence {
    for (const index of [start, end]) {
      if (
        !Number.isSafeInteger(index) ||
        index < 0 ||
        index > this.text.length
      ) {
        throw new RangeError('invalid text index');
      }
    }
    return this.#occurrence(checked(() => this.#native.textRange(start, end)));
  }

  frequency(
    occurrences: Iterable<Occurrence>,
    policy: FrequencyPolicy,
  ): FrequencyResult {
    const ranges = [...occurrences].map((occurrence) => {
      const range = this.#ranges.get(occurrence);
      if (!range) {
        throw new RangeError('occurrence belongs to another prose view');
      }
      return range;
    });
    const result = checked(() =>
      this.#native.evaluate(ranges, policy.per, policy.maximum),
    );
    return Object.freeze({
      words: result.words,
      rate: result.rate,
      exceeded: result.exceeded,
      count: result.ranges.length,
      policy,
      occurrences: Object.freeze(
        result.ranges.map((range) => this.#occurrence(range)),
      ),
    });
  }
}
