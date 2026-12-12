import type { PDFPageProxy } from 'pdfjs-dist';
import type { Page as OcrPage } from 'tesseract.js';
import { openRecognizer, type Recognizer } from './ocr';
import { openPdf } from './pdf';
import type { Extraction, Segment } from './types';

export async function recognize(
  file: File,
  signal: AbortSignal,
  progress: (message: string) => void,
): Promise<Extraction> {
  signal.throwIfAborted();
  const image = await createImageBitmap(file);
  const { width, height } = image;
  image.close();
  if (width * height > 16_000_000) {
    throw new Error('Choose an image with at most 16 million pixels.');
  }
  const recognizer = await openRecognizer(signal, progress);
  let data: OcrPage;
  try {
    data = await recognizer.recognize(file);
  } finally {
    recognizer.close();
  }
  const result: Extraction = {
    text: '',
    segments: [],
    omissions: [],
    width,
    height,
  };
  appendWords(result, data, { width, height }, (word) => ({
    label: `OCR word: ${word}`,
    derivations: ['image-ocr'],
  }));
  if (!result.text.trim()) {
    result.omissions.push(
      'OCR recognized no words. No image text could be checked.',
    );
  }
  return result;
}

// Append recognized lines to the extraction and map each word to its box.
function appendWords(
  result: Extraction,
  data: OcrPage,
  { width, height }: { width: number; height: number },
  origin: (word: string) => Omit<Segment, 'start' | 'end'>,
) {
  const first = result.text.length;
  const blocks = data.blocks ?? [];
  for (const block of blocks) {
    for (const paragraph of block.paragraphs) {
      for (const line of paragraph.lines) {
        if (result.text.length > first) {
          result.text += '\n';
        }
        for (const [index, word] of line.words.entries()) {
          if (index > 0) {
            result.text += ' ';
          }
          const start = result.text.length;
          result.text += word.text;
          const { x0, y0, x1, y1 } = word.bbox;
          const isValid =
            [x0, y0, x1, y1].every((value) => Number.isFinite(value)) &&
            x0 >= 0 &&
            y0 >= 0 &&
            x1 > x0 &&
            y1 > y0 &&
            x1 <= width &&
            y1 <= height;
          const segment: Segment = {
            ...origin(word.text),
            start,
            end: result.text.length,
          };
          if (isValid) {
            segment.box = { x: x0, y: y0, width: x1 - x0, height: y1 - y0 };
          } else {
            result.omissions.push('An OCR word has no valid image rectangle.');
          }
          if (Number.isFinite(word.confidence)) {
            segment.confidence = word.confidence;
          }
          result.segments.push(segment);
        }
      }
    }
  }
  if (result.text.slice(first).trim() || !data.text.trim()) {
    return;
  }
  const start = result.text.length;
  result.text += data.text;
  result.segments.push({
    ...origin('location unavailable'),
    start,
    end: result.text.length,
  });
  result.omissions.push(
    'OCR returned text without word boxes. Image locations are unavailable.',
  );
}

// Match the CLI's `pdf-rendered-pages` size: 1,568 pixels on the long side.
const renderedPageSize = 1568;

async function renderPage(page: PDFPageProxy) {
  const base = page.getViewport({ scale: 1 });
  const viewport = page.getViewport({
    scale: renderedPageSize / Math.max(base.width, base.height),
  });
  const canvas = document.createElement('canvas');
  canvas.width = Math.ceil(viewport.width);
  canvas.height = Math.ceil(viewport.height);
  await page.render({ canvas, viewport }).promise;
  const image = await new Promise<Blob>((resolve, reject) =>
    canvas.toBlob(
      (value) =>
        value ? resolve(value) : reject(new Error('could not encode the page')),
      'image/png',
    ),
  );
  return { image, width: canvas.width, height: canvas.height };
}

