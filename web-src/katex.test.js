// Draws the cards that the plugin makes with the KaTeX version and options of OpenIDEA's hover cards.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import katex from "katex";

const root = fileURLToPath(new URL("..", import.meta.url));
const output = execFileSync("cargo", ["run", "--quiet", "--example", "cards"], { cwd: root, encoding: "utf8" });
const cards = output.trim().split("\n").map((line) => JSON.parse(line));

// As in OpenIDEA's src/editor/lsp/renderMarkdownMath.ts.
const draw = (tex) => katex.renderToString(tex, { displayMode: true, throwOnError: false, strict: false, trust: false });
/** What a reader sees, without spaces. */
const text = (html) =>
  html
    .slice(html.indexOf('class="katex-html"'))
    .replace(/^[^>]*>|<[^>]*>/g, "")
    .replaceAll("&lt;", "<")
    .replaceAll("&gt;", ">")
    .replaceAll("&amp;", "&")
    .normalize("NFC")
    .replace(/[\s\u200b\u2061]/g, "");

for (const { source, drawn, card } of cards) {
  test(source, () => {
    const [, tex] = card.match(/^```math\n([^]*)\n```$/);
    const html = draw(tex);
    const failed = html.includes("katex-error") || html.includes("#cc0000");
    assert.equal(failed, drawn === null, html.slice(0, 300));
    if (drawn !== null) assert.equal(text(html), drawn);
  });
}
