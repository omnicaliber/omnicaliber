import type { Extraction, Request, Response, Result } from './types';

const models = {
  audio: {
    id: 'Xenova/whisper-tiny.en',
    revision: '79fb389fc764e7c395bd330e9531d9d32ada7049',
  },
  chart: {
    id: 'Xenova/mobileclip_s0',
    revision: '757d59c9c6870a76a4b0306f05f5061bca15c39f',
  },
  compare: {
    id: 'Xenova/mobilebert-uncased-mnli',
    revision: '8b0ea66ab7b190bba77418ba03b67d69cfc9a1ee',
  },
} as const;
const send = (response: Response) => globalThis.postMessage(response);

async function run(request: Request, assetBase: string): Promise<Result> {
  const {
    env,
    pipeline,
    AutoTokenizer,
    AutoModelForSequenceClassification,
    RawImage,
    AutoProcessor,
    CLIPTextModelWithProjection,
    CLIPVisionModelWithProjection,
  } = await import('@huggingface/transformers');
  env.allowLocalModels = false;
  const wasm = env.backends.onnx.wasm;
  if (wasm) {
    wasm.numThreads = 1;
    wasm.proxy = false;
    wasm.wasmPaths = {
      mjs: `${assetBase}ort-wasm-simd-threaded.asyncify.mjs`,
      wasm: `${assetBase}ort-wasm-simd-threaded.asyncify.wasm`,
    };
  }
  const model = models[request.task];
  const options = {
    revision: model.revision,
    dtype: 'q8' as const,
    device: 'wasm' as const,
    progress_callback: (event: {
      status: string;
      progress?: number;
      file?: string;
    }) => {
      send({
        progress:
          event.progress === undefined
            ? `${event.status}: ${event.file ?? model.id}`
            : `Downloading ${event.file ?? 'model'}: ${Math.round(event.progress)}%`,
      });
    },
  };
  if (request.task === 'audio') {
    const transcriber = await pipeline(
      'automatic-speech-recognition',
      model.id,
      options,
    );
    send({ progress: 'Transcribing locally…' });
    const output = await transcriber(request.samples, {
      return_timestamps: true,
    });
    const result = Array.isArray(output) ? output[0] : output;
    const extraction: Extraction = { text: '', segments: [], omissions: [] };
    const chunks = result.chunks ?? [];
    for (const chunk of chunks) {
      const start = extraction.text.length;
      extraction.text += chunk.text;
      const [from, to] = chunk.timestamp;
      const isValid =
        from !== null &&
        to !== null &&
        Number.isFinite(from) &&
        Number.isFinite(to) &&
        from >= 0 &&
        to >= from &&
        to <= request.samples.length / 16_000 + 0.1;
      extraction.segments.push({
        start,
        end: extraction.text.length,
        label: isValid
          ? `${from.toFixed(1)}–${to.toFixed(1)} seconds`
          : 'Transcript segment; time unavailable',
        derivations: ['audio-transcript'],
        ...(isValid && { time: [from, to] as [number, number] }),
      });
      if (!isValid) {
        extraction.omissions.push(
          'A transcript segment has no usable time interval.',
        );
      }
    }
    if (!extraction.text) {
      extraction.text = result.text;
      extraction.omissions.push('No timed transcript segments were returned.');
    }
    await transcriber.dispose();
    return {
      extraction,
      model: `${model.id}@${model.revision}`,
    };
  }
  if (request.task === 'chart') {
    const tokenizer = await AutoTokenizer.from_pretrained(model.id, options);
    const processor = await AutoProcessor.from_pretrained(model.id, options);
    const textModel = await CLIPTextModelWithProjection.from_pretrained(
      model.id,
      options,
    );
    const visionModel = await CLIPVisionModelWithProjection.from_pretrained(
      model.id,
      options,
    );
    send({ progress: 'Classifying pixels locally…' });
    const labels = [
      'a pie chart',
      'a bar chart',
      'a line chart',
      'a photograph',
      'a page of text',
    ];
    const image = new RawImage(
      request.pixels,
      request.width,
      request.height,
      4,
    );
    const textOutput = await textModel(
      await tokenizer(labels, { padding: 'max_length', truncation: true }),
    );
    const visionOutput = await visionModel(await processor(image));
    const textVectors = textOutput.text_embeds
      .normalize()
      .tolist() as number[][];
    const imageVector = (
      visionOutput.image_embeds.normalize().tolist() as number[][]
    )[0];
    const logits = textVectors.map(
      (vector) =>
        100 *
        vector.reduce(
          (sum, value, index) => sum + value * imageVector[index],
          0,
        ),
    );
    const maximum = Math.max(...logits);
    const exponents = logits.map((value) => Math.exp(value - maximum));
    const total = exponents.reduce((sum, value) => sum + value, 0);
    const scores = labels.map((label, index) => ({
      label,
      score: exponents[index] / total,
    }));
    if (scores.some((score) => !Number.isFinite(score.score))) {
      throw new Error('The image model returned invalid scores.');
    }
    await textModel.dispose();
    await visionModel.dispose();
    return { scores, model: `${model.id}@${model.revision}` };
  }
  const tokenizer = await AutoTokenizer.from_pretrained(model.id, options);
  const classifier = await AutoModelForSequenceClassification.from_pretrained(
    model.id,
    options,
  );
  send({ progress: 'Comparing the two passages locally…' });
  const inputs = await tokenizer(request.reference, {
    text_pair: request.statement,
    truncation: false,
  });
  if ((inputs.input_ids.dims.at(-1) ?? 0) > 512) {
    throw new Error(
      'The passages exceed this model’s 512-token limit. Shorten them and retry.',
    );
  }
  const output = await classifier(inputs);
  const logits = Array.from(output.logits.data, Number);
  if (logits.length !== 3 || logits.some((value) => !Number.isFinite(value))) {
    throw new Error('The model returned invalid classification scores.');
  }
  const max = Math.max(...logits);
  const exponents = logits.map((value) => Math.exp(value - max));
  const total = exponents.reduce((sum, value) => sum + value, 0);
  const scores = exponents.map((value, index) => ({
    label: ['ENTAILMENT', 'NEUTRAL', 'CONTRADICTION'][index],
    score: value / total,
  }));
  await classifier.dispose();
  return { scores, model: `${model.id}@${model.revision}` };
}

globalThis.addEventListener(
  'message',
  async ({ data }: MessageEvent<{ request: Request; assetBase: string }>) => {
    const started = performance.now();
    try {
      send({
        result: {
          ...(await run(data.request, data.assetBase)),
          elapsed: performance.now() - started,
        },
      });
    } catch (error) {
      let message = 'Local analysis failed. Try a smaller input or reload.';
      if (typeof error === 'string') {
        message = error;
      } else if (error instanceof Error) {
        message = error.message;
      }
      send({ error: message });
    }
  },
);
