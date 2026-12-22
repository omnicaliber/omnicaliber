import { Console } from 'node:console';
import process from 'node:process';
import { PassThrough } from 'node:stream';
import type {
  Checked,
  CheckRequest,
  Collected,
  CollectRequest,
  Compared,
  CompareRequest,
  DecisionReply,
  Enumerated,
  EnumerateRequest,
  Fetched,
  FetchRequest,
  InputCheckRequest,
  InputPlanRequest,
  InputsChecked,
  InputsPlanned,
} from '../../../schemas/worker-protocol/typescript/worker-protocol.ts';
import { Channel } from './channel.ts';
import { WorkerDecisions } from './decisions.ts';
import { Document, DocumentRule } from './document.ts';
import type { Scalars } from './fields.ts';
import { FileSetRule } from './file-sets.ts';
import { type CheckOutput, Invocation, validateScalars } from './invocation.ts';

export type Request = InputCheckRequest | InputPlanRequest;
export type SetRequest = CollectRequest | CompareRequest;
export type SourceRequest = FetchRequest | EnumerateRequest;
export type WorkerRequest = Request | CheckRequest | SetRequest | SourceRequest;
export type WorkerExport = WorkerRule | DocumentRule | FileSetRule | Fetcher;

export type ReadSource<T> = (url: string) => T | Promise<T>;

export class Fetcher {
  readonly fetch: ReadSource<Fetched>;
  readonly enumerate?: ReadSource<Enumerated>;

  constructor(callbacks: {
    fetch: ReadSource<Fetched>;
    enumerate?: ReadSource<Enumerated>;
  }) {
    this.fetch = callbacks.fetch;
    if (callbacks.enumerate) {
      this.enumerate = callbacks.enumerate;
    }
  }
}

export interface WorkerRule {
  evaluate(
    request: Request,
    decisions?: WorkerDecisions,
  ): Promise<InputsChecked | InputsPlanned>;
}

export type Check<Options> = (
  invocation: Invocation,
  options: Options,
) => CheckOutput | Promise<CheckOutput>;

export function scalarRule<Options>(definition: {
  options: (value: Record<string, unknown>) => Options;
  inputs: (options: Options) => Readonly<Record<string, Scalars>>;
  check: Check<Options>;
}): WorkerRule {
  return {
    async evaluate(request, decisions) {
      const options = definition.options(request.options);
      const declared = definition.inputs(options);
      if (request.operation === 'plan-inputs@1') {
        const requests = Object.keys(declared)
          .toSorted((left, right) => {
            if (left === right) {
              return 0;
            }
            return left < right ? -1 : 1;
          })
          .map((name) => {
            const projection = declared[name];
            if (
              !request.sources[projection.source]?.capabilities.includes(
                projection.capability,
              )
            ) {
              throw new TypeError(
                'this rule requires structured scalar fields',
              );
            }
            return {
              name,
              source: projection.source,
              capability: projection.capability,
              ...(projection.records !== undefined && {
                records: projection.records,
              }),
              fields: { ...projection.fields },
            };
          });
        if (requests.length === 0) {
          throw new TypeError('a scalar rule must request at least one input');
        }
        return {
          request_identity: request.request_identity,
          requests: requests as InputsPlanned['requests'],
        };
      }
      validateScalars(request.inputs, declared);
      const invocation = new Invocation(request.inputs, decisions);
      return invocation.evaluate(
        () => definition.check(invocation, options),
        request.plan,
      );
    },
  };
}

export function inputRule<Options>(definition: {
  options: (value: Record<string, unknown>) => Options;
  check: Check<Options>;
}): WorkerRule {
  return {
    async evaluate(request, decisions) {
      if (request.operation !== 'check-inputs@1') {
        throw new TypeError('fixed input rules require check-inputs@1');
      }
      const options = definition.options(request.options);
      const invocation = new Invocation(request.inputs, decisions);
      return invocation.evaluate(
        () => definition.check(invocation, options),
        request.plan,
      );
    },
  };
}

const PROTOCOL = 2;

export interface WorkerResponse {
  protocol: typeof PROTOCOL;
  request: number;
  export: string;
  id: string;
  version: string;
  result?:
    | Checked
    | Collected
    | Compared
    | Fetched
    | Enumerated
    | InputsChecked
    | InputsPlanned;
  error?: string;
}

export class Worker {
  readonly #identity: string;
  readonly #version: string;
  readonly #rules: Readonly<Record<string, WorkerExport>>;

  constructor(
    identity: string,
    version: string,
    rules: Record<string, WorkerExport>,
  ) {
    this.#identity = identity;
    this.#version = version;
    this.#rules = Object.freeze({ ...rules });
  }

  #rule(name: string): WorkerExport {
    if (!Object.hasOwn(this.#rules, name)) {
      throw new RangeError('unknown rule export');
    }
    return this.#rules[name];
  }

