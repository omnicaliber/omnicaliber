import path from 'node:path';
import type {
  Checked,
  CheckRequest,
  DataLocation,
  Span,
  Finding as WireFinding,
  Fix as WireFix,
  MarkdownNode as WireMarkdownNode,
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

  withCode(code: string): DocumentFinding {
    return new DocumentFinding({ ...this.wire, code });
  }
}

export type DocumentOutput =
  | Iterable<DocumentFinding>
  | AsyncIterable<DocumentFinding>
  // biome-ignore lint/suspicious/noConfusingVoidType: A check that finds nothing may return nothing.
  | void;

/**
Whole comment and optional syntax context in UTF-16 source indexes.
*/
export interface CommentSpan {
  readonly start: number;
  readonly end: number;
  readonly documentation: boolean;
  readonly context: readonly [number, number] | undefined;
  readonly contextComplete: boolean;
}

export interface MarkdownNode {
  readonly kind: WireMarkdownNode['kind'];
  readonly start: number;
  readonly end: number;
  readonly parent: number | undefined;
  readonly level: number | undefined;
  readonly destination: string | undefined;
  readonly linkKind: WireMarkdownNode['link_kind'];
  readonly definitionSpan: readonly [number, number] | undefined;
}

/**
The parts of a request that describe one file.
*/
export type DocumentInputs = Pick<
  CheckRequest,
  | 'root'
  | 'path'
  | 'prose'
  | 'source'
  | 'comment_spans'
  | 'markdown_tree'
  | 'front_matter'
  | 'data'
>;

/**
The checked file. Every rule of one request shares it, so it has no setters.
*/
export class Document {
  readonly #request: DocumentInputs;
  readonly #located = new Map<'prose' | 'source', LocatedText>();

  #tree: readonly MarkdownNode[] | undefined;
  #comments: readonly CommentSpan[] | undefined;
  #byPointer: Map<string, DataLocation> | undefined;

  constructor(request: DocumentInputs) {
    this.#request = request;
  }

