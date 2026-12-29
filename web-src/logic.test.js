import assert from "node:assert/strict";
import test from "node:test";
import { Parts, restore, statusText } from "./logic.js";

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
