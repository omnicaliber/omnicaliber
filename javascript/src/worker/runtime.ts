import process from 'node:process';
import { createInterface } from 'node:readline';
import type {
  DecisionReply,
  InputCheckRequest,
  InputPlanRequest,
  InputsChecked,
  InputsPlanned,
} from '../../../schemas/worker-protocol/typescript/worker-protocol.ts';
import { WorkerDecisions } from './decisions.ts';
import type { Scalars } from './fields.ts';
import { type CheckOutput, Invocation, validateScalars } from './invocation.ts';

export type Request = InputCheckRequest | InputPlanRequest;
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

export class Worker {
  readonly #identity: string;
  readonly #version: string;
  readonly #rules: Readonly<Record<string, WorkerRule>>;

  constructor(
    identity: string,
    version: string,
    rules: Record<string, WorkerRule>,
  ) {
    this.#identity = identity;
    this.#version = version;
    this.#rules = Object.freeze({ ...rules });
  }

  async handle(
    request: Request,
    decisions?: WorkerDecisions,
  ): Promise<InputsChecked | InputsPlanned> {
    if (
      request.protocol !== 1 ||
      !['plan-inputs@1', 'check-inputs@1'].includes(request.operation)
    ) {
      throw new TypeError('unsupported worker operation or protocol');
    }
    if (!Object.hasOwn(this.#rules, request.export)) {
      throw new RangeError('unknown rule export');
    }
    return this.#rules[request.export].evaluate(request, decisions);
  }

  /**
  Serve one invocation, sharing its JSON-lines channel with sequential decisions.
  */
  async serve(): Promise<void> {
    const lines = createInterface({ input: process.stdin, terminal: false });
    const iterator = lines[Symbol.asyncIterator]();
    const read = async (): Promise<unknown> => {
      const line = await iterator.next();
      if (line.done) {
        throw new Error('host closed the worker channel');
      }
      return JSON.parse(line.value);
    };
    const response = {
      protocol: 1,
      id: this.#identity,
      version: this.#version,
    };
    try {
      const request = await read();
      const decisions = new WorkerDecisions(async (message) => {
        process.stdout.write(`${JSON.stringify(message)}\n`);
        return (await read()) as DecisionReply;
      });
      const result = await this.handle(request as Request, decisions);
      process.stdout.write(`${JSON.stringify({ ...response, result })}\n`);
    } catch (error) {
      process.stdout.write(
        `${JSON.stringify({ ...response, error: error instanceof Error ? error.message : String(error) })}\n`,
      );
    } finally {
      lines.close();
    }
  }
}
