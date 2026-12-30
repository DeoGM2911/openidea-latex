import * as pdfjs from "pdfjs-dist";
import { EventBus, FindState, PDFFindController, PDFLinkService, PDFViewer } from "pdfjs-dist/web/pdf_viewer.mjs";
import { restore } from "./logic.js";

const asset = (path) => new URL(`./pdfjs/${path}`, import.meta.url).href;
// PDF.js tries a worker first and runs the same file on this thread when the sandbox refuses one.
pdfjs.GlobalWorkerOptions.workerSrc = asset("pdf.worker.mjs");

/** A page that never finishes drawing must not keep the new document hidden. */
const LONGEST_WAIT = 4000;
/** How long the place of a jump stays marked; the animation in page.css is as long. */
const MARK_MS = 1500;
/** A refreshed search goes back to its match one step at a time, and each step draws every match again. */
const MOST_STEPS = 20;

/**
 * Shows PDFs inside `host`. A new document replaces the old one only once it is drawn. `openLink` gets the address of a
 * clicked link that leaves the PDF: the sandbox lets no page open one itself.
 */
export function createViewer(host, openLink) {
  let current = null;
  let newest = 0;
  const listeners = [];
  const changed = () => listeners.forEach((listener) => listener());
  /** What is searched for, in this PDF and the ones that replace it. */
  let query = "";
  const findListeners = [];
  const tellFound = (found) => findListeners.forEach((listener) => listener(found));

  function createSlot() {
    const container = document.createElement("div");
    container.className = "slot";
    container.tabIndex = 0;
    container.style.visibility = "hidden";
    container.innerHTML = '<div class="pdfViewer"></div>';
    host.append(container);
    const eventBus = new EventBus();
    const linkService = new PDFLinkService({ eventBus });
    const address = linkService.addLinkAttributes;
    linkService.addLinkAttributes = (link, url, newWindow) => {
      address.call(linkService, link, url, newWindow);
      link.onclick = ({ detail }) => {
        // The second click of a double-click would open it once more.
        if (detail < 2) openLink(url);
        return false;
      };
    };
    const slot = { container, eventBus, linkService };
    slot.findController = createFind(slot);
    slot.viewer = new PDFViewer({ container, eventBus, linkService, findController: slot.findController });
    linkService.setViewer(slot.viewer);
    return slot;
  }

  /** PDF.js's search, except that it only scrolls when the match is out of view, and never after a refresh. */
  function createFind(slot) {
    const { container, eventBus, linkService } = slot;
    const findController = new PDFFindController({
      eventBus,
      linkService: {
        get pagesCount() {
          return linkService.pagesCount;
        },
        get page() {
          return linkService.page;
        },
        set page(page) {
          // Going to the page on screen would scroll to its top first.
          if (!slot.resume && page !== linkService.page) linkService.page = page;
        },
      },
    });
    findController.scrollMatchIntoView = ({ element, pageIndex, matchIndex }) => {
      const { pageIdx, matchIdx } = findController.selected;
      if (!element || !slot.toMatch || pageIndex !== pageIdx || matchIndex !== matchIdx) return;
      slot.toMatch = false;
      const [match, around] = [element, container].map((shown) => shown.getBoundingClientRect());
      const seen = match.top >= around.top && match.bottom <= around.bottom;
      if (!seen || match.left < around.left || match.right > around.right) {
        element.scrollIntoView({ block: "center", inline: "nearest" });
      }
    };
    const tell = ({ matchesCount: { current: at, total }, state }) => {
      if (state !== undefined) slot.finding = state === FindState.PENDING;
      if (slot === current) tellFound({ current: at, total, pending: slot.finding && !total });
    };
    eventBus.on("updatefindmatchescount", tell);
    eventBus.on("updatefindcontrolstate", (event) => {
      tell(event);
      if (event.state === FindState.PENDING || !slot.resume) return;
      // The last PDF was at a later match of this page.
      const { pageIdx, matchIdx } = findController.selected;
      const { length = 0 } = findController.pageMatches[pageIdx] ?? [];
      const { resume } = slot;
      const wanted = Math.min(resume.matchIdx, length - 1);
      const more = pageIdx === resume.pageIdx && matchIdx < wanted && wanted < MOST_STEPS;
      // Out of view, PDF.js would start over from the page on screen each time, for ever.
      if (more && matchIdx > resume.reached && findController.onIsPageVisible(pageIdx + 1)) {
        resume.reached = matchIdx;
        search(slot, { again: true });
      }
    });
    return findController;
  }

  function search(slot, { again = false, back = false }) {
    slot.eventBus.dispatch("find", {
      source: slot,
      type: again ? "again" : "",
      query,
      caseSensitive: false,
      entireWord: false,
      highlightAll: true,
      findPrevious: back,
      matchDiacritics: false,
    });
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

    const slot = createSlot();
    slot.pdf = pdf;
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
    const found = current?.findController.selected;
    if (current) discard(current);
    current = slot;
    if (query) {
      slot.resume = { pageIdx: -1, matchIdx: -1, ...found, reached: -1 };
      search(slot, { again: true });
    }
    if (focused) slot.container.focus();
    slot.container.addEventListener("scroll", changed);
    slot.eventBus.on("scalechanging", changed);
    slot.eventBus.on("pagechanging", changed);
    changed();
  }

  // The first click of a double-click on a link already follows it, so the second one can land on anything. While text is
  // selected, PDF.js lets only the second one reach the link.
  let onLink = false;
  host.addEventListener(
    "mousedown",
    (event) => {
      onLink = (event.detail > 1 && onLink) || !!event.target.closest("a");
    },
    true,
  );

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
    focus() {
      current?.container.focus();
    },
    /** Marks `wanted` in all pages and goes to the first match from here on; `again` goes to the one after it. */
    find(wanted, { again = false, back = false } = {}) {
      query = wanted;
      if (!current) return;
      current.resume = null;
      current.toMatch = !!wanted;
      if (wanted) search(current, { again, back });
      else {
        current.eventBus.dispatch("findbarclose", { source: current });
        tellFound({ current: 0, total: 0, pending: false });
      }
    },
    /** Hears `{ current, total, pending }` while searching. */
    onFind(listener) {
      findListeners.push(listener);
    },
    /** The PDF's bookmarks. */
    async outline() {
      const pick = (items) => items.map(({ title, dest, items: inner }) => ({ title, dest, items: pick(inner) }));
      return pick((await current?.pdf.getOutline().catch(() => null)) ?? []);
    },
    goToDest(dest) {
      if (dest) current?.linkService.goToDestination(dest);
    },
    /**
     * Where a double-click was: `{ page, x, y, word }`, in points from the page's top left, or null outside a page or on a
     * link.
     */
    pointAt({ target, clientX, clientY }) {
      const div = target.closest(".page");
      if (!div || onLink || !current?.container.contains(div)) return null;
      const page = Number(div.dataset.pageNumber);
      const { viewport } = current.viewer.getPageView(page - 1);
      const box = div.getBoundingClientRect();
      const [x, y] = viewport.convertToPdfPoint(clientX - box.left - div.clientLeft, clientY - box.top - div.clientTop);
      const [left, , , top] = viewport.viewBox;
      return { page, x: x - left, y: top - y, word: pickedWord(target) };
    },
    /**
     * Scrolls to an area, in points from its page's top left, and marks it for a moment. `gently` leaves the page where it
     * is when the area is in view.
     */
    mark({ page, x, y, width, height }, { gently = false } = {}) {
      if (!current || page < 1 || page > current.viewer.pagesCount) return;
      const { container, viewer } = current;
      const { div, viewport } = viewer.getPageView(page - 1);
      const [left, , , top] = viewport.viewBox;
      const corners = [
        viewport.convertToViewportPoint(left + x, top - y),
        viewport.convertToViewportPoint(left + x + width, top - y - height),
      ];
      const [[fromX, toX], [fromY, toY]] = [0, 1].map((axis) => corners.map((corner) => corner[axis]).sort((a, b) => a - b));
      const [above, below] = [fromY, toY].map((edge) => div.offsetTop + div.clientTop + edge);
      const seen = above >= container.scrollTop && below <= container.scrollTop + container.clientHeight;
      if (!gently || !seen) container.scrollTop = (above + below - container.clientHeight) / 2;
      const across = div.offsetLeft + div.clientLeft + fromX;
      if (across < container.scrollLeft || across > container.scrollLeft + container.clientWidth - 40) {
        container.scrollLeft = across - 40;
      }
      container.querySelector(".mark")?.remove();
      const mark = document.createElement("div");
      mark.className = "mark";
      // Beside the pages, not in one: PDF.js empties a page when it draws it.
      mark.style.left = `${across}px`;
      mark.style.top = `${above}px`;
      mark.style.width = `${toX - fromX}px`;
      mark.style.height = `${toY - fromY}px`;
      container.append(mark);
      current.eventBus.on("scalechanging", () => mark.remove(), { once: true });
      setTimeout(() => mark.remove(), MARK_MS);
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

/** How much text on each side of a word tells the plugin which one it is. */
const AROUND = 400;

/**
 * The word that a double-click on `target` selected: `{ text, start, end }` in the text around it, or null when there is
 * none. `\n` ends a printed line; a zero-width space is where a new piece of text starts.
 */
function pickedWord(target) {
  const selection = getSelection();
  const picked = selection.toString();
  const layer = target.closest(".textLayer");
  if (!layer || target === layer || !picked.trim()) return null;
  const range = selection.getRangeAt(0);
  let text = "";
  let start = -1;
  let piece = null;
  const nodes = document.createTreeWalker(layer, NodeFilter.SHOW_TEXT | NodeFilter.SHOW_ELEMENT);
  while (nodes.nextNode()) {
    const node = nodes.currentNode;
    if (node.nodeName === "BR") text += "\n";
    if (node.nodeType !== Node.TEXT_NODE) continue;
    // A match of the search is marked inside its piece.
    const owner = node.parentElement.closest("span:not(.highlight)");
    if (piece && owner !== piece && !text.endsWith("\n")) text += "\u200b";
    piece = owner;
    if (start < 0) {
      if (node === range.startContainer && range.startOffset < node.length) start = text.length + range.startOffset;
      // The range can also start at the end of the piece before, or at an element.
      else if (node !== range.startContainer && range.comparePoint(node, 0) === 0) start = text.length;
    }
    text += node.data;
  }
  if (start < 0) return null;
  start += picked.length - picked.trimStart().length;
  const from = Math.max(start - AROUND, 0);
  const end = start + picked.trim().split("\n")[0].length;
  return { text: text.slice(from, end + AROUND), start: start - from, end: end - from };
}

/** Why a PDF could not be shown, in plain words. */
export function explain(error) {
  if (error?.name === "PasswordException") return "This PDF is protected by a password, so it can't be shown here.";
  if (error?.name === "InvalidPDFException") return "This file is damaged or is not a PDF.";
  return `This PDF can't be shown: ${error?.message ?? error}`;
}
