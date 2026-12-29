import { createViewer } from "./viewer.js";

const status = document.querySelector("#status");
const viewer = await createViewer(document.querySelector("#pages"));

openidea.onMessage(async (text) => {
  const message = JSON.parse(text);
  if (message.op !== "trial") return;
  try {
    await viewer.show(Uint8Array.from(atob(message.data), (c) => c.charCodeAt(0)));
    status.textContent = "Trial PDF shown";
  } catch (error) {
    status.textContent = `Trial failed: ${error}`;
  }
});
status.textContent = "Ready. Run “LaTeX: Trial Compile”.";
