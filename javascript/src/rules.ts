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
  readonly checkId?: string;
}

export interface Rule {
  check(document: Document): Iterable<Finding>;
}

function* emDashFindings(
  document: Document,
  maximum?: number,
): Iterable<Finding> {
  for (const finding of document.emDashFindings(maximum)) {
    const stats = finding.frequency;
    const locations = stats?.spans.map((span) => document.location(...span));
    yield {
      ruleId: finding.ruleId,
      message: finding.message,
      location: document.location(finding.start, finding.end),
      ...(stats &&
        locations && {
          frequency: Object.freeze({
            count: locations.length,
            words: stats.words,
            per1000Words: stats.rate,
            maxPer1000Words: stats.maximum,
            locations: Object.freeze(locations),
          }),
        }),
    };
  }
}

export function* emDashLocations(document: Document): Iterable<Location> {
  for (const finding of emDashFindings(document)) {
    yield finding.location;
  }
}

const builtinRules = new WeakMap<Rule, { id: string; options: object }>();

export function builtinRuleId(rule: Rule): string | undefined {
  return builtinRules.get(rule)?.id;
}

export function builtinRuleOptions(rule: Rule): object | undefined {
  return builtinRules.get(rule)?.options;
}

export class NoEmDash implements Rule {
  constructor() {
    if (new.target === NoEmDash) {
      builtinRules.set(this, { id: 'omnicaliber/no-em-dash', options: {} });
    }
    Object.freeze(this);
  }

  *check(document: Document): Iterable<Finding> {
    yield* emDashFindings(document);
  }
}

export class EmDashFrequency implements Rule {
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

  *check(document: Document): Iterable<Finding> {
    yield* emDashFindings(document, this.maxPer1000Words);
  }
}

export function lint(document: Document, rules: Iterable<Rule>): Finding[] {
  return [...rules]
    .flatMap((rule) => [...rule.check(document)])
    .toSorted(
      (a, b) =>
        a.location.start - b.location.start || a.ruleId.localeCompare(b.ruleId),
    );
}