  /**
  Locations by JSON Pointer, in source order.
  */
  get #locations(): Map<string, DataLocation> {
    const { locations } =
      this.#request.data ??
      required('front_matter', this.#request.front_matter);
    this.#byPointer ??= new Map(
      locations.map((location) => [location.pointer, location]),
    );
    return this.#byPointer;
  }

  #copy(value: unknown): unknown {
    const order = new Map<string, number>();
    for (const pointer of this.#locations.keys()) {
      order.set(pointer, order.size);
    }
    return ordered(value, '', order);
  }

  #location(pointer: string): DataLocation {
    const location = this.#locations.get(pointer);
    if (!location) {
      throw new RangeError(`the input has no field at "${pointer}"`);
    }
    return location;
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
            span: this.#text(text).byteSpan(start, end),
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
  Nodes in preorder with UTF-16 source indexes.
  */
  get markdownTree(): readonly MarkdownNode[] {
    const tree = required('markdown_tree@1', this.#request.markdown_tree);
    if (tree[0]?.kind !== 'document' || tree[0].parent !== undefined) {
      throw new Error('Expected a Markdown document root');
    }
    const text = this.#text('source');
    this.#tree ??= Object.freeze(
      tree.map((item, index) => {
        const { kind, span, parent, level, destination, definition_span } =
          item;
        if (
          index > 0 &&
          (parent === undefined ||
            !Number.isSafeInteger(parent) ||
            parent < 0 ||
            parent >= index)
        ) {
          throw new Error('Invalid Markdown parent');
        }
        return Object.freeze({
          kind,
          start: text.stringIndex(span.start),
          end: text.stringIndex(span.end),
          parent,
          level,
          destination,
          linkKind: item.link_kind,
          definitionSpan: definition_span
            ? Object.freeze([
                text.stringIndex(definition_span.start),
                text.stringIndex(definition_span.end),
              ] as const)
            : undefined,
        });
      }),
    );
    return this.#tree;
  }

  /**
  Ordered ranges including delimiters, or undefined for unsupported formats.
  */
  get commentSpans(): readonly CommentSpan[] | undefined {
    const comments = required('comment_spans', this.#request.comment_spans);
    if (!comments.supported) {
      return undefined;
    }
    const text = this.#text('source');
    const bounds = (span: Span) =>
      Object.freeze([
        text.stringIndex(span.start),
        text.stringIndex(span.end),
      ] as const);
    this.#comments ??= Object.freeze(
      comments.spans.map((item) => {
        const [start, end] = bounds(item.span);
        return Object.freeze({
          start,
          end,
          documentation: item.documentation,
          context: item.context ? bounds(item.context) : undefined,
          contextComplete: item.context_complete,
        });
      }),
    );
    return this.#comments;
  }

  /**
  Extraction errors that the host also reports.
  */
  get commentErrors(): readonly string[] {
    return [...required('comment_spans', this.#request.comment_spans).errors];
  }

  /**
  The decoded YAML fields, absent for a document without front matter. Empty
  front matter gives an object with no fields. Keys follow the source, except that
  JavaScript puts keys such as `1` first. Each use returns a new copy. The rule
  must require `front_matter`.
  */
  get frontMatter(): Record<string, unknown> | undefined {
    const { fields } = required('front_matter', this.#request.front_matter);
    return fields === null
      ? undefined
      : (this.#copy(fields) as Record<string, unknown>);
  }

  /**
  A fresh copy of the decoded YAML or JSON.
  */
  get data(): unknown {
    return this.#copy(required('data', this.#request.data).value);
  }

  /**
  The start and end of a field's value in `source`, with any quotes.
  Absent for a list, a mapping, and an empty value. The rule must require `source`
  and either `front_matter` or `data`.
  */
  fieldRange(pointer: string): [start: number, end: number] | undefined {
    const source = Buffer.from(this.source);
    const span = this.#location(pointer).value;
    if (!span) {
      return undefined;
    }
    const start = source.toString('utf8', 0, span.start).length;
    const { length } = source.toString('utf8', span.start, span.end);
    return [start, start + length];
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
  Report the mapping key at a JSON Pointer.
  */
  keyFinding(pointer: string, message: string): DocumentFinding {
    const span = this.#location(pointer).key;
    if (!span) {
      throw new RangeError(`no key at "${pointer}"`);
    }
    return this.#finding({ kind: 'source', span }, message, 'source');
  }

  /**
  Report a field by its JSON Pointer, such as `/tags/0`. The finding
  covers the value. For a list, a mapping, or an empty value, it covers the nearest
  key or the file if there is none. Use `fileFinding` for a missing field.
  A fix requires `source`. Use `fieldRange` for the indexes to edit.
  */
  fieldFinding(
    pointer: string,
    message: string,
    fix?: DocumentFix,
  ): DocumentFinding {
    const location = this.#location(pointer);
    let span: Span | undefined = location.value ?? location.key;
    let nearest = pointer;
    while (nearest && !span) {
      nearest = nearest.slice(0, nearest.lastIndexOf('/'));
      span = this.#locations.get(nearest)?.key;
    }
    return span
      ? this.#finding({ kind: 'source', span }, message, 'source', fix)
      : this.fileFinding(message, fix);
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
Copy a value, with each object's keys in source order.
*/
function ordered(
  value: unknown,
  pointer: string,
  order: ReadonlyMap<string, number>,
): unknown {
  if (Array.isArray(value)) {
    return value.map((item, index) =>
      ordered(item, `${pointer}/${index}`, order),
    );
  }
  if (typeof value !== 'object' || value === null) {
    return value;
  }
  const entries = Object.entries(value).map(([name, item]) => {
    const child = `${pointer}/${name.replaceAll('~', '~0').replaceAll('/', '~1')}`;
    return { name, item, child, index: order.get(child) ?? 0 };
  });
  entries.sort((left, right) => left.index - right.index);
  return Object.fromEntries(
    entries.map(({ name, item, child }) => [name, ordered(item, child, order)]),
  );
}

/**
Checks one document's path, source, decoded prose, or front matter.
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
Define a rule for a manifest entry that requires `prose`, `source` (optionally with
`comment_spans`), `front_matter`, or `data`.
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
