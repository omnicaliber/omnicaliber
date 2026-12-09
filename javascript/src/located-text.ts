import type { Span } from '../../schemas/worker-protocol/typescript/worker-protocol.ts';

/**
Native string ranges in decoded prose; source mapping stays in the host.
*/
export class LocatedText {
  private readonly offsets: (number | undefined)[];

  constructor(text: string) {
    const offsets: (number | undefined)[] = [0];
    let bytes = 0;
    const encoder = new TextEncoder();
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
      bytes += encoder.encode(character).length;
      offsets.push(bytes);
    }
    this.offsets = offsets;
  }

  /**
  Convert a nonempty UTF-16 range, rejecting split surrogate pairs.
  */
  span(start: number, end: number): Span {
    if (
      !Number.isSafeInteger(start) ||
      !Number.isSafeInteger(end) ||
      start < 0 ||
      start >= end ||
      end >= this.offsets.length
    ) {
      throw new RangeError('Expected a nonempty range within decoded text');
    }
    const byteStart = this.offsets[start];
    const byteEnd = this.offsets[end];
    if (byteStart === undefined || byteEnd === undefined) {
      throw new RangeError('Range splits a surrogate pair');
    }
    return { start: byteStart, end: byteEnd };
  }
}
