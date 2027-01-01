import { AsyncLocalStorage } from 'node:async_hooks';
import { MAX_RECORDS } from '../../../schemas/worker-protocol/typescript/limits.ts';
import type {
  InputCheckRequest,
  InputFinding,
  InputsChecked,
  LiteralPart,
  TargetOutcome,
} from '../../../schemas/worker-protocol/typescript/worker-protocol.ts';
import type { WorkerDecisions } from './decisions.ts';
import {
  Evidence,
  Field,
  RECORD_CAPABILITY,
  SCALAR_CAPABILITY,
  type Scalars,
} from './fields.ts';

export type Inputs = InputCheckRequest['inputs'];
export type Projection = Inputs[string];
export type CheckItem = Finding | Outcome;
// biome-ignore lint/suspicious/noConfusingVoidType: Checks may collect results without returning an iterable.
export type CheckOutput = Iterable<CheckItem> | AsyncIterable<CheckItem> | void;

export class Finding {
  readonly message: string;
  readonly evidence: readonly Evidence[];
  readonly code?: string;

  constructor(message: string, evidence: readonly Evidence[], code?: string) {
    if (code !== undefined) {
      this.code = code;
    }
    this.message = message;
    this.evidence = Object.freeze([...evidence]);
    Object.freeze(this);
  }

  withCode(code: string): Finding {
    return new Finding(this.message, this.evidence, code);
  }
}

export class Outcome {
  readonly value: Readonly<TargetOutcome>;

  constructor(value: TargetOutcome) {
    this.value = Object.freeze({ ...value });
    Object.freeze(this);
  }
}

export class ResultCollector {
  readonly #encode: (item: CheckItem) => void;
  readonly #labels = new AsyncLocalStorage<string>();
  readonly #contexts = new Map<unknown, string>();
  readonly #errors: string[] = [];

  constructor(encode: (item: CheckItem) => void) {
    this.#encode = encode;
  }

  get errors(): readonly string[] {
    return Object.freeze([...this.#errors]);
  }

  fail(error: unknown): void {
    const label = this.#contexts.get(error) ?? this.#labels.getStore();
    this.#contexts.delete(error);
    const message =
      error instanceof Error ? error.message || error.name : String(error);
    this.#errors.push(label ? `${label}: ${message}` : message);
  }

  add(item: CheckItem): void {
    try {
      this.#encode(item);
    } catch (error) {
      this.fail(error);
    }
  }

  /**
  Only declared failures allow execution to continue with independent work.
  */
  async independent(
    label: string,
    action: () => void | Promise<void>,
    shouldCatch: (error: unknown) => boolean,
  ): Promise<void> {
    const parent = this.#labels.getStore();
    const target = parent ? `${parent}/${label}` : label;
    await this.#labels.run(target, async () => {
      try {
        await action();
      } catch (error) {
        if (shouldCatch(error)) {
          this.fail(error);
        } else {
          if (!this.#contexts.has(error)) {
            this.#contexts.set(error, target);
          }
          throw error;
        }
      }
    });
  }
}

export class Invocation {
  readonly #inputs: Inputs;
  readonly #decisions: WorkerDecisions | undefined;
  readonly #evidence = new Map<string, Evidence>();
  readonly #targets = new Map<string, Set<string>>();
  readonly #ownedOutcomes = new WeakSet<Outcome>();
  readonly #findings: InputFinding[] = [];
  readonly #outcomes: TargetOutcome[] = [];
  readonly inputs: Inputs;
  readonly results: ResultCollector;

