import type { Document, Location } from './document.ts';
import { FrequencyPolicy } from './prose.ts';

export interface Frequency {
  readonly count: number;
  readonly words: number;
  readonly per1000Words: number;
  readonly maxPer1000Words: number;
  readonly locations: readonly Location[];
}

export interface Finding {
  readonly ruleId: string;
  readonly message: string;
  readonly location: Location;
  readonly frequency?: Frequency;
  readonly severity?: 'info' | 'warning' | 'error';
  readonly confidence?: number;
  readonly findingCode?: string;
}

export interface Rule {
  check(document: Document): Iterable<Finding>;
}

const builtinRules = new WeakMap<object, { id: string; options: object }>();

export function builtinRuleId(rule: object): string | undefined {
  return builtinRules.get(rule)?.id;
}

export function builtinRuleOptions(rule: object): object | undefined {
  return builtinRules.get(rule)?.options;
}

/**
Select Rust's prose em-dash ban, except numeric ranges, for `run`.
*/
export class NoEmDash {
  constructor() {
    if (new.target === NoEmDash) {
      builtinRules.set(this, { id: 'omnicaliber/no-em-dash', options: {} });
    }
    Object.freeze(this);
  }
}

/**
Select Rust's per-1,000-word em-dash frequency limit for `run`.
*/
export class EmDashFrequency {
  readonly maxPer1000Words: number;

  constructor(maxPer1000Words: number) {
    new FrequencyPolicy(maxPer1000Words);
    this.maxPer1000Words = maxPer1000Words;
    if (new.target === EmDashFrequency) {
      builtinRules.set(this, {
        id: 'omnicaliber/em-dash-frequency',
        options: { max_per_1000_words: maxPer1000Words },
      });
    }
    Object.freeze(this);
  }
}

export type BuiltinRule = NoEmDash | EmDashFrequency;
