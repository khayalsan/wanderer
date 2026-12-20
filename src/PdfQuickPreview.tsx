import { useEffect, useRef, useState } from "react";
import type { PDFDocumentProxy, PDFPageProxy, RenderTask } from "pdfjs-dist";
import "./PdfQuickPreview.css";

const timeoutMs = 12_000;
const maxEdge = 3200;
const maxPixels = 4_000_000;
const passwordCodes = new Set([1, 2]); // PDF.js PasswordResponses

type DocumentView = { pdf: PDFDocumentProxy; annotations: number; close: () => void };

function openingError(cause: unknown) {
  if (cause && typeof cause === "object" && "name" in cause && cause.name === "PasswordException"
      && "code" in cause && typeof cause.code === "number" && passwordCodes.has(cause.code)) {
    return "Password-protected PDFs need your default app.";
  }
  return "This PDF couldn’t be previewed.";
}

export function PdfQuickPreview({ bytes }: { bytes: ArrayBuffer }) {
  const [document, setDocument] = useState<DocumentView | null>(null);
  const [page, setPage] = useState(1);
  const [shownPage, setShownPage] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const canvas = useRef<HTMLCanvasElement>(null);

  useEffect(() => {
    let active = true;
    let close: (() => void) | undefined;
    const timer = window.setTimeout(() => {
      active = false;
      close?.();
      setError("This PDF took too long to open.");
    }, timeoutMs);
    const load = async () => {
      try {
        const { openPdf } = await import("./pdfRenderer");
        if (!active) return;
        const session = openPdf(bytes);
        close = session.close;
        const pdf = await session.document;
        if (active) setDocument({ pdf, annotations: session.annotations, close });
      } catch (cause) {
        close?.();
        if (active) setError(openingError(cause));
      } finally {
        window.clearTimeout(timer);
      }
    };
    void load();
    return () => {
      active = false;
      window.clearTimeout(timer);
      close?.();
    };
  }, [bytes]);

  useEffect(() => {
    const element = canvas.current;
    if (!document || !element) return;
    let active = true;
    let rendering: RenderTask | undefined;
    let pdfPage: PDFPageProxy | undefined;
    const timer = window.setTimeout(() => {
      active = false;
      rendering?.cancel();
      document.close();
      setError("This PDF page took too long to render.");
    }, timeoutMs);

    const render = async () => {
      try {
        pdfPage = await document.pdf.getPage(page);
        if (!active) return;
        const original = pdfPage.getViewport({ scale: 1 });
        const { width, height } = original;
        if (!Number.isFinite(width) || !Number.isFinite(height) || width <= 0 || height <= 0) {
          throw new Error("Invalid PDF page dimensions.");
        }
        const scale = Math.min(2, maxEdge / width, maxEdge / height, Math.sqrt(maxPixels / width / height));
        const viewport = pdfPage.getViewport({ scale });
        const canvasWidth = Math.max(1, Math.floor(viewport.width));
        const canvasHeight = Math.max(1, Math.floor(viewport.height));
        if (!Number.isFinite(canvasWidth * canvasHeight) || canvasWidth > maxEdge || canvasHeight > maxEdge
            || canvasWidth * canvasHeight > maxPixels) {
          throw new Error("PDF page is too large.");
        }
        element.width = canvasWidth;
        element.height = canvasHeight;
        rendering = pdfPage.render({ canvas: element, viewport, annotationMode: document.annotations });
        await rendering.promise;
        if (active) setShownPage(page);
      } catch {
        if (active) {
          document.close();
          setError("This PDF page couldn’t be previewed.");
        }
      } finally {
        window.clearTimeout(timer);
        pdfPage?.cleanup();
      }
    };
    void render();
    return () => {
      active = false;
      window.clearTimeout(timer);
      rendering?.cancel();
      // Release the previous page's backing store when switching pages.
      element.width = 1;
      element.height = 1;
    };
  }, [document, page]);

  if (error) return <div className="quick-preview-state" role="status"><strong>Preview unavailable</strong><span>{error}</span></div>;
  if (!document) return <div className="quick-preview-state" role="status"><span className="loading-mark"/><span>Opening PDF…</span></div>;

  const turn = (offset: -1 | 1) => {
    const next = page + offset;
    if (next < 1 || next > document.pdf.numPages) return;
    setShownPage(0);
    setPage(next);
  };
  return <div className="pdf-quick-preview">
    <div className="pdf-quick-preview-controls" role="group" aria-label="PDF pages">
      <button type="button" aria-disabled={page <= 1} onClick={() => turn(-1)}>Previous page</button>
      <span role="status">Page {page} of {document.pdf.numPages}</span>
      <button type="button" aria-disabled={page >= document.pdf.numPages}
        onClick={() => turn(1)}>Next page</button>
    </div>
    <div className="pdf-quick-preview-page" tabIndex={0} role="region" aria-label="PDF page preview" aria-busy={shownPage !== page}>
      {shownPage !== page && <div className="quick-preview-state" role="status"><span className="loading-mark"/><span>Rendering page…</span></div>}
      <canvas key={page} ref={canvas} hidden={shownPage !== page} role="img" aria-label={`PDF page ${page}`}/>
    </div>
  </div>;
}