  constructor(inputs: Inputs, decisions?: WorkerDecisions) {
    this.inputs = structuredClone(inputs);
    this.#inputs = structuredClone(inputs);
    this.#decisions = decisions;
    this.results = new ResultCollector((item) => this.#collect(item));
    for (const [name, projection] of Object.entries(this.#inputs)) {
      const { ids, targets } = this.#indexProjection(name, projection);
      this.#targets.set(name, new Set(targets));
      for (const id of ids) {
        const key = this.#key(name, id);
        if (!this.#evidence.has(key)) {
          this.#evidence.set(
            key,
            Object.freeze(new Evidence(name, projection.identity, id)),
          );
        }
      }
      if ('errors' in projection) {
        for (const error of projection.errors) {
          this.results.fail(new Error(`${name}: ${error}`));
        }
      }
      if (
        [
          'omnicaliber/source-text@1',
          'omnicaliber/mapped-prose@1',
          'omnicaliber/code-comments@1',
          'omnicaliber/declarations@1',
        ].includes(projection.capability) &&
        !projection.complete
      ) {
        this.results.fail(new Error(`${name}: incomplete projection`));
      }
    }
  }

  #indexProjection(
    name: string,
    projection: Projection,
  ): { ids: string[]; targets: string[] } {
    if (
      [
        'omnicaliber/mapped-prose@1',
        'omnicaliber/relationships@1',
        'omnicaliber/code-diagnostics@1',
        'omnicaliber/code-dependencies@1',
      ].includes(projection.capability) &&
      (!('outcomes' in projection) || !Array.isArray(projection.outcomes))
    ) {
      throw new TypeError('projection outcomes must be an array');
    }
    switch (projection.capability) {
      case 'omnicaliber/source-text@1': {
        return { ids: ['document'], targets: ['document'] };
      }
      case 'omnicaliber/mapped-prose@1': {
        const ids = projection.segments.map((segment) => segment.id);
        const targets = [
          ...ids,
          ...projection.outcomes.map((outcome) => outcome.target),
        ];
        return { ids, targets };
      }
      case 'omnicaliber/code-diagnostics@1': {
        const ids = projection.diagnostics.map((item) => item.id);
        return {
          ids,
          targets: [
            ...ids,
            ...projection.outcomes.map((outcome) => outcome.target),
          ],
        };
      }
      case 'omnicaliber/code-dependencies@1': {
        const ids = projection.edges.map((edge) => edge.evidence);
        return {
          ids,
          targets: [
            ...ids,
            ...projection.nodes.map((node) => node.id),
            ...projection.outcomes.map((outcome) => outcome.target),
          ],
        };
      }
      case 'omnicaliber/relationships@1': {
        const ids = [...projection.nodes, ...projection.edges].map(
          (item) => item.evidence,
        );
        const targets = [...ids, ...projection.nodes.map((node) => node.id)];
        return { ids, targets };
      }
      case 'omnicaliber/code-comments@1': {
        const ids = projection.comments.flatMap((comment) =>
          comment.context_id ? [comment.id, comment.context_id] : [comment.id],
        );
        const targets = ids;
        return { ids, targets };
      }
      case 'omnicaliber/declarations@1': {
        const ids = projection.declarations.flatMap((item) =>
          [
            item.id,
            item.value_id,
            item.comment_id,
            ...[...(item.parts ?? []), ...(item.operand ?? [])].flatMap(
              (part) => [part.id, part.key_id, part.computed_key_id],
            ),
          ].filter((id): id is string => id !== undefined),
        );
        return { ids, targets: ids };
      }
      case RECORD_CAPABILITY:
      case SCALAR_CAPABILITY: {
        const ids = projection.fields.map((field) => field.id);
        const targets = projection.fields
          .filter((field) => field.location !== undefined)
          .map((field) => field.id);
        for (const field of projection.fields) {
          this.#evidence.set(
            this.#key(name, field.id),
            new Field(name, projection.identity, field),
          );
        }
        return { ids, targets };
      }
      default: {
        throw new TypeError(
          `unsupported invocation capability: ${projection.capability}`,
        );
      }
    }
  }

  #key(input: string, fact: string): string {
    return JSON.stringify([input, fact]);
  }

  #projection<C extends Projection['capability']>(
    name: string,
    capability: C,
  ): Extract<Projection, { capability: C }> {
    const projection = this.#inputs[name];
    if (!projection || projection.capability !== capability) {
      throw new TypeError(`${name}: expected ${capability}`);
    }
    return projection as Extract<Projection, { capability: C }>;
  }

  #collect(item: CheckItem): void {
    if (item instanceof Outcome) {
      if (!this.#ownedOutcomes.has(item)) {
        throw new TypeError('outcome belongs to another invocation');
      }
      this.#outcomes.push({ ...item.value });
      return;
    }
    if (
      !(item instanceof Finding) ||
      typeof item.message !== 'string' ||
      item.evidence.length === 0
    ) {
      throw new TypeError('a finding needs a message and original evidence');
    }
    const facts = item.evidence.map((evidence) => {
      if (
        this.#evidence.get(this.#key(evidence.input, evidence.alias)) !==
        evidence
      ) {
        throw new TypeError('evidence belongs to another invocation');
      }
      if (evidence instanceof Field && !evidence.hasLocation) {
        throw new TypeError('a missing field cannot anchor a finding');
      }
      return {
        input: evidence.input,
        identity: evidence.identity,
        fact: evidence.alias,
      };
    });
    this.#findings.push({
      message: item.message,
      ...(item.code !== undefined && { code: item.code }),
      facts: facts as InputFinding['facts'],
    });
  }

  records(name: string) {
    const rows = this.#projection(name, RECORD_CAPABILITY).records.map(
      (row) => {
        const fields = Object.fromEntries(
          Object.entries(row.fields).map(([alias, id]) => [
            alias,
            this.field(name, id),
          ]),
        );
        return Object.freeze({
          id: row.id,
          pointer: row.pointer,
          errors: Object.freeze([...row.errors]),
          fields: Object.freeze(fields),
        });
      },
    );
    return Object.freeze(rows);
  }

  sourceText(name: string): string {
    const projection = this.#projection(name, 'omnicaliber/source-text@1');
    if (projection.complete !== true || typeof projection.text !== 'string') {
      throw new TypeError(`${name}: expected complete source text`);
    }
    return projection.text;
  }

  prose(name: string) {
    const projection = this.#projection(name, 'omnicaliber/mapped-prose@1');
    for (const segment of projection.segments) {
      if (
        typeof segment.text !== 'string' ||
        (segment.confidence !== undefined &&
          (typeof segment.confidence !== 'number' ||
            !Number.isFinite(segment.confidence) ||
            segment.confidence < 0 ||
            segment.confidence > 1))
      ) {
        throw new TypeError('invalid prose segment');
      }
    }
    return Object.freeze({
      format: projection.format,
      complete: projection.complete,
      segments: Object.freeze(
        projection.segments.map((segment) =>
          Object.freeze({
            id: segment.id,
            text: segment.text,
            confidence: segment.confidence,
            evidence: this.evidence(name, segment.id),
          }),
        ),
      ),
      outcomes: Object.freeze(
        projection.outcomes.map((item) => Object.freeze({ ...item })),
      ),
    });
  }

  relationships(name: string) {
    const projection = this.#projection(name, 'omnicaliber/relationships@1');
    return Object.freeze({
      complete: projection.complete,
      nodes: Object.freeze(
        projection.nodes.map((node) =>
          Object.freeze({
            ...structuredClone(node),
            evidence: this.evidence(name, node.evidence),
          }),
        ),
      ),
      edges: Object.freeze(
        projection.edges.map((edge) =>
          Object.freeze({
            ...edge,
            evidence: this.evidence(name, edge.evidence),
          }),
        ),
      ),
      outcomes: Object.freeze(
        projection.outcomes.map((item) => Object.freeze({ ...item })),
      ),
    });
  }

  /**
  Named declarations. `value.kind` is `string`, `number`, `boolean`, `null`,
  or `not-evaluable`; numbers are canonical exact decimals, so equal values
  compare equal as strings.
  */
  declarations(name: string) {
    const projection = this.#projection(name, 'omnicaliber/declarations@1');
    const parts = (nodes: LiteralPart[] = []) =>
      Object.freeze(
        nodes.map((part) =>
          Object.freeze({
            ...part,
            value:
              part.value === undefined
                ? undefined
                : Object.freeze({ ...part.value }),
            evidence: this.evidence(name, part.id),
            keyEvidence:
              part.key_id === undefined
                ? undefined
                : this.evidence(name, part.key_id),
            computedKeyEvidence:
              part.computed_key_id === undefined
                ? undefined
                : this.evidence(name, part.computed_key_id),
          }),
        ),
      );
    return Object.freeze({
      complete: projection.complete,
      errors: Object.freeze([...projection.errors]),
      declarations: Object.freeze(
        projection.declarations.map((item) =>
          Object.freeze({
            id: item.id,
            name: item.name,
            kind: item.kind,
            value: Object.freeze({ ...item.value }),
            parts: parts(item.parts),
            operator: item.operator,
            operand: parts(item.operand),
            valueEvidence:
              item.value_id === undefined
                ? undefined
                : this.evidence(name, item.value_id),
            comment:
              item.comment_id === undefined || item.comment === undefined
                ? undefined
                : Object.freeze({
                    text: item.comment,
                    evidence: this.evidence(name, item.comment_id),
                  }),
            evidence: this.evidence(name, item.id),
          }),
        ),
      ),
    });
  }

  comments(name: string) {
    const projection = this.#projection(name, 'omnicaliber/code-comments@1');
    return Object.freeze({
      complete: projection.complete,
      errors: Object.freeze([...projection.errors]),
      comments: Object.freeze(
        projection.comments.map((comment) =>
          Object.freeze({
            id: comment.id,
            text: comment.text,
            documentation: comment.documentation,
            contextComplete: comment.context_complete,
            context:
              comment.context_id === undefined
                ? undefined
                : Object.freeze({
                    text: comment.context,
                    evidence: this.evidence(name, comment.context_id),
                  }),
            evidence: this.evidence(name, comment.id),
          }),
        ),
      ),
    });
  }

  evidence(input: string, fact: string): Evidence {
    const evidence = this.#evidence.get(this.#key(input, fact));
    if (!evidence) {
      throw new RangeError(`${input}/${fact}: unknown evidence`);
    }
    return evidence;
  }

  field(input: string, alias: string): Field {
    const field = this.evidence(input, alias);
    if (!(field instanceof Field)) {
      throw new TypeError(`${input}/${alias}: expected scalar field`);
    }
    return field;
  }

  finding(message: string, ...evidence: Evidence[]): Finding {
    return new Finding(message, evidence);
  }

  outcome(
    input: string,
    target: string,
    reason: string,
    status: TargetOutcome['status'] = 'inconclusive',
  ): Outcome {
    if (!this.#targets.get(input)?.has(target)) {
      throw new RangeError('unknown outcome target');
    }
    if (
      typeof reason !== 'string' ||
      !['inconclusive', 'failed'].includes(status) ||
      !reason.trim()
    ) {
      throw new TypeError('invalid outcome status or reason');
    }
    const outcome = new Outcome({
      input,
      identity: this.#inputs[input].identity,
      target,
      reason,
      status,
    });
    this.#ownedOutcomes.add(outcome);
    return outcome;
  }

  decide<Question extends string>(
    state: string,
    questions: Record<Question, string>,
  ): Promise<Record<Question, number>> {
    if (!this.#decisions) {
      throw new Error('host decisions are unavailable');
    }
    return this.#decisions.decide(state, questions);
  }

  async evaluate(
    check: () => CheckOutput | Promise<CheckOutput>,
    plan?: string,
  ): Promise<InputsChecked> {
    try {
      const items = await check();
      if (items !== undefined) {
        for await (const item of items) {
          this.results.add(item);
        }
      }
    } catch (error) {
      this.results.fail(error);
    }
    return {
      inputs: Object.fromEntries(
        Object.entries(this.#inputs).map(
          ([name, { identity, capability, snapshot }]) => [
            name,
            { identity, capability, snapshot },
          ],
        ),
      ),
      findings: this.#findings,
      outcomes: this.#outcomes,
      errors: [...this.results.errors],
      ...(plan !== undefined && { plan }),
    };
  }
}

