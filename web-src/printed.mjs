// Lists the words of a PDF as the pages would send them after a double-click, for tests/real_latexmk.rs.
import { readFile } from "node:fs/promises";
import { getDocument } from "pdfjs-dist/legacy/build/pdf.mjs";

const pdf = await getDocument({ data: new Uint8Array(await readFile(process.argv[2])), verbosity: 0 }).promise;
const clicks = [];
for (let page = 1; page <= pdf.numPages; page++) {
  const view = await pdf.getPage(page);
  const height = view.view[3];
  // As pickedWord() in viewer.js finds it in the page.
  let text = "";
  const pieces = [];
  for (const { str, hasEOL, transform, width } of (await view.getTextContent()).items) {
    if (str) {
      if (text && !text.endsWith("\n")) text += "\u200b";
      pieces.push({ at: text.length, length: str.length, x: transform[4], y: height - transform[5], width });
      text += str;
    }
    if (hasEOL) text += "\n";
  }
  for (const { 0: word, index: start } of text.matchAll(/[\p{L}\p{M}´¨`ˆ˜\u200b]+/gu)) {
    const letters = word.normalize("NFKD").replaceAll("ı", "i").replace(/[^\p{L}]/gu, "").toLowerCase();
    if (!letters) continue;
    const skipped = word.length - word.replace(/^\u200b+/, "").length;
    const piece = pieces.findLast(({ at }) => at <= start + skipped);
    const from = Math.max(start - 400, 0);
    clicks.push({
      page,
      letters,
      // The middle of the word, or of its part in this piece.
      x: piece.x + (piece.width * (start + skipped + Math.min(start + word.length, piece.at + piece.length) - 2 * piece.at)) / 2 / piece.length,
      y: piece.y - 2,
      text: text.slice(from, start + word.length + 400),
      start: start + skipped - from,
      end: start + word.length - from,
    });
  }
}
console.log(JSON.stringify(clicks));
