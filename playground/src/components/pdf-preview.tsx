import type {
  PDFDocumentLoadingTask,
  PDFDocumentProxy,
  RenderTask,
} from 'pdfjs-dist';
import { useEffect, useRef, useState } from 'preact/hooks';
import { openPdf } from '../live/pdf';
import type { Segment } from '../live/types';

export function PdfPreview({
  file,
  initialPage,
  segments,
}: {
  file: File;
  initialPage: number;
  segments: Segment[];
}) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const [document, setDocument] = useState<PDFDocumentProxy>();
  const [pageNumber, setPageNumber] = useState(initialPage);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  useEffect(() => {
    let isCurrent = true;
    let task: PDFDocumentLoadingTask | undefined;
    void (async () => {
      const opened = await openPdf(await file.arrayBuffer());
      if (!isCurrent) {
        void opened.destroy();
        return;
      }
      task = opened;
      const pdf = await task.promise;
      if (!isCurrent) {
        return;
      }

      setDocument(pdf);
      setPageNumber(Math.min(Math.max(1, initialPage), pdf.numPages));
    })().catch((error_) => {
      if (!isCurrent) {
        return;
      }

      setError(`Could not preview this PDF: ${String(error_)}`);
      setLoading(false);
    });
    return () => {
      isCurrent = false;
      void task?.destroy();
    };
  }, [file, initialPage]);
  useEffect(() => {
    if (!document) {
      return;
    }
    let isCurrent = true;
    let task: RenderTask | undefined;
    setLoading(true);
    setError('');
    void (async () => {
      const page = await document.getPage(pageNumber);
      const target = canvas.current;
      if (!isCurrent || !target) {
        return;
      }
      const base = page.getViewport({ scale: 1 });
      const scale = Math.min(
        1.5,
        Math.sqrt(4_000_000 / (base.width * base.height)),
      );
      const viewport = page.getViewport({ scale });
      target.width = Math.ceil(viewport.width);
      target.height = Math.ceil(viewport.height);
      task = page.render({ canvas: target, viewport });
      await task.promise;
      if (isCurrent) {
        setLoading(false);
      }
    })().catch((error_) => {
      if (!isCurrent) {
        return;
      }

      setError(`Could not render this page: ${String(error_)}`);
      setLoading(false);
    });
    return () => {
      isCurrent = false;
      task?.cancel();
    };
  }, [document, pageNumber]);
  const boxes = segments.filter(
    (segment) => segment.page === pageNumber && segment.box && segment.frame,
  );
  const frame = boxes[0]?.frame;
  return (
    <div class="pdf-preview">
      {document && (
        <div class="pdf-pagination">
          <button
            type="button"
            disabled={pageNumber <= 1 || loading}
            onClick={() => setPageNumber((value) => value - 1)}
            aria-label="Previous PDF page"
          >
            Previous
          </button>
          <span>
            Page {pageNumber} of {document.numPages}
          </span>
          <button
            type="button"
            disabled={pageNumber >= document.numPages || loading}
            onClick={() => setPageNumber((value) => value + 1)}
            aria-label="Next PDF page"
          >
            Next
          </button>
        </div>
      )}
      {loading && (
        <p role="status" class="hint">
          Loading page preview…
        </p>
      )}
      {error && <p role="alert">{error}</p>}
      <div class="page-evidence">
        <canvas
          ref={canvas}
          role="img"
          aria-label={`Original PDF page ${pageNumber}`}
          hidden={loading || Boolean(error)}
        />
        {frame && !loading && !error && (
          <svg
            viewBox={`0 0 ${frame.width} ${frame.height}`}
            role="img"
            aria-label="Page boxes supporting the selected item"
          >
            {boxes.map((segment) => (
              <rect key={segment.start} {...segment.box} />
            ))}
          </svg>
        )}
      </div>
    </div>
  );
}
