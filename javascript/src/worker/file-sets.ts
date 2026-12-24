import type {
  Collected,
  CollectRequest,
  Compared,
  CompareRequest,
  FileReferences,
  ReferenceMatch,
  Span,
  Fact as WireFact,
  CollectedSet as WireSet,
  SetFinding as WireSetFinding,
} from '../../../schemas/worker-protocol/typescript/worker-protocol.ts';
import { Document } from './document.ts';
import type { Evidence } from './fields.ts';
import { Invocation } from './invocation.ts';

/**
Something that a rule couldn't read or decide. Yield one from `collect` for a file
that the rule can't parse, because the host can't tell that file from one without
facts. Yield one from `compare` for a question that the facts can't answer. The host
keeps the other results.
*/
export class Incomplete {
  readonly reason: string;

  constructor(reason: string) {
    this.reason = reason;
  }
}

/**
One fact in one file. `Member` methods create these.
*/
export class Fact {
  readonly wire: Readonly<WireFact>;

  constructor(wire: WireFact) {
    this.wire = Object.freeze(wire);
  }
}

/**
One file of a set, while the rule collects its facts.
*/
export class Member extends Document {
  readonly #projection: CollectRequest['declarations'];
  #view?: ReturnType<Invocation['declarations']>;
  readonly #references: FileReferences | undefined;

  /**
  The set's name in the manifest.
  */
  readonly set: string;

  constructor(request: CollectRequest) {
    super(request);
    this.set = request.set;
    this.#projection = request.declarations;
    this.#references = request.references;
  }

  get declarations() {
    if (!this.#projection) {
      throw new TypeError('The manifest must require declarations');
    }
    this.#view ??= new Invocation({ member: this.#projection }).declarations(
      'member',
    );
    return this.#view;
  }

  declarationFact(evidence: Evidence, value: unknown): Fact {
    if (!this.#projection) {
      throw new TypeError('The manifest must require declarations');
    }
    return new Fact({
      value,
      location: {
        kind: 'declaration',
        identity: evidence.identity,
        fact: evidence.alias,
      },
    });
  }

  /**
  The origin and configured matches, with spans in UTF-8 bytes.
  */
  get references(): FileReferences {
    if (!this.#references) {
      throw new TypeError('The manifest must require references');
    }
    return this.#references;
  }

  /**
  Use the full match or a UTF-8 byte range within it, such as `match.id_span`.
  */
  referenceFact(
    match: ReferenceMatch,
    value: unknown,
    span: Span = match.span,
  ): Fact {
    if (
      !(
        match.span.start <= span.start &&
        span.start < span.end &&
        span.end <= match.span.end
      )
    ) {
      throw new RangeError(
        'Expected a nonempty byte range within the reference',
      );
    }
    return new Fact({ value, location: { kind: 'source', span } });
  }

  /**
  Collect a fact from a nonempty UTF-16 range of `prose`.
  */
  proseFact(start: number, end: number, value: unknown): Fact {
    return locatedFact(value, this.proseFinding(start, end, ''));
  }

  /**
  Collect a fact from a nonempty UTF-16 range of `source`.
  */
  sourceFact(start: number, end: number, value: unknown): Fact {
    return locatedFact(value, this.sourceFinding(start, end, ''));
  }

  /**
  Collect a fact at a mapping key.
  */
  keyFact(pointer: string, value: unknown): Fact {
    return locatedFact(value, this.keyFinding(pointer, ''));
  }

  /**
  Collect a fact from a field, by its JSON Pointer.
  `Document.fieldFinding` gives the text that it covers.
  */
  fieldFact(pointer: string, value: unknown): Fact {
    return locatedFact(value, this.fieldFinding(pointer, ''));
  }

  /**
  Collect a fact about the whole file.
  */
  fileFact(value: unknown): Fact {
    return new Fact({ value });
  }
}

function locatedFact(
  value: unknown,
  finding: ReturnType<Document['fileFinding']>,
): Fact {
  const { location } = finding.wire;
  return new Fact(location.kind === 'file' ? { value } : { value, location });
}

/**
A problem that comparing files found. `finding` methods create these.
*/
export class SetFinding {
  readonly wire: Readonly<WireSetFinding>;

  constructor(wire: WireSetFinding) {
    this.wire = Object.freeze(wire);
  }

  withCode(code: string): SetFinding {
    return new SetFinding({ ...this.wire, code });
  }
}

export interface SetFindingOptions {
  /**
  Other facts and files that explain the finding.
  */
  related?: Iterable<CollectedFact | CollectedFile>;
  /**
  The sets that must be complete for the finding to hold. The host withholds it when
  one isn't. The default is every set of the rule. Name fewer sets only when a file
  that is missing from the others couldn't make the finding wrong.
  */
  requiresComplete?: Iterable<string>;
}

abstract class Place {
  readonly set: string;
  readonly path: string;
  readonly reference: WireSetFinding['primary'];

  constructor(set: string, path: string, reference: WireSetFinding['primary']) {
    this.set = set;
    this.path = path;
    this.reference = reference;
  }

  /**
  Report a problem here.
  */
  finding(
    message: string,
    { related = [], requiresComplete }: SetFindingOptions = {},
  ): SetFinding {
    return new SetFinding({
      message,
      primary: this.reference,
      related: [...related].map(({ reference }) => reference),
      ...(requiresComplete && { requires_complete: [...requiresComplete] }),
    });
  }
}

/**
One fact, with the file that it came from.
*/
export class CollectedFact extends Place {
  readonly value: unknown;

  constructor(set: string, path: string, index: number, value: unknown) {
    super(set, path, { kind: 'fact', set, path, index });
    this.value = value;
  }
}

