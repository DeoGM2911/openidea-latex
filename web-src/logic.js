/** Puts a PDF back together from the parts the plugin sends. */
export class Parts {
  #pdf = null;
  #chunks = [];

  /** Starts over: only parts of `pdf` count from now on. */
  expect(pdf) {
    this.#pdf = pdf;
    this.#chunks = [];
  }

  /** The whole file once its last part is in, else null. */
  add({ pdf, index, count, data }) {
    if (pdf !== this.#pdf) return null;
    // A first part always starts a file, so a newer copy replaces a half-received one.
    if (index === 0) this.#chunks = [];
    if (index !== this.#chunks.length) return null;
    this.#chunks.push(Uint8Array.from(atob(data), (c) => c.charCodeAt(0)));
    if (this.#chunks.length < count) return null;
    const bytes = new Uint8Array(this.#chunks.reduce((sum, chunk) => sum + chunk.length, 0));
    let at = 0;
    for (const chunk of this.#chunks) {
      bytes.set(chunk, at);
      at += chunk.length;
    }
    this.#chunks = [];
    return bytes;
  }
}

/** Whether LaTeX finished writing this PDF. */
export function isWhole(bytes) {
  return new TextDecoder("latin1").decode(bytes.subarray(-1024)).includes("%%EOF");
}

/** Where to open a document of `pageCount` pages that was last seen at `view`. */
export function restore(view, pageCount) {
  const first = { page: 1, top: 0, zoom: "page-width" };
  if (!Number.isInteger(view?.page) || view.page < 1) return first;
  const zoom = Number.isFinite(view.zoom) && view.zoom > 0 ? view.zoom : first.zoom;
  if (view.page > pageCount) return { page: pageCount, top: 0, zoom };
  return { page: view.page, top: Math.min(Math.max(Number(view.top) || 0, 0), 1), zoom };
}

const lines = (text) => text.replaceAll("\r\n", "\n");

/** Whether the editor's `text` is not what the file's `bytes` say. */
export function isUnsaved(text, bytes) {
  try {
    return lines(new TextDecoder("utf-8", { fatal: true }).decode(bytes)) !== lines(text);
  } catch {
    // Not UTF-8: only OpenIDEA knows how it read the file.
    return false;
  }
}

/** What the header says about the last compile. */
export function statusText(status, unsaved = false, warnings = 0) {
  if (unsaved && status === "done") return "Out of date";
  if (warnings && status === "done") return warnings === 1 ? "1 warning" : `${warnings} warnings`;
  const texts = {
    running: "Compiling…",
    failed: "Compile failed",
    stopped: "Stopped",
    stale: "Out of date",
    done: "Up to date",
  };
  return texts[status] ?? "";
}

/** The plugin's command for a key press in the page: OpenIDEA only passes its own shortcuts on from here. */
export function keyCommand({ code, ctrlKey, altKey, shiftKey, metaKey }) {
  if (code !== "KeyX" || !ctrlKey || !altKey || metaKey) return null;
  return shiftKey ? "stop" : "compile";
}

/** Whether a key press opens the search. */
export function isFindKey({ code, ctrlKey, altKey, shiftKey, metaKey }, isMac) {
  return code === "KeyF" && !altKey && !shiftKey && (isMac ? metaKey && !ctrlKey : ctrlKey && !metaKey);
}

/** What the search bar says about `query`. */
export function findText({ query, current, total, pending }) {
  if (!query || pending) return "";
  return total ? `${current} of ${total}` : "No results";
}

/** The word count in the header and its explanation, or null when there is none. */
export function wordsText(words) {
  if (!words) return null;
  const say = (number) => number.toLocaleString("en-US");
  const total = words.text + words.headings + words.notes;
  return {
    label: total === 1 ? "1 word" : `${say(total)} words`,
    title: `Text ${say(words.text)} · Headings ${say(words.headings)} · Captions and footnotes ${say(words.notes)}`,
  };
}
