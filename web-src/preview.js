import { connectControls } from "./controls.js";
import { Parts } from "./logic.js";
import { createViewer, explain } from "./viewer.js";

const find = (id) => document.getElementById(id);
const me = crypto.getRandomValues(new Uint32Array(2)).join("-");
const send = (message) => openidea.postMessage(JSON.stringify({ ...message, from: me }));

const viewer = createViewer(find("pages"));
const parts = new Parts();
connectControls(document.querySelector("header"), viewer);

/** The plugin's last word on the document this page shows. */
let state = null;
/** The PDF on screen or being loaded. */
let shown = null;
/** Where to open a PDF this page has not shown yet. */
let firstView = null;

const fileName = (path) => path.split("/").pop();
const running = () => state?.status === "running";

function load() {
  parts.expect(state.pdf);
  send({ op: "load", pdf: state.pdf });
}

function onState(next) {
  // Without `to` it is news about a document; with it, an answer to one page.
  if (next.to ? next.to !== me : next.target !== state?.target) return;
  const ended = running() && next.status !== "running";
  state = next;
  if (next.pdf !== shown) {
    viewer.clear();
    shown = null;
    firstView = next.view;
  }
  if (next.hasPdf && (shown === null || ended)) {
    shown = next.pdf;
    load();
  }
  notice(null);
  draw();
}

function notice(text, tooLarge = false) {
  find("notice").hidden = !text;
  find("notice-text").textContent = text ?? "";
  find("tab").hidden = !tooLarge;
}

function draw() {
  find("name").textContent = fileName(state.pdf);
  find("name").title = state.pdf;
  find("status").textContent = { running: "Compiling…", failed: "Compile failed", done: "Up to date", idle: "" }[state.status];
  find("status").dataset.status = state.status;
  find("compile").textContent = running() ? "Stop" : "Compile";
  find("empty").hidden = state.hasPdf || running() || state.status === "failed";
  find("empty-text").textContent = `No ${fileName(state.pdf)} yet.`;

  find("errors").hidden = !state.problems.length && !state.message;
  find("message").hidden = !state.message;
  find("message").textContent = state.message ?? "";
  find("problems").replaceChildren(
    ...state.problems.map((problem) => {
      const item = document.createElement("li");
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
  } catch (error) {
    // latexmk may be writing the file right now; it is read again when the compile ends.
    if (!running()) notice(explain(error));
  }
}

const compile = () => send({ op: running() ? "stop" : "compile" });
find("compile").onclick = compile;
find("first-compile").onclick = compile;
find("tab").onclick = () => send({ op: "tab", pdf: state.pdf });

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
      return send({ op: "saved", seq: message.seq });
    case "changed":
      return send({ op: "open" });
    case "part":
      return message.to === me ? onPart(message) : undefined;
    case "unreadable":
      if (message.to === me && !running()) notice(message.message, message.tooLarge);
  }
});
send({ op: "open" });
