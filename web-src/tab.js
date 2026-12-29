import { connectControls } from "./controls.js";
import { createViewer, explain } from "./viewer.js";

const viewer = createViewer(document.getElementById("pages"));
connectControls(document.querySelector("header"), viewer);

try {
  await viewer.show(new Uint8Array(await openidea.document.bytes()), null);
} catch (error) {
  document.getElementById("notice").hidden = false;
  document.getElementById("notice-text").textContent = explain(error);
}
