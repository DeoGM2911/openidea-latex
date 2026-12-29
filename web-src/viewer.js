import * as pdfjs from "pdfjs-dist";
import { EventBus, PDFLinkService, PDFViewer } from "pdfjs-dist/web/pdf_viewer.mjs";
import { restore } from "./logic.js";

const asset = (path) => new URL(`./pdfjs/${path}`, import.meta.url).href;
// PDF.js tries a worker first and runs the same file on this thread when the sandbox refuses one.
pdfjs.GlobalWorkerOptions.workerSrc = asset("pdf.worker.mjs");

/** A page that never finishes drawing must not keep the new document hidden. */
const LONGEST_WAIT = 4000;

/** Shows PDFs inside `host`. A new document replaces the old one only once it is drawn. */
export function createViewer(host) {
  let current = null;
  let newest = 0;
  const listeners = [];
  const changed = () => listeners.forEach((listener) => listener());

  function createSlot() {
    const container = document.createElement("div");
    container.className = "slot";
    container.tabIndex = 0;
    container.style.visibility = "hidden";
    container.innerHTML = '<div class="pdfViewer"></div>';
    host.append(container);
    const eventBus = new EventBus();
    const linkService = new PDFLinkService({ eventBus });
    linkService.externalLinkEnabled = false;
    const viewer = new PDFViewer({ container, eventBus, linkService });
    linkService.setViewer(viewer);
    return { container, eventBus, linkService, viewer };
  }

  function discard(slot) {
    slot.viewer.setDocument(null);
    slot.linkService.setDocument(null);
    slot.pdf?.loadingTask.destroy();
    slot.container.remove();
  }

  function goTo(slot, page, top = 0) {
    const { div } = slot.viewer.getPageView(page - 1);
    slot.container.scrollTop = div.offsetTop + top * div.offsetHeight;
  }

  function position() {
    if (!current) return null;
    const { container, viewer } = current;
    // From the end: the pages' borders overlap a little, so the last one begun is the one meant.
    for (let page = viewer.pagesCount; page >= 1; page--) {
      const { div } = viewer.getPageView(page - 1);
      if (div.offsetTop > container.scrollTop + 1 && page > 1) continue;
      const top = Math.max(0, (container.scrollTop - div.offsetTop) / div.offsetHeight);
      return { page, top, zoom: viewer.currentScaleValue === "page-width" ? "page-width" : viewer.currentScale };
    }
    return null;
  }

  async function show(bytes, view) {
    const mine = ++newest;
    const pdf = await pdfjs.getDocument({
      data: bytes,
      cMapUrl: asset("cmaps/"),
      standardFontDataUrl: asset("standard_fonts/"),
      wasmUrl: asset("wasm/"),
      iccUrl: asset("iccs/"),
    }).promise;
    if (mine !== newest) return void pdf.loadingTask.destroy();

    const slot = Object.assign(createSlot(), { pdf });
    const ready = new Promise((done) => slot.eventBus.on("pagesinit", done, { once: true }));
    slot.viewer.setDocument(pdf);
    slot.linkService.setDocument(pdf);
    await ready;
    const { page, top, zoom } = restore(view, pdf.numPages);
    const drawn = new Promise((done) => {
      slot.eventBus.on("pagerendered", (event) => event.pageNumber === page && done());
      setTimeout(done, LONGEST_WAIT);
    });
    slot.viewer.currentScaleValue = String(zoom);
    goTo(slot, page, top);
    slot.viewer.update();
    await drawn;
    if (mine !== newest) return discard(slot);

    const focused = current?.container.contains(document.activeElement);
    slot.container.style.visibility = "";
    if (current) discard(current);
    current = slot;
    if (focused) slot.container.focus();
    slot.container.addEventListener("scroll", changed);
    slot.eventBus.on("scalechanging", changed);
    slot.eventBus.on("pagechanging", changed);
    changed();
  }

  new ResizeObserver(() => {
    if (current?.viewer.currentScaleValue === "page-width") current.viewer.currentScaleValue = "page-width";
    current?.viewer.update();
  }).observe(host);

  return {
    show,
    position,
    /** The page most in view; the last one can be, even when it can't reach the top. */
    get page() {
      return current?.viewer.currentPageNumber ?? 1;
    },
    get pageCount() {
      return current?.viewer.pagesCount ?? 0;
    },
    get scale() {
      return current?.viewer.currentScale ?? 1;
    },
    goTo(page) {
      if (current) current.viewer.currentPageNumber = Math.min(Math.max(page, 1), current.viewer.pagesCount);
    },
    /** A factor (1 is actual size) or "page-width". */
    setZoom(value) {
      if (current) current.viewer.currentScaleValue = String(value === "page-width" ? value : Math.min(Math.max(value, 0.25), 5));
    },
    clear() {
      newest++;
      if (current) discard(current);
      current = null;
      changed();
    },
    onChange(listener) {
      listeners.push(listener);
    },
  };
}

/** Why a PDF could not be shown, in plain words. */
export function explain(error) {
  if (error?.name === "PasswordException") return "This PDF is protected by a password, so it can't be shown here.";
  if (error?.name === "InvalidPDFException") return "This file is damaged or is not a PDF.";
  return `This PDF can't be shown: ${error?.message ?? error}`;
}
