import type { ScalarField } from '../../../schemas/worker-protocol/typescript/worker-protocol.ts';

export const RECORD_CAPABILITY = 'omnicaliber/structured-records@1';

export const SCALAR_CAPABILITY = 'omnicaliber/structured-fields@1';

export class Scalars {
  readonly fields: Readonly<Record<string, string>>;
  readonly source: string;
  readonly records: string | undefined;

  constructor(
    fields: Record<string, string>,
    source = 'primary',
    records?: string,
  ) {
    this.fields = Object.freeze({ ...fields });
    this.source = source;
    this.records = records;
    Object.freeze(this);
  }
  get capability() {
    return this.records === undefined ? SCALAR_CAPABILITY : RECORD_CAPABILITY;
  }
}

export class Evidence {
  readonly input: string;
  readonly identity: string;
  readonly alias: string;

  constructor(input: string, identity: string, alias: string) {
    this.input = input;
    this.identity = identity;
    this.alias = alias;
  }
}

/**
A validated calendar date whose lexical ordering is chronological.
*/
export type CalendarDate = string & { readonly calendarDate: unique symbol };

export class Field extends Evidence {
  readonly kind: ScalarField['value']['kind'];
  readonly value: string | boolean | undefined;
  readonly hasLocation: boolean;

  constructor(input: string, identity: string, field: ScalarField) {
    super(input, identity, field.id);
    this.kind = field.value.kind;
    this.value = 'value' in field.value ? field.value.value : undefined;
    this.hasLocation = field.location !== undefined;
    Object.freeze(this);
  }

  text(): string {
    if (this.kind !== 'string' || typeof this.value !== 'string') {
      throw new TypeError(
        `${this.input}/${this.alias}: expected string, got ${this.kind}`,
      );
    }
    return this.value;
  }

  boolean(): boolean {
    if (this.kind !== 'boolean' || typeof this.value !== 'boolean') {
      throw new TypeError(
        `${this.input}/${this.alias}: expected boolean, got ${this.kind}`,
      );
    }
    return this.value;
  }

  /**
  Exact decimal spelling, suitable for the caller's decimal library.
  */
  decimal(): string {
    if (
      this.kind !== 'decimal' ||
      typeof this.value !== 'string' ||
      !/^-?(?:0|[1-9]\d*)(?:\.\d+)?(?:[eE][+-]?\d+)?$/.test(this.value)
    ) {
      throw new TypeError(
        `${this.input}/${this.alias}: expected finite decimal, got ${this.kind}`,
      );
    }
    return this.value;
  }

  date(): CalendarDate {
    const text = this.text();
    const [year, month, day] = text.split('-').map(Number);
    const isLeap = year % 4 === 0 && (year % 100 !== 0 || year % 400 === 0);
    const days = [31, isLeap ? 29 : 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    if (
      !/^\d{4}-\d{2}-\d{2}$/.test(text) ||
      year < 1 ||
      month < 1 ||
      month > 12 ||
      day < 1 ||
      day > days[month - 1]
    ) {
      throw new RangeError(
        `${this.input}/${this.alias}: expected a valid YYYY-MM-DD date in years 0001..9999`,
      );
    }
    return text as CalendarDate;
  }
}
