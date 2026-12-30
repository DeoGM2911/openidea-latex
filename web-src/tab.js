import { connectControls } from "./controls.js";
import { isWhole } from "./logic.js";
import { connectTools } from "./tools.js";
import { createViewer, explain } from "./viewer.js";

const send = (message) => openidea.postMessage(JSON.stringify(message));
const viewer = createViewer(document.getElementById("pages"), (url) => send({ op: "link", url }));
connectControls(document.querySelector("header"), viewer);
const tools = connectTools(document.querySelector("header"), viewer, { onDark: (on) => send({ op: "dark", on }) });

document.getElementById("pages").addEventListener("dblclick", (event) => {
  const point = viewer.pointAt(event);
  if (point) send({ op: "jump", ...point });
});

let shown = null;
const same = (a, b) => a?.length === b.length && b.every((byte, i) => byte === a[i]);

async function show(bytes) {
  await viewer.show(bytes.slice(), viewer.position());
  shown = bytes;
  tools.refresh();
  document.getElementById("notice").hidden = true;
}

/** Shows the file as it is now. LaTeX deletes it or leaves half of it at times; the pages on screen stay then. */
async function refresh() {
  try {
    const bytes = new Uint8Array(await openidea.document.bytes());
    if (isWhole(bytes) && !same(shown, bytes)) await show(bytes);
  } catch {
    // It is read again after the next change.
  }
}

let waiting;
function changed() {
  clearTimeout(waiting);
  waiting = setTimeout(refresh, 300);
}

// OpenIDEA 0.1.64 and later say when the file changes, whoever writes it. The plugin says when a compile ended.
openidea.document.onChange(changed);
const { name } = await openidea.document.get();
openidea.onMessage((text) => {
  const message = JSON.parse(text);
  if (message.op === "compiled" && message.name.toLowerCase() === name?.toLowerCase()) changed();
  if (message.op === "dark") tools.setDark(message.on);
});
send({ op: "hello" });

try {
  await show(new Uint8Array(await openidea.document.bytes()));
} catch (error) {
  document.getElementById("notice").hidden = false;
  document.getElementById("notice-text").textContent = explain(error);
}