export async function extractDocument(
  file: File,
  signal: AbortSignal,
  progress: (message: string) => void,
): Promise<Extraction> {
  const bytes = await file.arrayBuffer();
  signal.throwIfAborted();
  if (file.name.toLowerCase().endsWith('.docx')) {
    const mammoth = await import('mammoth');
    const output = await mammoth.extractRawText({ arrayBuffer: bytes });
    signal.throwIfAborted();
    return {
      text: output.value,
      segments: output.value
        ? [
            {
              start: 0,
              end: output.value.length,
              label: 'DOCX extracted text; original node locations unavailable',
              derivations: ['docx-text'],
            },
          ]
        : [],
      omissions: [
        'DOCX scope: extracted text only. Layout, images, revisions, and original node mappings are not inspected.',
        ...output.messages.map((message) => message.message),
        ...(output.value.trim() ? [] : ['The document produced no text.']),
      ],
    };
  }
  if (!file.name.toLowerCase().endsWith('.pdf')) {
    throw new Error('Choose a PDF or DOCX file.');
  }
  const task = await openPdf(bytes);
  const cancel = () => {
    void task.destroy();
  };
  signal.addEventListener('abort', cancel, { once: true });
  let recognizer: Recognizer | undefined;
  try {
    signal.throwIfAborted();
    const pdf = await task.promise;
    const result: Extraction = {
      text: '',
      segments: [],
      omissions: [
        'PDF scope: native text, and OCR of pages that have no native text. Images on other pages, visual layout defects, annotations, and redaction safety are not evaluated.',
      ],
      failures: [],
    };
    const count = Math.min(pdf.numPages, 10);
    if (pdf.numPages > count) {
      result.omissions.push(
        `Only the first ${count} of ${pdf.numPages} pages were inspected.`,
      );
    }
    for (let number = 1; number <= count; number++) {
      signal.throwIfAborted();
      progress(`Extracting PDF page ${number} of ${count}…`);
      try {
        const page = await pdf.getPage(number);
        const content = await page.getTextContent();
        let words = 0;
        for (const item of content.items) {
          if (!('str' in item) || !item.str) {
            continue;
          }
          if (item.str.trim()) {
            words++;
          }
          const start = result.text.length;
          result.text += item.str;
          result.segments.push({
            start,
            end: result.text.length,
            label: `PDF page ${number}: extracted text run`,
            page: number,
            derivations: ['pdf-text'],
          });
          result.text += item.hasEOL ? '\n' : ' ';
        }
        if (!words) {
          progress(`Reading PDF page ${number} of ${count} with OCR…`);
          const { image, width, height } = await renderPage(page);
          signal.throwIfAborted();
          recognizer ??= await openRecognizer(signal, progress);
          const start = result.text.length;
          appendWords(
            result,
            await recognizer.recognize(image),
            { width, height },
            (word) => ({
              label: `PDF page ${number}: OCR word: ${word}`,
              page: number,
              frame: { width, height },
              derivations: ['pdf-rendered-pages', 'image-ocr'],
            }),
          );
          result.omissions.push(
            result.text.slice(start).trim()
              ? `Page ${number} has no native text. Its text comes from OCR of the rendered page.`
              : `Page ${number} has no native text, and OCR recognized no words. None of its content was checked.`,
          );
        }
        result.text += '\n\n';
      } catch (error) {
        signal.throwIfAborted();
        // A failed OCR worker can't read the next page.
        recognizer?.close();
        recognizer = undefined;
        result.failures?.push(
          `Page ${number} extraction failed: ${error instanceof Error ? error.message : String(error)}`,
        );
      }
    }
    return result;
  } finally {
    signal.removeEventListener('abort', cancel);
    recognizer?.close();
    await task.destroy();
  }
}

export async function audioSamples(
  file: File,
  signal: AbortSignal,
): Promise<Float32Array> {
  const context = new AudioContext();
  try {
    const decoded = await context.decodeAudioData(await file.arrayBuffer());
    signal.throwIfAborted();
    if (decoded.duration > 30) {
      throw new Error('Choose an audio clip of 30 seconds or less.');
    }
    if (decoded.duration <= 0) {
      throw new Error('The recording has no audio samples.');
    }
    const offline = new OfflineAudioContext(
      1,
      Math.ceil(decoded.duration * 16_000),
      16_000,
    );
    const source = offline.createBufferSource();
    source.buffer = decoded;
    source.connect(offline.destination);
    source.start();
    const rendered = await offline.startRendering();
    signal.throwIfAborted();
    return rendered.getChannelData(0);
  } finally {
    await context.close();
  }
}

export async function imagePixels(file: File) {
  const image = await createImageBitmap(file);
  try {
    if (image.width * image.height > 16_000_000) {
      throw new Error('Choose an image with at most 16 million pixels.');
    }
    const scale = Math.min(1, 1024 / Math.max(image.width, image.height));
    const width = Math.max(1, Math.round(image.width * scale));
    const height = Math.max(1, Math.round(image.height * scale));
    const canvas = document.createElement('canvas');
    canvas.width = width;
    canvas.height = height;
    const context = canvas.getContext('2d');
    if (!context) {
      throw new Error('Image decoding is unavailable in this browser.');
    }
    context.drawImage(image, 0, 0, width, height);
    return {
      pixels: context.getImageData(0, 0, width, height).data,
      width,
      height,
    };
  } finally {
    image.close();
  }
}

export async function sampleImage(isBrand = false): Promise<File> {
  const canvas = document.createElement('canvas');
  canvas.width = 1200;
  canvas.height = 240;
  const context = canvas.getContext('2d');
  if (!context) {
    throw new Error('Canvas is unavailable. Open an image file instead.');
  }
  context.fillStyle = 'white';
  context.fillRect(0, 0, 1200, 240);
  context.fillStyle = 'black';
  context.font = '28px sans-serif';
  context.fillText(
    isBrand
      ? 'Acme guarantees instant results for every customer.'
      : 'This sentence repeats enough words to deserve another look.',
    30,
    70,
  );
  context.fillText(
    isBrand
      ? 'Join our blacklist and unlock the best deal ever.'
      : 'This sentence repeats enough words to deserve another look.',
    30,
    130,
  );
  const blob = await new Promise<Blob>((resolve, reject) =>
    canvas.toBlob(
      (value) =>
        value
          ? resolve(value)
          : reject(new Error('Could not create sample image.')),
      'image/png',
    ),
  );
  return new File([blob], isBrand ? 'brand-ad.png' : 'repeated-prose.png', {
    type: 'image/png',
  });
}