/**
Validate scalar dependencies before any predicate can draw a conclusion.
*/
export function validateScalars(
  inputs: Inputs,
  requests: Readonly<Record<string, Scalars>>,
): void {
  const names = Object.keys(requests);
  if (
    Object.keys(inputs).length !== names.length ||
    names.some((name) => !Object.hasOwn(inputs, name))
  ) {
    throw new TypeError('supplied inputs differ from requests');
  }
  const snapshots = new Map<string, { digest: string; byte_length: number }>();
  for (const [name, request] of Object.entries(requests)) {
    const projection = inputs[name];
    if (
      (projection.capability !== SCALAR_CAPABILITY &&
        projection.capability !== RECORD_CAPABILITY) ||
      projection.capability !== request.capability ||
      projection.complete !== true
    ) {
      throw new TypeError(`${name}: unsupported or incomplete projection`);
    }
    const { snapshot, identity, fields } = projection;
    if (
      !/^[\da-f]{64}$/.test(identity) ||
      !/^[\da-f]{64}$/.test(snapshot.digest) ||
      !Number.isSafeInteger(snapshot.byte_length) ||
      snapshot.byte_length < 0
    ) {
      throw new TypeError('invalid projection or snapshot identity');
    }
    if (projection.source.role !== request.source) {
      throw new TypeError('input belongs to a different source role');
    }
    const previous = snapshots.get(request.source);
    if (
      previous &&
      (previous.digest !== snapshot.digest ||
        previous.byte_length !== snapshot.byte_length)
    ) {
      throw new TypeError(
        'inputs belong to different snapshots of the same source',
      );
    }
    snapshots.set(request.source, snapshot);
    let expected = { ...request.fields };
    if (projection.capability === RECORD_CAPABILITY) {
      if (projection.selector !== request.records) {
        throw new TypeError('record selector differs from request');
      }
      if (
        projection.records.length === 0 ||
        projection.records.length > MAX_RECORDS ||
        new Set(projection.records.map((row) => row.id)).size !==
          projection.records.length
      ) {
        throw new TypeError('invalid record enumeration');
      }
      expected = {};
      for (const row of projection.records) {
        if (
          Object.keys(row.fields).length !==
            Object.keys(request.fields).length ||
          Object.keys(request.fields).some(
            (alias) => !Object.hasOwn(row.fields, alias),
          )
        ) {
          throw new TypeError('record aliases differ from request');
        }
        for (const [alias, id] of Object.entries(row.fields)) {
          if (Object.hasOwn(expected, id)) {
            throw new TypeError('duplicate record field ID');
          }
          Object.defineProperty(expected, id, {
            value: request.fields[alias],
            enumerable: true,
          });
        }
      }
    }
    const aliases = new Set(fields.map((field) => field.id));
    if (
      fields.length !== Object.keys(expected).length ||
      aliases.size !== fields.length ||
      fields.some(
        (field) =>
          !Object.hasOwn(expected, field.id) ||
          expected[field.id] !== field.selector,
      )
    ) {
      throw new TypeError(`${name}: supplied selectors differ from requests`);
    }
    for (const field of fields) {
      if (
        !['missing', 'null', 'string', 'decimal', 'boolean'].includes(
          field.value.kind,
        )
      ) {
        throw new TypeError('unknown scalar state');
      }
      if ((field.value.kind === 'missing') !== (field.location === undefined)) {
        throw new TypeError(
          'missing fields have no evidence; present fields require it',
        );
      }
      if (!field.location) {
        continue;
      }
      const { start, end } = field.location.span;
      if (
        !Number.isSafeInteger(start) ||
        !Number.isSafeInteger(end) ||
        start < 0 ||
        start > end ||
        end > snapshot.byte_length
      ) {
        throw new RangeError('invalid original evidence span');
      }
    }
  }
}
