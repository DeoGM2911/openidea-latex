import { connectControls } from "./controls.js";
import { isUnsaved, keyCommand, Parts, statusText, wordsText } from "./logic.js";
import { connectTools } from "./tools.js";
import { createViewer, explain } from "./viewer.js";

const find = (id) => document.getElementById(id);
const me = crypto.getRandomValues(new Uint32Array(2)).join("-");
const send = (message) => openidea.postMessage(JSON.stringify({ ...message, from: me }));

const viewer = createViewer(find("pages"), (url) => send({ op: "link", url }));
const parts = new Parts();
connectControls(document.querySelector("header"), viewer);
const tools = connectTools(document.querySelector("header"), viewer, {
  onDark: (on) => send({ op: "dark", on }),
  onFollow: (on) => send({ op: "follow", on }),
});

/** The plugin's last word on the document this page shows. */
let state = null;
/** The PDF on screen or being loaded. */
let shown = null;
/** Where to open a PDF this page has not shown yet. */
let firstView = null;
/** Text was typed that is not in the file, and so not in the PDF. */
let unsaved = false;

/** A PDF was asked for and is not on screen yet. */
let loading = false;
/** The place to mark once it is. */
let reveal = null;

const fileName = (path) => path.split("/").pop();
const running = () => state?.status === "running";

function load() {
  loading = true;
  parts.expect(state.pdf);
  send({ op: "load", pdf: state.pdf });
}

function loaded() {
  loading = false;
  if (reveal) viewer.mark(reveal, { gently: reveal.follow });
  reveal = null;
}

function onReveal(message) {
  // Without a PDF or room to show it, no answer: the plugin then says that the preview is hidden.
  if (message.target !== state?.target || !find("pages").clientHeight || !(loading || viewer.pageCount)) return;
  // Nobody waits for the answer when the PDF only follows the cursor.
  if (!message.follow) send({ op: "revealed", id: message.id });
  reveal = message;
  if (!loading) loaded();
}

function onState(next) {
  // Without `to` it is news about a document; with it, an answer to one page.
  if (next.to ? next.to !== me : next.target !== state?.target) return;
  const ended = running() && next.status !== "running";
  // The compile reads the file, so typing that is not in it will be missing.
  if (!running() && next.status === "running") checkUnsaved();
  state = next;
  if (next.pdf !== shown) {
    viewer.clear();
    tools.refresh();
    shown = null;
    firstView = next.view;
  }
  if (next.hasPdf && (shown === null || ended)) {
    shown = next.pdf;
    load();
  }
  tools.setDark(next.dark);
  tools.setFollow(next.follow);
  notice(null);
  draw();
}

function notice(text, tooLarge = false) {
  find("notice").hidden = !text;
  find("notice-text").textContent = text ?? "";
  find("tab").hidden = !tooLarge;
}

function draw() {
  const warnings = state.problems.filter((problem) => problem.warning).length;
  find("name").textContent = fileName(state.pdf);
  find("name").title = state.pdf;
  const words = wordsText(state.words);
  find("words").hidden = !words;
  find("words").textContent = words?.label ?? "";
  find("words").title = words?.title ?? "";
  find("status").textContent = statusText(state.status, unsaved, warnings);
  find("status").dataset.status = state.status;
  find("compile").textContent = running() ? "Stop" : "Compile";
  find("empty").hidden = state.hasPdf || running() || state.status === "failed" || !!state.message;
  find("empty-text").textContent = `No ${fileName(state.pdf)} yet.`;

  find("errors").hidden = !state.problems.length && !state.message;
  find("message").hidden = !state.message;
  find("message").textContent = state.message ?? "";
  find("problems").replaceChildren(
    ...state.problems.map((problem) => {
      const item = document.createElement("li");
      if (problem.warning) item.className = "warning";
      const place = problem.file && problem.line ? `${fileName(problem.file)}:${problem.line}` : null;
      const row = document.createElement(place ? "button" : "div");
      if (place) {
        const where = document.createElement("span");
        where.className = "place";
        where.textContent = place;
        row.append(where, " ");
        row.title = problem.file;
        row.onclick = () => send({ op: "goto", file: problem.file, line: problem.line });
      }
      row.append(problem.message);
      item.append(row);
      return item;
    }),
  );
}

async function onPart(message) {
  const bytes = parts.add(message);
  if (!bytes) return;
  try {
    await viewer.show(bytes, viewer.position() ?? firstView);
    tools.refresh();
  } catch (error) {
    // latexmk may be writing the file right now; it is read again when the compile ends.
    if (!running()) notice(explain(error));
  }
  loaded();
}

let checks = 0;
async function checkUnsaved() {
  const check = ++checks;
  const [{ text }, bytes] = await Promise.all([openidea.document.get(), openidea.document.bytes()]);
  if (check !== checks) return;
  unsaved = isUnsaved(text, bytes);
  find("unsaved").hidden = !unsaved;
  if (state) draw();
}

// Longer than OpenIDEA's shortest idle save, so that the hint stays away while saving works by itself.
const UNSAVED_AFTER_MS = 2500;
let typing;
openidea.document.onChange(() => {
  clearTimeout(typing);
  typing = setTimeout(checkUnsaved, UNSAVED_AFTER_MS);
});

const compile = () => send({ op: running() ? "stop" : "compile" });
find("compile").onclick = compile;
find("first-compile").onclick = compile;
find("tab").onclick = () => send({ op: "tab", pdf: state.pdf });

find("pages").addEventListener("dblclick", (event) => {
  const point = viewer.pointAt(event);
  if (point) send({ op: "jump", pdf: shown, ...point });
});

addEventListener("keydown", (event) => {
  const command = keyCommand(event);
  if (!command) return;
  event.preventDefault();
  if (!event.repeat) send({ op: command });
});

let remember;
viewer.onChange(() => {
  clearTimeout(remember);
  remember = setTimeout(() => {
    const view = viewer.position();
    if (view && shown) send({ op: "view", pdf: shown, view });
  }, 200);
});

openidea.onMessage((text) => {
  const message = JSON.parse(text);
  switch (message.op) {
    case "state":
      return onState(message);
    case "saved":
      checkUnsaved();
      return send({ op: "saved" });
    case "changed":
      return send({ op: "open" });
    case "reveal":
      return onReveal(message);
    case "dark":
      return tools.setDark(message.on);
    case "follow":
      return tools.setFollow(message.on);
    case "part":
      return message.to === me ? onPart(message) : undefined;
    case "unreadable":
      if (message.to !== me) return;
      loaded();
      if (!running()) notice(message.message, message.tooLarge);
  }
});
find("save-keys").textContent = navigator.platform.startsWith("Mac") ? "⌘S" : "Ctrl+S";
checkUnsaved();
send({ op: "open" });
