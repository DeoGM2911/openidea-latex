// Bundles the pages into ../web and copies the PDF.js files they load at run time.
import { build } from "esbuild";
import { cp, mkdir, rm } from "node:fs/promises";
import { fileURLToPath } from "node:url";

const here = (path) => fileURLToPath(new URL(path, import.meta.url));
const pdfjs = here("node_modules/pdfjs-dist/");
const out = here("../web/pdfjs/");

await rm(out, { recursive: true, force: true });
await mkdir(out, { recursive: true });
for (const [from, to] of [
  ["build/pdf.worker.mjs", "pdf.worker.mjs"],
  ["web/pdf_viewer.css", "pdf_viewer.css"],
  ["web/images", "images"],
  ["cmaps", "cmaps"],
  ["standard_fonts", "standard_fonts"],
  ["wasm", "wasm"],
  ["iccs", "iccs"],
  ["LICENSE", "LICENSE"],
]) {
  await cp(pdfjs + from, out + to, { recursive: true });
}

// Not minified: the plugin registry asks for readable code.
await build({
  entryPoints: [here("preview.js"), here("tab.js")],
  outdir: here("../web"),
  bundle: true,
  format: "esm",
  target: "es2022",
  logLevel: "info",
});