/**
One file of a set. A failed file has a `reason`, and can still have some facts.
*/
export class CollectedFile extends Place {
  readonly facts: readonly CollectedFact[];
  readonly reason: string | undefined;

  constructor(set: string, { path, facts, reason }: WireSet['files'][number]) {
    super(set, path, { kind: 'file', path });
    this.facts = facts.map(
      (value, index) => new CollectedFact(set, path, index, value),
    );
    this.reason = reason;
  }
}

/**
One set with every file in it, in path order.
*/
export class CollectedSet {
  /**
  Whether the host found and read every file, and the rule collected from each.
  */
  readonly complete: boolean;
  readonly files: readonly CollectedFile[];

  constructor(name: string, { complete, files }: WireSet) {
    this.complete = complete;
    this.files = files.map((file) => new CollectedFile(name, file));
  }

  /**
  The facts of every file, in path order.
  */
  get facts(): CollectedFact[] {
    return this.files.flatMap(({ facts }) => facts);
  }
}

export type Output<Item> =
  | Iterable<Item | Incomplete>
  | AsyncIterable<Item | Incomplete>
  // biome-ignore lint/suspicious/noConfusingVoidType: A step that finds nothing may return nothing.
  | void;

export type Step<Input, Options, Item> = (
  input: Input,
  options: Options,
  declareDependencies: (
    values: Readonly<Record<string, string | null>>,
  ) => void,
) => Output<Item> | Promise<Output<Item>>;

/**
The sets of a rule by their names in the manifest.
*/
export type CollectedSets = Readonly<Record<string, CollectedSet>>;

/**
Collects facts from the files in sets, then compares them.
*/
export class FileSetRule {
  readonly #collect: Step<Member, Record<string, unknown>, Fact> | undefined;
  readonly #compare:
    | Step<CollectedSets, Record<string, unknown>, SetFinding>
    | undefined;

  constructor(
    collect: Step<Member, Record<string, unknown>, Fact> | undefined,
    compare:
      | Step<CollectedSets, Record<string, unknown>, SetFinding>
      | undefined,
  ) {
    this.#collect = collect;
    this.#compare = compare;
  }

  async evaluate(
    request: CollectRequest | CompareRequest,
  ): Promise<Collected | Compared> {
    const evidence: Pick<Collected, 'dependencies'> = {};
    function declareDependencies(
      values: Readonly<Record<string, string | null>>,
    ) {
      if (evidence.dependencies) {
        throw new TypeError('Declare dependencies only once per step');
      }
      if (
        !values ||
        typeof values !== 'object' ||
        Array.isArray(values) ||
        Object.entries(values).some(
          ([name, value]) =>
            !name.trim() || (value !== null && typeof value !== 'string'),
        )
      ) {
        throw new TypeError(
          'Expected dependency names and string or null values',
        );
      }
      evidence.dependencies = { values: { ...values } };
    }
    if (request.operation === 'collect') {
      const collect = this.#collect;
      if (!collect) {
        throw new TypeError('A view consumer cannot collect');
      }
      const { results, errors } = await gather(Fact, () =>
        collect(new Member(request), request.options, declareDependencies),
      );
      const facts = results.map(({ wire }) =>
        this.#compare
          ? wire
          : {
              ...wire,
              value: { snapshot: request.snapshot, occurrence: wire.value },
            },
      );
      return { facts, errors, ...evidence };
    }
    const compare = this.#compare;
    if (!compare) {
      throw new TypeError('A view provider cannot compare');
    }
    const sets: CollectedSets = Object.fromEntries(
      Object.entries(request.sets).map(([name, set]) => [
        name,
        new CollectedSet(name, set),
      ]),
    );
    const { results, errors } = await gather(SetFinding, () =>
      compare(sets, request.options, declareDependencies),
    );
    return { findings: results.map(({ wire }) => wire), errors, ...evidence };
  }
}

/**
Keep the results that came before an error.
*/
async function gather<Item>(
  kind: new (...values: never[]) => Item,
  step: () => Output<Item> | Promise<Output<Item>>,
): Promise<{ results: Item[]; errors: string[] }> {
  const results: Item[] = [];
  const errors: string[] = [];
  try {
    const items = (await step()) ?? [];
    for await (const item of items) {
      if (item instanceof Incomplete) {
        errors.push(item.reason);
      } else if (item instanceof kind) {
        results.push(item);
      } else {
        throw new TypeError(`expected a ${kind.name} or Incomplete`);
      }
    }
  } catch (error) {
    errors.push(error instanceof Error ? error.message : String(error));
  }
  return { results, errors };
}

/**
Supply only collect to publish a semantic view, or only compare to consume one.
For an ordinary rule over the sets named in the manifest, the host calls
`collect` once for each file and set, in no particular order and maybe in several
processes. It then calls `compare` once with every fact. Don't pass anything between
the two except facts.
*/
export function fileSetRule<Options>(
  definition: {
    options: (value: Record<string, unknown>) => Options;
  } & (
    | {
        collect: Step<Member, Options, Fact>;
        compare?: Step<CollectedSets, Options, SetFinding>;
      }
    | {
        collect?: Step<Member, Options, Fact>;
        compare: Step<CollectedSets, Options, SetFinding>;
      }
  ),
): FileSetRule {
  const { collect, compare } = definition;
  return new FileSetRule(
    collect &&
      ((member, options, declare) =>
        collect(member, definition.options(options), declare)),
    compare &&
      ((sets, options, declare) =>
        compare(sets, definition.options(options), declare)),
  );
}