  async #check(
    document: Document,
    check: CheckRequest['checks'][number],
  ): Promise<Checked> {
    const rule = this.#rule(check.export);
    if (!(rule instanceof DocumentRule)) {
      throw new TypeError('only document rules support check');
    }
    return rule.evaluate(document, check.options);
  }

  async #compareFiles(request: SetRequest): Promise<Collected | Compared> {
    const rule = this.#rule(request.export);
    if (!(rule instanceof FileSetRule)) {
      throw new TypeError(`only file-set rules support ${request.operation}`);
    }
    return rule.evaluate(request);
  }

  /**
  Return the result of a request for one export.
  */
  handle(request: FetchRequest): Promise<Fetched>;
  handle(request: EnumerateRequest): Promise<Enumerated>;
  handle(
    request: Request,
    decisions?: WorkerDecisions,
  ): Promise<InputsChecked | InputsPlanned>;
  handle(
    request: Request | SourceRequest,
    decisions?: WorkerDecisions,
  ): Promise<InputsChecked | InputsPlanned | Fetched | Enumerated>;
  async handle(
    request: Request | SourceRequest,
    decisions?: WorkerDecisions,
  ): Promise<InputsChecked | InputsPlanned | Fetched | Enumerated> {
    if (request.operation === 'fetch' || request.operation === 'enumerate') {
      const source = this.#rule(request.export);
      if (!('fetch' in source)) {
        throw new TypeError('source operations require a fetcher');
      }
      const callback: ReadSource<Fetched | Enumerated> | undefined =
        source[request.operation];
      if (!callback) {
        throw new TypeError('fetcher does not support enumeration');
      }
      try {
        return await callback.call(source, request.url);
      } catch {
        // Service errors can contain credentials or private response bodies.
        throw new Error(`source ${request.operation} failed`);
      }
    }
    if (!['plan-inputs@1', 'check-inputs@1'].includes(request.operation)) {
      throw new TypeError('unsupported worker operation');
    }
    const rule = this.#rule(request.export);
    if ('fetch' in rule) {
      throw new TypeError('fetchers require fetch or enumerate');
    }
    if (rule instanceof DocumentRule) {
      throw new TypeError('document rules require check');
    }
    if (rule instanceof FileSetRule) {
      throw new TypeError('file-set rules require collect and compare');
    }
    return rule.evaluate(request, decisions);
  }

  /**
  Yield each export's response as soon as it's ready. An exception fails only the
  export that raised it.
  */
  async *respond(
    request: WorkerRequest,
    decisions?: WorkerDecisions,
  ): AsyncGenerator<WorkerResponse> {
    const work: {
      export: string;
      evaluate: () => Promise<NonNullable<WorkerResponse['result']>>;
    }[] = [];
    if (request.operation === 'check') {
      const document = new Document(request);
      for (const check of request.checks) {
        work.push({
          export: check.export,
          evaluate: () => this.#check(document, check),
        });
      }
    } else if (
      request.operation === 'collect' ||
      request.operation === 'compare'
    ) {
      work.push({
        export: request.export,
        evaluate: () => this.#compareFiles(request),
      });
    } else {
      work.push({
        export: request.export,
        evaluate: () => this.handle(request, decisions),
      });
    }
    for (const { export: name, evaluate } of work) {
      const response = {
        protocol: PROTOCOL,
        request: request.request,
        export: name,
        id: this.#identity,
        version: this.#version,
      } as const;
      try {
        if (request.protocol !== PROTOCOL) {
          throw new TypeError('unsupported protocol');
        }
        const result = await evaluate();
        yield { ...response, result };
      } catch (error) {
        yield {
          ...response,
          error: error instanceof Error ? error.message : String(error),
        };
      }
    }
  }

  /**
  Answer the host's requests until it closes standard input. One process checks
  many files, so a module-level cache saves work. A rule must give the same
  findings whatever it checked before.
  */
  async serve(): Promise<void> {
    // A rule's output goes to standard error, so it can't break the messages. In
    // Bun, `console` doesn't write through `process.stdout`.
    const send = process.stdout.write.bind(process.stdout);
    const restoreConsole = { ...console };
    process.stdout.write = process.stderr.write.bind(process.stderr);
    Object.assign(console, new Console(process.stderr, process.stderr));
    // Bun loses a small input file when it iterates over `process.stdin` after the
    // event loop has run, such as while a rule's modules load.
    const input = process.stdin.pipe(new PassThrough());
    const channel = new Channel(input, (message) => {
      send(message);
    });
    const decisions = new WorkerDecisions(async (message) => {
      channel.write(message);
      const reply = await channel.read();
      if (reply === undefined) {
        throw new Error('host closed the worker channel');
      }
      return reply as DecisionReply;
    });
    try {
      for (
        let request = await channel.read();
        request !== undefined;
        request = await channel.read()
      ) {
        for await (const response of this.respond(
          request as WorkerRequest,
          decisions,
        )) {
          channel.write(response);
        }
      }
    } finally {
      process.stdout.write = send;
      Object.assign(console, restoreConsole);
      await channel.close();
      process.stdin.pause();
    }
  }
}
