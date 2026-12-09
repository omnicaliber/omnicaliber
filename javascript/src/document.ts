import { checked, NativeSnapshot, ProseView } from './prose.ts';

export interface Node {
  readonly kind: string;
  readonly start: number;
  readonly end: number;
  readonly parent?: number | null;
  readonly text?: string | null;
}

export interface Location {
  readonly start: number;
  readonly end: number;
  readonly line: number;
  /**
  One-based UTF-8 byte column, matching Rust and Python.
  */
  readonly column: number;
  readonly context: string;
  readonly prefix: string;
  readonly sourceText: string;
}

export class Document {
  readonly #snapshot: NativeSnapshot;
  readonly #prose: ProseView;
  readonly source: string;
  readonly nodes: readonly Node[];

  constructor(source: string) {
    // Rust strings are Unicode scalar values; do not silently replace lone surrogates.
    if (!source.isWellFormed()) {
      throw new RangeError('source contains unpaired UTF-16 surrogates');
    }
    this.source = source;
    const snapshot = new NativeSnapshot(source);
    this.#snapshot = snapshot;
    this.nodes = Object.freeze(
      snapshot.nodes.map((node) => Object.freeze(node)),
    );
    this.#prose = new ProseView(snapshot);
    Object.freeze(this);
  }

  /**
  @internal Native built-in rule projection.
  */
  emDashFindings(maximum?: number) {
    return checked(() => this.#snapshot.emDashFindings(maximum));
  }

  prose(): ProseView {
    return this.#prose;
  }

  sourceText(start: number, end: number): string {
    return checked(() => this.#snapshot.sourceText(start, end));
  }

  location(start: number, end: number): Location {
    return Object.freeze({
      start,
      end,
      ...checked(() => this.#snapshot.location(start, end)),
    });
  }

  *ancestors(node: Node): Iterable<Node> {
    let parent = node.parent;
    while (parent != null) {
      const ancestor = this.nodes[parent];
      yield ancestor;
      parent = ancestor.parent;
    }
  }
}
