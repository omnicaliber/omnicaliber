import type { Span } from '../../schemas/worker-protocol/typescript/worker-protocol.ts';

/**
Index the exact string searched once for all matches.
*/
export class LocatedText {
  readonly #length: number;
  /**
  Absent for ASCII text, whose indexes are byte offsets already.
  */
  readonly #offsets: (number | undefined)[] | undefined;

  constructor(text: string) {
    this.#length = text.length;
    if (/^\p{ASCII}*$/u.test(text)) {
      return;
    }
    const offsets: (number | undefined)[] = [0];
    let bytes = 0;
    for (const character of text) {
      const point = character.codePointAt(0);
      if (point === undefined) {
        throw new RangeError('Expected a Unicode code point');
      }
      if (point >= 0xd8_00 && point <= 0xdf_ff) {
        throw new RangeError('Decoded text contains an unpaired surrogate');
      }
      if (character.length === 2) {
        offsets.push(undefined);
      }
      bytes += utf8Length(point);
      offsets.push(bytes);
    }
    this.#offsets = offsets;
  }

  /**
  Return the UTF-16 index at a UTF-8 byte boundary.
  */
  stringIndex(offset: number): number {
    if (!Number.isSafeInteger(offset) || offset < 0) {
      throw new RangeError('Invalid UTF-8 byte offset');
    }
    if (this.#offsets) {
      let low = 0;
      let high = this.#length;
      while (low < high) {
        const mid = Math.floor((low + high) / 2);
        // Inside a surrogate pair, compare with the preceding boundary.
        const bytes = this.#offsets[mid] ?? this.#offsets[mid - 1];
        if (bytes !== undefined && bytes < offset) {
          low = mid + 1;
        } else {
          high = mid;
        }
      }
      if (this.#offsets[low] === offset) {
        return low;
      }
    } else if (offset <= this.#length) {
      return offset;
    }
    throw new RangeError('Invalid UTF-8 byte offset');
  }

  /**
  Convert a nonempty UTF-16 range, rejecting split surrogate pairs.
  */
  span(start: number, end: number): Span {
    if (start === end) {
      throw new RangeError('Expected a nonempty range within decoded text');
    }
    return this.byteSpan(start, end);
  }

  /**
  Return UTF-8 byte offsets for the UTF-16 range [start, end).
  Empty matches are valid, including at the end of the string.
  Invalid indexes and boundaries inside surrogate pairs throw RangeError.
  */
  byteSpan(start: number, end: number): Span {
    if (
      !Number.isSafeInteger(start) ||
      !Number.isSafeInteger(end) ||
      start < 0 ||
      start > end ||
      end > this.#length
    ) {
      throw new RangeError(
        'Expected integer indexes with 0 <= start <= end <= text length',
      );
    }
    if (!this.#offsets) {
      return { start, end };
    }
    const byteStart = this.#offsets[start];
    const byteEnd = this.#offsets[end];
    if (byteStart === undefined || byteEnd === undefined) {
      throw new RangeError('Range splits a surrogate pair');
    }
    return { start: byteStart, end: byteEnd };
  }
}

function utf8Length(point: number): number {
  if (point < 0x80) {
    return 1;
  }
  if (point < 0x8_00) {
    return 2;
  }
  return point < 0x1_00_00 ? 3 : 4;
}
