import { Buffer } from 'node:buffer';

interface Format {
  decode(message: Buffer): unknown;
  encode(message: unknown): string | Uint8Array;
}

const NEWLINE = 10;
const OPEN_BRACE = 123;
const PREFIX = 4;

const json: Format = {
  decode: (line) => JSON.parse(line.toString()),
  encode: (message) => `${JSON.stringify(message)}\n`,
};

const PROTOTYPE_KEY = Buffer.from('__proto__');
const BOM = '\u{FEFF}';
const BYTE_ORDER_MARK = Buffer.from(BOM);

/**
Restore raw strings and remove the temporary prefix from each map key.
*/
function withText(value: unknown): unknown {
  if (value instanceof Uint8Array) {
    return Buffer.from(
      value.buffer,
      value.byteOffset,
      value.byteLength,
    ).toString();
  }
  if (Array.isArray(value)) {
    return value.map((item) => withText(item));
  }
  if (typeof value === 'object' && value !== null) {
    return Object.fromEntries(
      Object.entries(value).map(([key, item]) => [
        key.slice(1),
        withText(item),
      ]),
    );
  }
  return value;
}

async function msgpack(): Promise<Format> {
  // A worker that gets JSON needs no packages.
  let library: typeof import('@msgpack/msgpack');
  try {
    library = await import('@msgpack/msgpack');
  } catch (error) {
    throw new Error(
      "this plugin's manifest sets `encoding` to `msgpack`, so it needs the `@msgpack/msgpack` package",
      { cause: error },
    );
  }
  const decoder = new library.Decoder();
  // The library assigns keys into plain objects and rejects __proto__.
  // Prefix every key on this path so none can invoke a prototype setter.
  // Object.fromEntries restores the original names as own data properties.
  const bytesDecoder = new library.Decoder({
    rawStrings: true,
    keyDecoder: {
      canBeCached: () => true,
      decode(bytes, offset, length) {
        return `:${Buffer.from(bytes.buffer, bytes.byteOffset + offset, length).toString()}`;
      },
    },
  });
  // JSON leaves out undefined properties too.
  const encoder = new library.Encoder({ ignoreUndefined: true });
  return {
    // The library drops a byte order mark from the start of a long string, which
    // would shift every location in a file that starts with one.
    decode: (message) =>
      message.includes(BYTE_ORDER_MARK) || message.includes(PROTOTYPE_KEY)
        ? withText(bytesDecoder.decode(message))
        : decoder.decode(message),
    encode(message) {
      const body = encoder.encodeSharedRef(message);
      const framed = Buffer.allocUnsafe(PREFIX + body.length);
      framed.writeUInt32BE(body.length);
      framed.set(body, PREFIX);
      return framed;
    },
  };
}

/**
The host's messages, in the format of its first one.
*/
export class Channel {
  readonly #chunks: AsyncIterator<Buffer>;
  readonly #send: (message: string | Uint8Array) => void;
  #rest: Buffer = Buffer.alloc(0);
  #format: Format | undefined;

  constructor(
    input: AsyncIterable<Buffer>,
    send: (message: string | Uint8Array) => void,
  ) {
    this.#chunks = input[Symbol.asyncIterator]();
    this.#send = send;
  }

  /**
  Return false when the input has ended.
  */
  async #fill(): Promise<boolean> {
    while (this.#rest.length === 0) {
      const chunk = await this.#chunks.next();
      if (chunk.done) {
        return false;
      }
      this.#rest = chunk.value;
    }
    return true;
  }

  /**
  Return the bytes up to the end that `measure` finds. It gets each chunk and the
  number of bytes before it, and returns how many to take, or -1 to take them all
  and go on. The result is shorter when the input ends.
  */
  async #take(
    measure: (chunk: Buffer, before: number) => number,
  ): Promise<Buffer> {
    const parts: Buffer[] = [];
    let length = 0;
    while (await this.#fill()) {
      const end = measure(this.#rest, length);
      const part = end === -1 ? this.#rest : this.#rest.subarray(0, end);
      this.#rest = this.#rest.subarray(part.length);
      parts.push(part);
      length += part.length;
      if (end !== -1) {
        break;
      }
    }
    return parts.length === 1 ? parts[0] : Buffer.concat(parts, length);
  }

  async #exactly(length: number): Promise<Buffer> {
    const bytes = await this.#take((chunk, before) =>
      before + chunk.length < length ? -1 : length - before,
    );
    if (bytes.length < length) {
      throw new Error('the host closed the channel inside a message');
    }
    return bytes;
  }

  /**
  Return the next message, or undefined when the host is done.
  */
  async read(): Promise<unknown> {
    if (!(await this.#fill())) {
      return undefined;
    }
    // As the first byte of a length, `{` would mean a message over 1 GiB.
    this.#format ??= this.#rest[0] === OPEN_BRACE ? json : await msgpack();
    if (this.#format === json) {
      const line = await this.#take((chunk) => {
        const end = chunk.indexOf(NEWLINE);
        return end === -1 ? -1 : end + 1;
      });
      return json.decode(line);
    }
    const prefix = await this.#exactly(PREFIX);
    return this.#format.decode(await this.#exactly(prefix.readUInt32BE()));
  }

  write(message: unknown): void {
    this.#send((this.#format ?? json).encode(message));
  }

  async close(): Promise<void> {
    await this.#chunks.return?.();
  }
}
