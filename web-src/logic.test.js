import assert from "node:assert/strict";
import test from "node:test";
import { findText, isFindKey, isUnsaved, isWhole, keyCommand, Parts, restore, statusText, wordsText } from "./logic.js";

const part = (index, count, text, pdf = "a.pdf") => ({ pdf, index, count, data: btoa(text) });
const text = (bytes) => new TextDecoder().decode(bytes);

test("parts in order give the original bytes", () => {
  const parts = new Parts();
  parts.expect("a.pdf");
  assert.equal(parts.add(part(0, 2, "Hello ")), null);
  assert.equal(text(parts.add(part(1, 2, "world"))), "Hello world");
});

test("bytes above 127 survive", () => {
  const parts = new Parts();
  parts.expect("a.pdf");
  assert.deepEqual([...parts.add({ pdf: "a.pdf", index: 0, count: 1, data: "/wCA" })], [255, 0, 128]);
});

test("a newer load drops the parts of the old one", () => {
  const parts = new Parts();
  parts.expect("a.pdf");
  parts.add(part(0, 2, "old"));
  parts.expect("a.pdf");
  assert.equal(parts.add(part(1, 2, "old")), null);
  assert.equal(parts.add(part(0, 2, "new")), null);
  assert.equal(text(parts.add(part(1, 2, "er"))), "newer");
});

test("parts of a document no longer shown are ignored", () => {
  const parts = new Parts();
  parts.expect("b.pdf");
  assert.equal(parts.add(part(0, 1, "a")), null);
});

test("the position is kept", () => {
  const view = { page: 3, top: 0.5, zoom: 1.2 };
  assert.deepEqual(restore(view, 4), view);
});

test("a shorter document shows its last page", () => {
  assert.deepEqual(restore({ page: 9, top: 0.5, zoom: 1.2 }, 4), { page: 4, top: 0, zoom: 1.2 });
});

test("a first look starts at the top, fitted to the width", () => {
  const first = { page: 1, top: 0, zoom: "page-width" };
  assert.deepEqual(restore(null, 4), first);
  assert.deepEqual(restore({ page: "x", top: -3, zoom: {} }, 4), first);
});

test("an old PDF is called out of date", () => {
  assert.equal(statusText("stale"), "Out of date");
  assert.equal(statusText("done"), "Up to date");
  assert.equal(statusText("idle"), "");
});

test("typing that is not in the file yet is unsaved", () => {
  const file = (content) => new TextEncoder().encode(content);
  assert.equal(isUnsaved("a\nb\n", file("a\nb\n")), false);
  assert.equal(isUnsaved("a\nbc\n", file("a\nb\n")), true);
  assert.equal(isUnsaved("Luận văn", file("Luận văn")), false);
});

test("line endings and a byte order mark are not changes", () => {
  const file = (content) => new TextEncoder().encode(content);
  assert.equal(isUnsaved("a\nb", file("\ufeffa\r\nb")), false);
  assert.equal(isUnsaved("a\r\nb", file("a\nb")), false);
});

test("a file in an old encoding is never called unsaved: its text can't be compared", () => {
  assert.equal(isUnsaved("caf\u00e9", Uint8Array.from([99, 97, 102, 0xe9])), false);
});

test("unsaved typing makes the PDF out of date", () => {
  assert.equal(statusText("done", true), "Out of date");
  assert.equal(statusText("running", true), "Compiling…");
  assert.equal(statusText("failed", true), "Compile failed");
});

test("a stopped compile is not called up to date", () => {
  assert.equal(statusText("stopped"), "Stopped");
});

test("the plugin's shortcuts work in the page, on any keyboard layout", () => {
  const key = (code, held = "") => ({
    code,
    ctrlKey: held.includes("c"),
    altKey: held.includes("a"),
    shiftKey: held.includes("s"),
    metaKey: held.includes("m"),
  });
  assert.equal(keyCommand(key("KeyX", "ca")), "compile");
  assert.equal(keyCommand(key("KeyX", "cas")), "stop");
  for (const other of [key("KeyX", "c"), key("KeyX"), key("KeyX", "cam"), key("KeyC", "ca")]) {
    assert.equal(keyCommand(other), null);
  }
});

test("warnings are counted, so that a wrong PDF does not look finished", () => {
  assert.equal(statusText("done", false, 1), "1 warning");
  assert.equal(statusText("done", false, 3), "3 warnings");
  assert.equal(statusText("done", true, 3), "Out of date");
  assert.equal(statusText("failed", false, 3), "Compile failed");
});

test("a PDF that is still being written is not whole", () => {
  const file = (content) => new TextEncoder().encode(content);
  assert.equal(isWhole(file("%PDF-1.5 ... startxref\n9\n%%EOF\n")), true);
  assert.equal(isWhole(file("%PDF-1.5 ...")), false);
  assert.equal(isWhole(file("")), false);
});

test("the search says where it is", () => {
  const found = (more) => findText({ query: "a", current: 0, total: 0, pending: false, ...more });
  assert.equal(found({ current: 2, total: 17 }), "2 of 17");
  assert.equal(found({ current: 1, total: 1 }), "1 of 1");
  assert.equal(found({}), "No results");
  assert.equal(found({ pending: true }), "");
  assert.equal(found({ query: "" }), "");
});

test("words are shown with their parts", () => {
  assert.deepEqual(wordsText({ text: 1100, headings: 34, notes: 100 }), {
    label: "1,234 words",
    title: "Text 1,100 · Headings 34 · Captions and footnotes 100",
  });
  assert.equal(wordsText({ text: 1, headings: 0, notes: 0 }).label, "1 word");
  assert.equal(wordsText({ text: 0, headings: 0, notes: 0 }).label, "0 words");
  assert.equal(wordsText(null), null);
});

test("the search opens with the system's usual key", () => {
  const key = (more) => ({ code: "KeyF", ctrlKey: false, altKey: false, shiftKey: false, metaKey: false, ...more });
  assert.equal(isFindKey(key({ ctrlKey: true }), false), true);
  assert.equal(isFindKey(key({ metaKey: true }), true), true);
  assert.equal(isFindKey(key({ ctrlKey: true }), true), false);
  assert.equal(isFindKey(key({ ctrlKey: true, altKey: true }), false), false);
  assert.equal(isFindKey(key({}), false), false);
});
