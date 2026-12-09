import { createRequire } from 'node:module';

const native: {
  compareDecimal(left: string, right: string): -1 | 0 | 1;
  compareDates(left: string, right: string): -1 | 0 | 1;
} = createRequire(import.meta.url)('../native.node');

export const compareDecimal = native.compareDecimal;
export const compareDates = native.compareDates;
