import type { DecisionTransport } from './types';

export type Availability =
  | 'available'
  | 'downloadable'
  | 'downloading'
  | 'unavailable';
interface Question {
  id: string;
  prompt: string;
  type: 'boolean' | 'score' | 'choice';
  options?: { label: string; description?: string }[];
}
interface Decision {
  probabilities: Record<string, number>;
}
interface Session {
  decide(
    input: string,
    options: { signal: AbortSignal },
  ): Promise<Record<string, Decision>>;
  destroy(): void;
}
interface DecisionModelAPI {
  availability(): Promise<Availability>;
  create(options: {
    questions: Question[];
    signal: AbortSignal;
    monitor?: (monitor: EventTarget) => void;
  }): Promise<Session>;
}
interface WireQuestion {
  type: 'noul' | 'score' | 'choice';
  instructions: string;
  criteria?: string[] | Record<string, string | null>;
}
interface Request {
  state: unknown;
  questions: Record<string, WireQuestion>;
}
export const chromeModel = 'chrome/decisions-api';
export function decisionModel(): DecisionModelAPI | undefined {
  return (
    globalThis as typeof globalThis & { DecisionModel?: DecisionModelAPI }
  ).DecisionModel;
}

export async function chromeAvailability(): Promise<Availability> {
  const api = decisionModel();
  if (!api) {
    return 'unavailable';
  }
  const value = await api.availability();
  if (
    !['available', 'downloadable', 'downloading', 'unavailable'].includes(value)
  ) {
    throw new Error('Chrome returned an unknown model availability state.');
  }
  return value;
}

export async function prepareChrome(
  signal: AbortSignal,
  progress: (value: string) => void,
) {
  const api = decisionModel();
  if (!api) {
    throw new Error('Chrome Decisions API is not enabled.');
  }
  // Creation starts inside the button gesture; availability checks never download.
  const session = await api.create({
    questions: [
      {
        id: 'ready',
        type: 'boolean',
        prompt: 'Does the text contain a claim?',
      },
    ],
    signal,
    monitor: (monitor) =>
      monitor.addEventListener('downloadprogress', (event) => {
        const { loaded, total } = event as ProgressEvent;
        progress(
          total > 0
            ? `Downloading model: ${Math.round((100 * loaded) / total)}%`
            : 'Downloading model…',
        );
      }),
  });
  session.destroy();
  signal.throwIfAborted();
}

function question(id: string, wire: WireQuestion): Question {
  const common = { id, prompt: wire.instructions };
  if (wire.type === 'noul') {
    return { ...common, type: 'boolean' };
  }
  if (wire.type === 'score') {
    if (!Array.isArray(wire.criteria) || wire.criteria.length !== 2) {
      throw new Error(
        'Chrome score conversion requires the shared minimum/maximum rubric.',
      );
    }
    return {
      ...common,
      type: 'score',
      options: wire.criteria.map((description, index) => ({
        label: String(index),
        description,
      })),
    };
  }
  if (
    wire.type === 'choice' &&
    wire.criteria &&
    !Array.isArray(wire.criteria)
  ) {
    const options = Object.entries(wire.criteria).map(
      ([label, description]) => ({
        label,
        ...(description && { description }),
      }),
    );
    if (options.length >= 2 && options.length <= 26) {
      return { ...common, type: 'choice', options };
    }
  }
  throw new Error('This question is not supported by Chrome Decisions API.');
}

function answer(schema: Question, result: Decision | undefined) {
  const labels = schema.options?.map((option) => option.label) ?? [
    'true',
    'false',
  ];
  const probabilities = result?.probabilities;
  if (
    !probabilities ||
    Object.keys(probabilities).length !== labels.length ||
    labels.some(
      (label) =>
        !Number.isFinite(probabilities[label]) ||
        probabilities[label] < 0 ||
        probabilities[label] > 1,
    ) ||
    Math.abs(labels.reduce((sum, label) => sum + probabilities[label], 0) - 1) >
      0.001
  ) {
    throw new Error(`Chrome returned invalid probabilities for ${schema.id}.`);
  }
  if (schema.type === 'boolean') {
    return { type: 'noul', noul: probabilities.true };
  }
  // Explicit numeric endpoints keep the shared 0–1 score independent of API scale defaults.
  if (schema.type === 'score') {
    return { type: 'score', score: probabilities['1'] };
  }
  return { type: 'choice', probabilities };
}

async function evaluate(body: unknown, signal: AbortSignal) {
  const api = decisionModel();
  if (!api) {
    throw new Error('Chrome Decisions API is no longer available.');
  }
  const request = body as Request;
  const questions = Object.entries(request.questions).map(([id, wire]) =>
    question(id, wire),
  );
  const answers: Record<string, unknown> = {};
  for (let offset = 0; offset < questions.length; offset += 16) {
    signal.throwIfAborted();
    const batch = questions.slice(offset, offset + 16);
    const session = await api.create({ questions: batch, signal });
    const abort = () => session.destroy();
    signal.addEventListener('abort', abort, { once: true });
    try {
      signal.throwIfAborted();
      const result = await session.decide(JSON.stringify(request.state), {
        signal,
      });
      signal.throwIfAborted();
      for (const schema of batch) {
        answers[schema.id] = answer(schema, result[schema.id]);
      }
    } finally {
      signal.removeEventListener('abort', abort);
      session.destroy();
    }
  }
  return JSON.stringify({ answers });
}

export function chromeTransport(
  signal: AbortSignal,
  onError: (error: string) => void,
): DecisionTransport {
  return (body) => {
    const controller = new AbortController();
    const abort = () => controller.abort();
    signal.addEventListener('abort', abort, { once: true });
    if (signal.aborted) {
      abort();
    }
    const response = (async () => {
      try {
        const value = await evaluate(body, controller.signal);
        return {
          head: { status: 200, retry_after: null },
          body: async () => value,
        };
      } catch (error) {
        if (!controller.signal.aborted) {
          onError(
            `Chrome Decisions API: ${error instanceof Error ? error.message : String(error)}`,
          );
        }
        throw error;
      } finally {
        signal.removeEventListener('abort', abort);
      }
    })();
    return { cancel: abort, response };
  };
}
