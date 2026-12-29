import * as pdfjs from "pdfjs-dist";
import { EventBus, PDFLinkService, PDFViewer } from "pdfjs-dist/web/pdf_viewer.mjs";

const asset = (path) => new URL(`./pdfjs/${path}`, import.meta.url).href;
// PDF.js tries a worker first and runs the same file on this thread when the sandbox refuses one.
pdfjs.GlobalWorkerOptions.workerSrc = asset("pdf.worker.mjs");

export async function createViewer(container) {
  const eventBus = new EventBus();
  const linkService = new PDFLinkService({ eventBus });
  const viewer = new PDFViewer({ container, eventBus, linkService });
  linkService.setViewer(viewer);
  eventBus.on("pagesinit", () => (viewer.currentScaleValue = "page-width"));
  return {
    async show(bytes) {
      const pdf = await pdfjs.getDocument({
        data: bytes,
        cMapUrl: asset("cmaps/"),
        standardFontDataUrl: asset("standard_fonts/"),
        wasmUrl: asset("wasm/"),
        iccUrl: asset("iccs/"),
      }).promise;
      viewer.setDocument(pdf);
      linkService.setDocument(pdf);
    },
  };
}
