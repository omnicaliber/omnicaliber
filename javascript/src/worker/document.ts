import path from 'node:path';
import type {
  Checked,
  CheckRequest,
  Finding as WireFinding,
  Fix as WireFix,
} from '../../../schemas/worker-protocol/typescript/worker-protocol.ts';
import { LocatedText } from '../located-text.ts';

/**
Replace the UTF-16 range from `start` to `end`. Equal indexes insert.
*/
export interface DocumentEdit {
  start: number;
  end: number;
  replacement: string;
}

/**
Edits that remedy a finding, in the text that the finding points at.
*/
export interface DocumentFix {
  safety: WireFix['safety'];
  edits: readonly DocumentEdit[];
}

/**
A problem in one document. `Document` methods create these.
*/
export class DocumentFinding {
  readonly wire: Readonly<WireFinding>;

  constructor(wire: WireFinding) {
    this.wire = Object.freeze(wire);
  }
}

export type DocumentOutput =
  | Iterable<DocumentFinding>
  | AsyncIterable<DocumentFinding>
  // biome-ignore lint/suspicious/noConfusingVoidType: A check that finds nothing may return nothing.
  | void;

/**
The checked file. Every rule of one request shares it, so it has no setters.
*/
export class Document {
  readonly #request: CheckRequest;
  readonly #located = new Map<'prose' | 'source', LocatedText>();

  constructor(request: CheckRequest) {
    this.#request = request;
  }

  #text(name: 'prose' | 'source'): LocatedText {
    const located = this.#located.get(name) ?? new LocatedText(this[name]);
    this.#located.set(name, located);
    return located;
  }

  #finding(
    location: WireFinding['location'],
    message: string,
    text: 'prose' | 'source',
    fix?: DocumentFix,
  ): DocumentFinding {
    return new DocumentFinding({
      location,
      message,
      ...(fix && {
        fix: {
          safety: fix.safety,
          edits: fix.edits.map(({ start, end, replacement }) => ({
            span: this.#text(text).editSpan(start, end),
            replacement,
          })),
        },
      }),
    });
  }

  /**
  The path relative to the configuration's directory, with `/` separators. It's
  absolute for a file outside that directory, and absent for standard input.
  */
  get path(): string | undefined {
    return this.#request.path;
  }

  /**
  The file name, absent for standard input.
  */
  get name(): string | undefined {
    return this.path === undefined ? undefined : path.posix.basename(this.path);
  }

  /**
  The configuration's directory.
  */
  get root(): string {
    return this.#request.root;
  }

  /**
  The absolute path, for finding the files beside this one. Read this document's
  text from `source`, because the host may be checking text that isn't on disk.
  */
  get file(): string | undefined {
    return this.path === undefined
      ? undefined
      : path.resolve(this.root, this.path);
  }

  /**
  The decoded prose. The rule must require `prose`.
  */
  get prose(): string {
    return required('prose', this.#request.prose).text;
  }

  /**
  The number of words in the prose. The rule must require `prose`.
  */
  get words(): number {
    return required('prose', this.#request.prose).words;
  }

  /**
  The file's exact text. The rule must require `source`.
  */
  get source(): string {
    return required('source', this.#request.source);
  }

  /**
  Report a nonempty UTF-16 range of `prose`.
  */
  proseFinding(
    start: number,
    end: number,
    message: string,
    fix?: DocumentFix,
  ): DocumentFinding {
    const span = this.#text('prose').span(start, end);
    return this.#finding({ kind: 'prose', span }, message, 'prose', fix);
  }

  /**
  Report a nonempty UTF-16 range of `source`.
  */
  sourceFinding(
    start: number,
    end: number,
    message: string,
    fix?: DocumentFix,
  ): DocumentFinding {
    const span = this.#text('source').span(start, end);
    return this.#finding({ kind: 'source', span }, message, 'source', fix);
  }

  /**
  Report the whole file, for a problem that no text shows. A fix edits `source`,
  so it needs the rule to require that.
  */
  fileFinding(message: string, fix?: DocumentFix): DocumentFinding {
    return this.#finding({ kind: 'file' }, message, 'source', fix);
  }
}

function required<T>(name: string, value: T | undefined): T {
  if (value === undefined) {
    throw new TypeError(`the manifest's \`requires\` must list "${name}"`);
  }
  return value;
}

/**
Checks one document's path, source, or decoded prose.
*/
export class DocumentRule {
  readonly #check: (
    document: Document,
    options: Record<string, unknown>,
  ) => DocumentOutput | Promise<DocumentOutput>;

  constructor(
    check: (
      document: Document,
      options: Record<string, unknown>,
    ) => DocumentOutput | Promise<DocumentOutput>,
  ) {
    this.#check = check;
  }

  async evaluate(
    document: Document,
    options: Record<string, unknown>,
  ): Promise<Checked> {
    const findings: WireFinding[] = [];
    const found = (await this.#check(document, options)) ?? [];
    for await (const finding of found) {
      if (!(finding instanceof DocumentFinding)) {
        throw new TypeError("a document rule returns the document's findings");
      }
      findings.push(finding.wire);
    }
    return { findings };
  }
}

/**
Define a rule for a manifest entry that requires `prose`, `source`, or both.
*/
export function documentRule<Options>(definition: {
  options: (value: Record<string, unknown>) => Options;
  check: (
    document: Document,
    options: Options,
  ) => DocumentOutput | Promise<DocumentOutput>;
}): DocumentRule {
  return new DocumentRule((document, options) =>
    definition.check(document, definition.options(options)),
  );
}
