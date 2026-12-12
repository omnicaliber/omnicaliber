import type { PDFDocumentLoadingTask } from 'pdfjs-dist';

// Scanned pages often use JBIG2 or JPEG 2000. PDF.js leaves those images blank
// unless it can load its decoders, so every caller opens files here.
export async function openPdf(
  data: ArrayBuffer,
): Promise<PDFDocumentLoadingTask> {
  const [pdfjs, worker] = await Promise.all([
    import('pdfjs-dist'),
    import('pdfjs-dist/build/pdf.worker.min.mjs?url'),
  ]);
  pdfjs.GlobalWorkerOptions.workerSrc = worker.default;
  return pdfjs.getDocument({
    data,
    useSystemFonts: true,
    wasmUrl: new URL('runtime/pdfjs/', document.baseURI).href,
  });
}
