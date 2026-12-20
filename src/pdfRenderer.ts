// Loaded only when displaying a PDF. Use a dedicated local worker: no generic
// viewer, sandbox, annotation layer, attachment handlers, or document URLs.
import { AnnotationMode, getDocument, PDFWorker } from "pdfjs-dist/legacy/build/pdf.mjs";
import workerUrl from "pdfjs-dist/legacy/build/pdf.worker.min.mjs?url";

export function openPdf(bytes: ArrayBuffer) {
  const port = new Worker(workerUrl, { type: "module", name: "Wanderer PDF preview" });
  let worker: ReturnType<typeof PDFWorker.create> | undefined;
  try {
    worker = PDFWorker.create({ port });
    const task = getDocument({
      // PDF.js transfers the buffer to its worker. Keep React's immutable
      // snapshot intact for a new effect/worker, including under Strict Mode.
      data: new Uint8Array(bytes.slice(0)),
      worker,
      disableRange: true,
      disableStream: true,
      disableAutoFetch: true,
      enableXfa: false,
      useWasm: false,
      useWorkerFetch: false,
      disableWorkerRendering: true,
      isOffscreenCanvasSupported: false,
      isImageDecoderSupported: false,
      maxImageSize: 16_000_000,
      canvasMaxAreaInBytes: 16_000_000,
      stopAtErrors: true,
    });
    let rejectWorker!: (reason: Error) => void;
    const workerFailed = new Promise<never>((_, reject) => { rejectWorker = reject; });
    // Mark handled even if a worker fails between page requests.
    void workerFailed.catch(() => {});
    port.addEventListener("error", () => rejectWorker(new Error("PDF preview worker is unavailable.")), { once: true });

    let closed = false;
    return {
      document: Promise.race([task.promise, workerFailed]),
      annotations: AnnotationMode.DISABLE,
      close() {
        if (closed) return;
        closed = true;
        rejectWorker(new Error("PDF preview closed."));
        // Give PDF.js time to release pending document resources, but don't
        // leave a stuck worker running after navigation or a preview timeout.
        const terminate = () => { worker?.destroy(); port.terminate(); };
        const force = window.setTimeout(terminate, 250);
        void task.destroy().catch(() => {}).finally(() => { window.clearTimeout(force); terminate(); });
      },
    };
  } catch (error) {
    worker?.destroy();
    port.terminate();
    throw error;
  }
}
