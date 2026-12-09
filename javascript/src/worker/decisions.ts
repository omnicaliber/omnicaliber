import type {
  DecisionCall,
  DecisionReply,
} from '../../../schemas/worker-protocol/typescript/worker-protocol.ts';

/**
Host-mediated decisions for a worker's existing JSON-lines transport.
*/
export class WorkerDecisions {
  private nextId = 0;
  private pending: Promise<unknown> = Promise.resolve();

  private readonly exchange: (request: DecisionCall) => Promise<DecisionReply>;

  constructor(exchange: (request: DecisionCall) => Promise<DecisionReply>) {
    this.exchange = exchange;
  }

  private async request(
    state: string,
    questions: Record<string, string>,
  ): Promise<Record<string, number>> {
    const id = String(++this.nextId);
    const reply = await this.exchange({
      operation: 'decide@1',
      id,
      state,
      questions,
    });
    if (!reply || typeof reply !== 'object' || reply.id !== id) {
      throw new Error('Model callback identity mismatch');
    }
    if (reply.error !== undefined) {
      throw new Error(reply.error);
    }
    if (!reply.result) {
      throw new Error('Missing model result');
    }
    const answers = reply.result.answers;
    if (
      !answers ||
      typeof answers !== 'object' ||
      Array.isArray(answers) ||
      Object.keys(answers).length !== Object.keys(questions).length ||
      Object.keys(questions).some(
        (key) =>
          !Object.hasOwn(answers, key) ||
          !Number.isFinite(answers[key]) ||
          answers[key] < 0 ||
          answers[key] > 1,
      )
    ) {
      throw new Error('Invalid model answers');
    }
    return answers;
  }
  /**
  Requires omnicaliber/decisions@1 in the rule manifest.
  */
  async decide<Question extends string>(
    state: string,
    questions: Record<Question, string>,
  ): Promise<Record<Question, number>> {
    const captured = { ...questions };
    const previous = this.pending;
    const { promise, resolve } = Promise.withResolvers<void>();
    this.pending = promise;
    await previous;
    try {
      return (await this.request(state, captured)) as Record<Question, number>;
    } finally {
      resolve();
    }
  }
}
