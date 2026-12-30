// Checks both pages in headless Edge, under the content security policy OpenIDEA gives them.
// Needs `npm run build` first, pdflatex, and Edge or Chrome (BROWSER names another one).
import { execFile, spawn } from "node:child_process";
import { existsSync } from "node:fs";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { extname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";

const web = fileURLToPath(new URL("../web/", import.meta.url));
const work = await mkdtemp(join(tmpdir(), "latex-pages-"));

/** Five pages with an outline, "luận" twice on page 2 and once on page 4, and characters that mean something in a search pattern. */
const paper = (added) => String.raw`\documentclass{article}\usepackage[T5]{fontenc}\usepackage[utf8]{inputenc}
\usepackage{hyperref}\begin{document}
\section{First}\label{first} Văn f(x[1]\textbackslash{} *y\newpage
\section{Second}\subsection{Inner} The word Luận and luận again, and Section~\ref{first}.\newpage
Three\newpage
\section{Third} A last luận here.\newpage
${added}\end{document}`;
const documents = {
  paper: paper("Five"),
  frequent: paper(String.raw`\section{Fourth} ${"zz ".repeat(600)}`),
  longer: paper(String.raw`\section{Fourth} Five and more`),
  short: String.raw`\documentclass{article}\begin{document}Hi\end{document}`,
  long: String.raw`\documentclass{article}\begin{document}1\newpage 2\newpage 3\newpage 4\newpage 5\end{document}`,
  linked: String.raw`\documentclass{article}\usepackage{hyperref}\begin{document}
\href{https://example.com/a?b=1\&c=2}{A site}\par\bigskip \href{mailto:a@example.com}{A person}\par\bigskip
https://example.org/plain\end{document}`,
};
await Promise.all(
  Object.entries(documents).map(async ([name, tex]) => {
    await writeFile(join(work, `${name}.tex`), tex);
    const run = () => promisify(execFile)("pdflatex", ["-interaction=batchmode", "-synctex=1", name], { cwd: work });
    await run();
    // The outline and links are only right the second time.
    await run();
  }),
);

/** Runs in the page before its own scripts, in place of OpenIDEA. `stand` is what the checks look at and change. */
function standIn() {
  const listeners = [];
  const changes = [];
  const stand = {
    file: "/pdf/short.pdf",
    sent: [],
    /** Says something to the page as the plugin does. */
    say: (message) => listeners.forEach((listener) => listener(JSON.stringify(message))),
    change: () => changes.forEach((listener) => listener({ version: 1, text: "" })),
    ready: () => listeners.length > 0 && changes.length > 0,
    /** Answers the preview with a document's state. */
    state: (more) =>
      stand.say({
        op: "state", to: stand.sent[0].from, target: "/p/abc.tex", pdf: "/p/abc.pdf", hasPdf: false, status: "done",
        problems: [], message: null, view: null, dark: false, follow: false, words: null, ...more,
      }),
    async read() {
      if (stand.file === "gone") throw new Error("gone");
      const half = stand.file === "half";
      const bytes = new Uint8Array(await (await fetch(half ? "/pdf/long.pdf" : stand.file)).arrayBuffer());
      return half ? bytes.slice(0, 9000) : bytes;
    },
  };
  const preview = location.pathname.includes("preview");
  window.stand = stand;
  window.openidea = {
    onMessage: (listener) => listeners.push(listener),
    async postMessage(text) {
      const message = JSON.parse(text);
      stand.sent.push(message);
      if (message.op !== "load") return;
      const data = (await stand.read()).toBase64();
      stand.say({ op: "part", to: message.from, pdf: message.pdf, index: 0, count: 1, data });
    },
    document: {
      get: async () => ({ version: 0, text: "hi", name: "abc.pdf", readOnly: true }),
      bytes: () => (preview ? new TextEncoder().encode("hi") : stand.read()),
      onChange: (listener) => changes.push(listener),
    },
  };
}

const types = {
  ".html": "text/html", ".js": "text/javascript", ".mjs": "text/javascript", ".css": "text/css", ".wasm": "application/wasm",
};
const server = createServer(async (request, response) => {
  const path = normalize(new URL(request.url, "http://x").pathname).replaceAll("\\", "/");
  try {
    let body = await readFile(path.startsWith("/pdf/") ? join(work, path.slice(5)) : join(web, path));
    if (path.endsWith(".html")) {
      body = body.toString().replace('<meta charset="utf-8">', (meta) => `${meta}<script>(${standIn})()</script>`);
    }
    response.writeHead(200, {
      "content-type": types[extname(path)] ?? "application/octet-stream",
      // The sandbox gives the page no origin of its own, so its files are foreign to it.
      "access-control-allow-origin": "*",
      "content-security-policy": policy,
    });
    response.end(body);
  } catch {
    response.writeHead(404).end();
  }
});
await new Promise((done) => server.listen(0, "127.0.0.1", done));
const origin = `http://127.0.0.1:${server.address().port}`;
// As in OpenIDEA's src-tauri/src/plugin_web.rs.
const policy = [
  "sandbox allow-scripts",
  "default-src 'none'",
  `script-src ${origin} 'unsafe-inline' 'wasm-unsafe-eval'`,
  `style-src ${origin} 'unsafe-inline'`,
  `img-src ${origin} data: blob:`,
  `font-src ${origin} data:`,
  `media-src ${origin} data: blob:`,
  `connect-src ${origin} data: blob:`,
  "form-action 'none'",
].join("; ");

const program = [
  process.env.BROWSER,
  "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe",
  "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
  "/usr/bin/microsoft-edge",
  "C:/Program Files/Google/Chrome/Application/chrome.exe",
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
  "/usr/bin/google-chrome",
].find((path) => path && existsSync(path));
if (!program) throw new Error("Neither Edge nor Chrome was found. Set BROWSER to one of them.");
const browser = spawn(
  program,
  // Edge would else start itself once more on some machines, and this process would end without an address.
  ["--edge-skip-compat-layer-relaunch", "--headless=new", "--remote-debugging-port=0", `--user-data-dir=${join(work, "profile")}`, "--no-first-run", "about:blank"],
  { stdio: ["ignore", "ignore", "pipe"] },
);
// A browser or page that hangs would keep the checks waiting for ever.
setTimeout(() => {
  console.log("FAIL the checks end in time");
  browser.kill();
  process.exit(1);
}, 100_000).unref();

const address = await new Promise((done) => {
  let said = "";
  browser.stderr.on("data", (data) => {
    said += data;
    const found = said.match(/ws:\/\/\S+/);
    if (found) done(found[0]);
  });
});
const socket = new WebSocket(address);
await new Promise((done) => (socket.onopen = done));

let calls = 0;
const waiting = new Map();
const scriptErrors = [];
const violations = [];
socket.onmessage = ({ data }) => {
  const { id, method, params, result, error } = JSON.parse(data);
  if (id) {
    const [done, failed] = waiting.get(id);
    waiting.delete(id);
    if (error) failed(new Error(error.message));
    else done(result);
  } else if (method === "Runtime.exceptionThrown") {
    scriptErrors.push(params.exceptionDetails.exception?.description ?? params.exceptionDetails.text);
  } else if (method === "Log.entryAdded" && params.entry.text.includes("Content Security Policy")) {
    violations.push(params.entry.text);
  }
};
function call(method, params = {}, sessionId = undefined) {
  return new Promise((done, failed) => {
    waiting.set(++calls, [done, failed]);
    socket.send(JSON.stringify({ id: calls, method, params, sessionId }));
  });
}

/** With SHOTS=<folder>, pictures of the pages are kept there. */
const shots = process.env.SHOTS;

let failures = 0;
function check(what, passed, seen = "") {
  console.log(passed ? "ok  " : "FAIL", what, passed ? "" : JSON.stringify(seen));
  if (!passed) failures++;
}

const pause = (ms) => new Promise((done) => setTimeout(done, ms));
/** Longer than the page waits before it reads a changed file. */
const SETTLED = 700;

/** Opens a page. Expressions run in it; inside them `stand` is the stand-in. */
async function open(file, width = 900) {
  const { targetId } = await call("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await call("Target.attachToTarget", { targetId, flatten: true });
  const ask = (method, params) => call(method, params, sessionId);
  await Promise.all(["Runtime.enable", "Log.enable", "Page.enable"].map((method) => ask(method)));
  await ask("Emulation.setFocusEmulationEnabled", { enabled: true });
  await ask("Page.navigate", { url: `${origin}/${file}` });
  const page = {
    ask,
    async run(expression) {
      const { result, exceptionDetails } = await ask("Runtime.evaluate", {
        expression, awaitPromise: true, returnByValue: true,
      });
      if (exceptionDetails) throw new Error(`${expression}: ${exceptionDetails.exception?.description}`);
      return result.value;
    },
    /** Waits until the expression is true; false after eight seconds. */
    async until(expression) {
      for (const end = Date.now() + 8000; Date.now() < end; await pause(50)) {
        if (await page.run(expression)) return true;
      }
      return false;
    },
    /** Presses a key such as "Enter", "Shift+Enter" or "Control+f". */
    async press(name) {
      const parts = name.split("+");
      const key = parts.pop();
      const modifiers = parts.reduce((sum, part) => sum + { Alt: 1, Control: 2, Meta: 4, Shift: 8 }[part], 0);
      const code = key.length === 1 ? `Key${key.toUpperCase()}` : key;
      const windowsVirtualKeyCode = { Enter: 13, Escape: 27 }[key] ?? key.toUpperCase().charCodeAt(0);
      const event = { key, code, modifiers, windowsVirtualKeyCode };
      await ask("Input.dispatchKeyEvent", { type: "rawKeyDown", ...event });
      await ask("Input.dispatchKeyEvent", { type: "keyUp", ...event });
    },
    async click({ x, y }) {
      for (const type of ["mousePressed", "mouseReleased"]) {
        await ask("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1 });
      }
      await pause(100);
    },
    async doubleClick({ x, y }) {
      for (const clickCount of [1, 2]) {
        for (const type of ["mousePressed", "mouseReleased"]) {
          await ask("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount });
        }
      }
      await pause(100);
    },
    async shoot(name) {
      if (!shots) return;
      const { data } = await ask("Page.captureScreenshot");
      await writeFile(join(shots, `${name}.png`), data, "base64");
    },
    async resize(width) {
      await ask("Emulation.setDeviceMetricsOverride", { width, height: 700, deviceScaleFactor: 1, mobile: false });
    },
    type: (text) => ask("Input.insertText", { text }),
    text: (selector) => page.run(`document.querySelector(${JSON.stringify(selector)}).textContent`),
  };
  await page.resize(width);
  await page.until("!!window.stand?.sent");
  return page;
}

/** True when one PDF of `count` pages is on screen, and no other is being drawn. */
const shows = (count) =>
  `document.querySelectorAll(".slot").length === 1 && document.querySelectorAll(".page").length === ${count} &&
    document.querySelector(".slot").style.visibility === ""`;
const scrollTop = `document.querySelector(".slot").scrollTop`;

async function checkTab() {
  const page = await open("pdf.html");
  check("the tab shows its PDF", await page.until(shows(1)));
  await page.until("stand.ready()");

  await page.run(`stand.file = "/pdf/long.pdf"; stand.say({ op: "compiled", name: "other.pdf" })`);
  await pause(SETTLED);
  check("another document's compile is ignored", await page.run(shows(1)));
  await page.run(`stand.say({ op: "compiled", name: "ABC.pdf" })`);
  check("the tab refreshes after its compile (OpenIDEA 0.1.63)", await page.until(shows(5)));

  await page.run(`${scrollTop} = document.querySelectorAll(".page")[2].offsetTop + 100`);
  await page.until(`document.querySelector("[data-control=place]").textContent.startsWith("3")`);
  const top = await page.run(scrollTop);
  for (const file of ["gone", "half"]) {
    await page.run(`stand.file = "${file}"; stand.change()`);
    await pause(SETTLED);
    const kept = await page.run(`${shows(5)} && document.getElementById("notice").hidden`);
    check(`a file that is ${file} leaves the pages on screen`, kept);
  }
  await page.run(`stand.file = "/pdf/short.pdf"; stand.change()`);
  check("a changed file is shown (OpenIDEA 0.1.64)", await page.until(shows(1)));
  await page.run(`stand.file = "/pdf/long.pdf"; stand.change()`);
  await page.until(shows(5));

  await page.run(`${scrollTop} = ${top}`);
  await pause(200);
  await page.run(`window.old = document.querySelector(".slot"); stand.change()`);
  await pause(SETTLED);
  check("an unchanged file is not drawn again", await page.run(`document.querySelector(".slot") === old`));
  // One more byte makes it another file with the same pages.
  await page.run(`{
    const read = stand.read;
    stand.read = async () => new Uint8Array([...(await read()), 10]);
    stand.change();
  }`);
  const drawn = await page.until(`document.querySelector(".slot") !== old && ${shows(5)}`);
  const after = await page.run(scrollTop);
  check("a refresh keeps the place", drawn && Math.abs(after - top) < 3, [top, after]);
}

async function checkPreview() {
  const page = await open("preview.html");
  await page.until("stand.sent.length > 0");
  const state = (more) => page.run(`stand.state(${JSON.stringify(more)})`);
  const status = () => page.text("#status");
  const warning = { file: "/p/ch/one.tex", line: 2, message: "Undefined citation: nobody", warning: true };
  const elsewhere = { file: null, line: null, message: "Label defined more than once: x", warning: true };

  await state({ problems: [warning, elsewhere] });
  check("warnings are counted", (await status()) === "2 warnings", await status());
  await page.run(`document.querySelector("#problems button").click()`);
  const sent = await page.run("stand.sent.at(-1)");
  check("a warning opens its line", sent.op === "goto" && sent.file === warning.file && sent.line === 2, sent);
  await state({ status: "failed", problems: [{ file: "/p/r.bib", line: 2, message: "Repeated entry" }, warning] });
  const listed = await page.run(
    `["", ".warning"].map((kind) => document.querySelectorAll("#problems li" + kind).length)`,
  );
  check("errors and warnings are told apart", (await status()) === "Compile failed" && `${listed}` === "2,1", listed);
  await state({ message: "LaTeX wrote /tmp/abc.pdf, which is outside the open project." });
  check(
    "a PDF outside the project is explained",
    await page.run(`document.getElementById("empty").hidden && !document.getElementById("message").hidden`),
  );
  await state({});
  const quiet = await page.run(`document.getElementById("errors").hidden`);
  check("a clean compile shows neither", quiet && (await status()) === "Up to date", await status());
  await page.run(`stand.file = "/pdf/long.pdf"`);
  await state({ hasPdf: true });
  check("the preview shows its PDF", await page.until(shows(5)));
}

/** Search, outline and dark pages, which both pages have. `show` puts a PDF of five pages on screen. */
async function checkTools(name, page, show) {
  const say = (what) => `${name}: ${what}`;
  const count = `document.querySelector("#find-count").textContent`;
  const marks = `document.querySelectorAll(".textLayer .highlight").length`;
  const search = async (text) => {
    await page.press("Control+f");
    await page.type(text);
  };
  await show("paper");

  await search("luan");
  check(say("a search ignores accents and case"), await page.until(`${count} === "1 of 3"`), await page.run(count));
  check(say("what was found is marked"), await page.until(`${marks} > 0`));
  await page.press("Enter");
  check(say("Enter goes to the next one"), await page.until(`${count} === "2 of 3"`), await page.run(count));
  const inView = `(() => {
    const found = document.querySelector(".textLayer .highlight.selected")?.getBoundingClientRect();
    const around = document.querySelector(".slot").getBoundingClientRect();
    return !!found && found.top >= around.top && found.bottom <= around.bottom;
  })()`;
  check(say("the one found is in view"), await page.until(inView));

  await page.run(`${scrollTop} += 60`);
  await pause(300);
  const top = await page.run(scrollTop);
  await show("longer");
  const kept = (await page.until(`${count} === "2 of 3" && ${marks} > 0`)) && (await pause(SETTLED), true);
  const after = await page.run(scrollTop);
  check(say("a refresh keeps the search"), kept, await page.run(count));
  check(say("a refresh during a search keeps the place"), Math.abs(after - top) < 3, [top, after]);

  // The match is on page 2, out of view.
  await page.run(`${scrollTop} = 0`);
  await pause(300);
  await show("paper");
  await page.until(`${count}.endsWith("of 3")`);
  await pause(SETTLED);
  check(say("a refresh away from the match keeps the place too"), (await page.run(scrollTop)) < 3, await page.run(scrollTop));
  await page.press("Enter");
  await page.until(`${count} === "1 of 3"`);

  await search("nowhere");
  check(say("nothing found is said"), await page.until(`${count} === "No results"`), await page.run(count));
  await search("luận");
  check(say("a search starts at the page on screen"), await page.until(`${count} === "1 of 3"`), await page.run(count));
  await page.press("Shift+Enter");
  check(say("Shift+Enter goes back, around the end"), await page.until(`${count} === "3 of 3"`), await page.run(count));
  for (const text of ["f(x", "x[1]", "\\", "*y"]) {
    await search(text);
    check(say(`"${text}" is searched as it is`), await page.until(`${count} === "1 of 1"`), await page.run(count));
  }
  await page.press("Escape");
  const closed = `document.getElementById("find").hidden && ${marks} === 0`;
  check(say("Esc closes the search and removes the marks"), await page.until(closed));
  check(say("Esc gives the PDF the focus"), await page.run(`!!document.activeElement.closest(".slot")`));

  await show("paper");
  // Halfway down page 3, as a part of the page: the pages get narrower beside the outline.
  const third = `document.querySelectorAll(".page")[2]`;
  await page.run(`${scrollTop} = ${third}.offsetTop + ${third}.offsetHeight / 2`);
  await pause(300);
  const part = `(${scrollTop} - ${third}.offsetTop) / ${third}.offsetHeight`;
  await page.run(`window.wide = ${third}.offsetWidth; document.querySelector("[data-tool=outline]").click()`);
  await page.until(`${third}.offsetWidth < wide`);
  await pause(300);
  check(say("the outline does not move the PDF"), Math.abs((await page.run(part)) - 0.5) < 0.01, await page.run(part));
  const titles = `[...document.querySelectorAll("#outline button")].map((item) => item.textContent).join("|")`;
  await page.until(`${titles} !== ""`);
  const listed = await page.run(titles);
  check(say("the outline lists the headings"), listed === "1 First|2 Second|2.1 Inner|3 Third" ||
    listed === "First|Second|Inner|Third", listed);
  const nested = await page.run(`document.querySelectorAll("#outline ul ul button").length`);
  check(say("the outline is nested"), nested === 1, nested);
  await page.run(`[...document.querySelectorAll("#outline button")].at(-1).click()`);
  const place = `document.querySelector("[data-control=place]").textContent`;
  check(say("a heading goes to its page"), await page.until(`${place} === "4 / 5"`), await page.run(place));
  await show("longer");
  check(say("the outline stays open and is new after a refresh"), await page.until(`${titles}.endsWith("Fourth")`));
  await show("long");
  const none = "This PDF has no outline. LaTeX adds one when the document uses the hyperref package.";
  check(say("a PDF without an outline is explained"),
    await page.until(`document.getElementById("outline").textContent.trim() === ${JSON.stringify(none)}`));
  await page.run(`document.querySelector("[data-tool=outline]").click()`);
  check(say("the outline closes"), await page.run(`document.getElementById("outline").hidden`));

  if (shots) {
    await show("longer");
    await page.run(`document.querySelector("[data-tool=outline]").click()`);
    await search("luan");
    await page.until(`${marks} > 0`);
    for (const dark of [false, true]) {
      await page.run(`stand.say({ op: "dark", on: ${dark} })`);
      for (const width of [900, 400]) {
        await page.resize(width);
        await pause(SETTLED);
        await page.press("Enter");
        await pause(SETTLED);
        await page.shoot(`${name}-${width}-${dark ? "dark" : "light"}`);
      }
    }
    await page.resize(900);
    await page.run(`stand.say({ op: "dark", on: false })`);
  }

  await page.run(`document.querySelector("[data-tool=dark]").click()`);
  const sent = await page.run("stand.sent.at(-1)");
  check(say("the dark button is remembered"), sent.op === "dark" && sent.on === true, sent);
  const filter = `getComputedStyle(document.querySelector(".page canvas")).filter`;
  check(say("the pages are dark"), await page.until(`${filter}.includes("invert")`), await page.run(filter));
  await page.run(`stand.say({ op: "dark", on: false })`);
  check(say("the plugin turns them light"), await page.until(`${filter} === "none"`), await page.run(filter));
  await page.run(`stand.say({ op: "dark", on: true })`);
  check(say("the plugin turns them dark"), await page.until(`${filter}.includes("invert")`), await page.run(filter));
}

async function openTab() {
  const page = await open("pdf.html");
  await page.until("stand.ready()");
  return page;
}

async function showInTab(page, name) {
  await page.run(`window.old = document.querySelector(".slot"); stand.file = "/pdf/${name}.pdf"; stand.change()`);
  await page.until(`document.querySelector(".slot") !== old && ${shows(5)}`);
}

async function openPreview() {
  const page = await open("preview.html");
  await page.until("stand.sent.length > 0");
  return page;
}

async function showInPreview(page, name, more = {}) {
  await page.run(`window.old = document.querySelector(".slot"); stand.file = "/pdf/${name}.pdf";
    if (old) stand.state({ hasPdf: true, status: "running" });
    stand.state(${JSON.stringify({ hasPdf: true, ...more })})`);
  await page.until(`document.querySelector(".slot") !== old && ${shows(5)}`);
}

/** What TeX's own `synctex` says, as pairs of a name and a value; the first of each name. */
async function synctex(...args) {
  const { stdout } = await promisify(execFile)("synctex", args, { cwd: work });
  return Object.fromEntries([...stdout.matchAll(/^(\w+):(.*)$/gm)].reverse().map(([, name, value]) => [name, value.trim()]));
}

/** Double-clicks in the PDF. `show` as above. */
async function checkClicks(name, page, show) {
  const say = (what) => `${name}: ${what}`;
  const picked = (jump) => jump?.word?.text.slice(jump.word.start, jump.word.end);
  const jumps = () => page.run(`stand.sent.filter((message) => message.op === "jump")`);
  await show("paper");
  const line = documents.paper.split("\n").findIndex((text) => text.includes("Inner")) + 1;
  const told = await synctex("view", "-i", `${line}:0:paper.tex`, "-o", "paper.pdf");
  /** The rectangle of `text` on screen, after scrolling there. */
  const find = async (selector, text) => {
    const found = `[...document.querySelectorAll(${JSON.stringify(selector)})].find((one) => one.textContent.includes(${JSON.stringify(text)}))`;
    await page.run(`document.querySelectorAll(".page")[1].scrollIntoView()`);
    await page.until(`!!${found}`);
    await page.run(`${found}.scrollIntoView({ block: "center", inline: "center" })`);
    await pause(300);
    // PDF.js hides the text while it draws a page again.
    await page.until(`(([, page]) => !page.classList.contains("loading") && page.querySelector(".textLayer")?.hidden === false)(document.querySelectorAll(".page"))`);
    return page.run(`(({ x, y, width, height }) => ({ x, y, width, height }))(${found}.getBoundingClientRect())`);
  };
  for (const zoom of ["fitting", "enlarged"]) {
    const word = await find(".textLayer span", "The word");
    await page.doubleClick({ x: word.x + 3, y: word.y + word.height / 2 });
    const jump = (await jumps()).at(-1);
    const right = jump?.page === 2 && Math.abs(jump.x - Number(told.h)) < 3 &&
      jump.y < Number(told.v) + 2 && jump.y > Number(told.v) - 12;
    check(say(`a double-click sends its place, ${zoom}`), right, [jump, told]);
    check(say(`and the word with the text around it, ${zoom}`),
      picked(jump) === "The" && jump.word.text.includes("Inner\nThe word Luận and luận again, and Section 1."), jump?.word);
    const source = await synctex("edit", "-o", `${jump?.page}:${jump?.x}:${jump?.y}:paper.pdf`);
    check(say(`synctex finds the line there, ${zoom}`), Number(source.Line) === line, source);
    for (let i = 0; i < 4; i++) await page.run(`document.querySelector("[data-control=in]").click()`);
    await pause(SETTLED);
  }
  await page.run(`document.querySelector("[data-control=fit]").click()`);
  await pause(SETTLED);
  // A match of the search is a piece of its own in the page.
  await page.press("Control+f");
  await page.type("ord");
  await page.until(`!!document.querySelector(".textLayer .highlight")`);
  await page.press("Escape");
  const text = await find(".textLayer span", "The word");
  await page.doubleClick({ x: text.x + text.width * 0.12, y: text.y + text.height / 2 });
  const second = (await jumps()).at(-1);
  check(say("a word in the middle of a line is sent"), picked(second) === "word", second?.word);
  const before = (await jumps()).length;
  await pause(SETTLED);
  await page.until(`!!document.querySelector(".annotationLayer a")`);
  const link = await find(".annotationLayer section", "");
  await page.doubleClick({ x: link.x + link.width / 2, y: link.y + link.height / 2 });
  const place = `document.querySelector("[data-control=place]").textContent`;
  check(say("a link is followed"), await page.until(`${place}.startsWith("1")`), await page.run(place));
  const edge = await page.run(`(({ right, top }) => ({ x: right - 25, y: top + 100 }))(document.getElementById("pages").getBoundingClientRect())`);
  await page.run(`document.querySelector("[data-control=out]").click()`);
  await pause(300);
  await page.doubleClick(edge);
  await page.press("Control+f");
  await page.type("word");
  await page.doubleClick(await page.run(`(({ x, y }) => ({ x: x + 15, y: y + 10 }))(document.querySelector("#find input").getBoundingClientRect())`));
  await page.press("Escape");
  check(say("a link, the margin and the search bar send no jump"), (await jumps()).length === before, (await jumps()).slice(before));
  await page.run(`document.querySelector("[data-control=fit]").click()`);
}

/** Web links go to the plugin, once for each click, and the page stays where it is. */
async function checkLinks(name, page) {
  const say = (what) => `${name}: ${what}`;
  const sent = (op) => page.run(`stand.sent.filter((message) => message.op === "${op}")`);
  const at = (url) => `[...document.querySelectorAll(".annotationLayer a")].find((link) => link.href === "${url}")`;
  const middle = async (url) => {
    if (!(await page.until(`!!${at(url)}`))) return check(say(`${url} is a link`), false);
    return page.run(`(({ x, y, width, height }) => ({ x: x + width / 2, y: y + height / 2 }))(${at(url)}.getBoundingClientRect())`);
  };
  const [site, person, plain] = ["https://example.com/a?b=1&c=2", "mailto:a@example.com", "https://example.org/plain"];
  const [where, jumps] = [await page.run("location.href"), (await sent("jump")).length];
  const expected = [];
  for (const url of [site, person, plain]) {
    const point = await middle(url);
    if (!point) continue;
    await page.click(point);
    expected.push(url);
    const urls = (await sent("link")).map((message) => message.url);
    check(say(`a click sends ${url}`), urls.join(" ") === expected.join(" "), urls);
  }
  check(say("a link says where it goes"), (await page.run(`${at(site)}?.title`)) === site, await page.run(`${at(site)}?.title`));
  // Two clicks close together are the reader's one wish.
  await pause(SETTLED);
  await page.doubleClick(await middle(site));
  expected.push(site);
  check(say("a double-click sends it once"), (await sent("link")).length === expected.length, await sent("link"));
  await page.run(`${at(site)}.focus()`);
  await page.press("Enter");
  expected.push(site);
  check(say("Enter sends it"), (await sent("link")).length === expected.length, await sent("link"));
  check(say("links send no jump"), (await sent("jump")).length === jumps);
  check(say("the page stays"), (await page.run("location.href")) === where);
}

/** Jumps from the source: the preview shows and marks a place. */
/** The button, and the places that the plugin sends while it is on. */
async function checkFollow() {
  const page = await openPreview();
  const pressed = () => page.run(`document.querySelector("[data-tool=follow]").getAttribute("aria-pressed")`);
  await showInPreview(page, "paper");
  check("following is off at first", (await pressed()) === "false");
  await page.run(`document.querySelector("[data-tool=follow]").click()`);
  const sent = await page.run("stand.sent.at(-1)");
  check("the choice to follow is sent", sent.op === "follow" && sent.on === true, sent);
  check("the button shows it", (await pressed()) === "true");
  await page.run(`stand.say({ op: "follow", on: false })`);
  check("another preview turns it off", (await pressed()) === "false");
  await page.run(`stand.state({ hasPdf: true, follow: true })`);
  check("the preview opens with the remembered choice to follow", (await pressed()) === "true");
  await page.shoot("follow");

  const place = { page: 2, x: 150, y: 300, width: 200, height: 12 };
  const follow = (more) =>
    page.run(`stand.say(${JSON.stringify({ op: "reveal", follow: true, target: "/p/abc.tex", ...place, ...more })})`);
  const top = () => page.run(scrollTop);
  /** How far the mark is below the top of the view, and above its end. */
  const mark = () =>
    page.run(`(() => {
      const mark = document.querySelector(".mark")?.getBoundingClientRect();
      const view = document.querySelector(".slot").getBoundingClientRect();
      return mark && { above: mark.top - view.top, below: view.bottom - mark.bottom };
    })()`);
  const isCentred = (seen) => !!seen && Math.abs(seen.above - seen.below) < 5;

  await page.run(`${scrollTop} = 0`);
  await follow();
  check("a place out of view is scrolled to", isCentred(await mark()), await mark());
  const there = await top();
  await follow({ y: 350 });
  check("a place in view is marked where it is", (await top()) === there && (await mark())?.above > 0, await mark());
  // Moves the last place half over the edge.
  await page.run(`${scrollTop} += ${(await mark()).above + 5}`);
  await follow({ y: 350 });
  check("a place partly in view is scrolled to", isCentred(await mark()), await mark());
  await follow({ y: 100, height: 600 });
  check("a place larger than the view is scrolled to", isCentred(await mark()), await mark());
  check("following is not answered", !(await page.run(`stand.sent.some((message) => message.op === "revealed")`)));

  await pause(1700);
  const before = await top();
  await follow({ target: "/p/other.tex", page: 4 });
  await page.run(`document.getElementById("pages").style.display = "none"`);
  await follow({ page: 4 });
  await page.run(`document.getElementById("pages").style.display = ""`);
  await pause(200);
  check("another document and a hidden preview stay", (await mark()) === undefined || (await mark()) === null, await mark());
  check("and don't scroll", Math.abs((await top()) - before) < 2, [before, await top()]);
}

async function checkReveal(page, show) {
  const area = { page: 4, x: 150, y: 400, width: 200, height: 12 };
  const reveal = (id, more) =>
    `stand.say(${JSON.stringify({ op: "reveal", id, target: "/p/abc.tex", ...area, ...more })})`;
  const answered = (id) => page.run(`stand.sent.some((message) => message.op === "revealed" && message.id === ${id})`);
  // The mark's rectangle in points from the top left of its page, and its distance from the middle of the view.
  const mark = `(() => {
    const mark = document.querySelector(".mark")?.getBoundingClientRect();
    if (!mark) return null;
    const page = [...document.querySelectorAll(".page")].findLast((page) => page.getBoundingClientRect().top < mark.top);
    const sheet = page.querySelector(".canvasWrapper")?.getBoundingClientRect();
    if (!sheet) return null;
    const view = document.querySelector(".slot").getBoundingClientRect();
    const scale = sheet.width / 612;
    return {
      page: Number(page.dataset.pageNumber),
      x: (mark.x - sheet.x) / scale, y: (mark.y - sheet.y) / scale,
      width: mark.width / scale, height: mark.height / scale,
      off: Math.abs((mark.top + mark.bottom) / 2 - (view.top + view.bottom) / 2),
    };
  })()`;
  await show("paper");
  await page.run(`${scrollTop} = 0`);
  await page.run(reveal(1, { target: "/p/other.tex" }));
  await pause(200);
  check("a jump in another document is ignored", !(await answered(1)) && (await page.run(mark)) === null);
  await page.run(reveal(2));
  check("the preview answers a jump", await answered(2));
  await page.until(`!!(${mark})`);
  const seen = await page.run(mark);
  const near = (a, b) => Math.abs(a - b) < 4;
  check("the place is marked", seen?.page === 4 && ["x", "y", "width", "height"].every((key) => near(seen[key], area[key])), seen);
  check("the place is in the middle", seen?.off < 5, seen);
  await pause(2000);
  check("the mark goes away", (await page.run(mark)) === null);

  await page.run(`${scrollTop} = 0; window.old = document.querySelector(".slot"); stand.file = "/pdf/longer.pdf";
    stand.state({ hasPdf: true, status: "running" }); stand.state({ hasPdf: true }); ${reveal(3, { page: 5 })}`);
  check("a jump while the PDF loads is answered at once", await answered(3));
  const drawn =  await page.until(`document.querySelector(".slot") !== old && (${mark})?.page === 5`);
  check("and done once it is drawn", drawn);

  await show("frequent");
  await page.press("Control+f");
  await page.type("zz");
  const count = `document.querySelector("#find-count").textContent`;
  await page.until(`${count} === "1 of 600"`);
  await page.press("Shift+Enter");
  await page.until(`${count} === "600 of 600"`);
  await page.run(`{ const read = stand.read; stand.read = async () => new Uint8Array([...(await read()), 10]); }`);
  const start = Date.now();
  await show("frequent");
  await page.until(`${count}.endsWith("of 600")`);
  await pause(300);
  await page.run("1");
  const took = Date.now() - start;
  check("a refresh is quick with many matches", took < 3000, took);
  await page.press("Escape");
}

/** A page that has no PDF to show does not answer a jump, so that the plugin can say so. */
async function checkNoPdf() {
  const page = await openPreview();
  await page.run(`openidea.postMessage = (text) => {
    const message = JSON.parse(text);
    stand.sent.push(message);
    if (message.op !== "load") return;
    stand.say({ op: "unreadable", to: message.from, pdf: message.pdf, message: "It is too large.", tooLarge: true });
  }`);
  await page.run(`stand.state({ hasPdf: true })`);
  await page.run(`stand.say({ op: "reveal", id: 9, target: "/p/abc.tex", page: 1, x: 1, y: 1, width: 9, height: 9 })`);
  await pause(200);
  const answered = await page.run(`stand.sent.some((message) => message.op === "revealed")`);
  check("without a PDF on screen a jump is not answered", !answered);
}

async function checkTabTools() {
  const page = await openTab();
  check("a tab has no button to follow", await page.run(`!document.querySelector("[data-tool=follow]")`));
  check("the tab asks whether pages are dark", await page.run(`stand.sent.some((message) => message.op === "hello")`));
  await checkTools("tab", page, (name) => showInTab(page, name));
}

async function checkTabClicks() {
  const page = await openTab();
  await checkClicks("tab", page, (name) => showInTab(page, name));
}

async function checkPreviewClicks() {
  const page = await openPreview();
  await checkClicks("preview", page, (name) => showInPreview(page, name));
  const jump = await page.run(`stand.sent.find((message) => message.op === "jump")`);
  check("the preview says which PDF was clicked", jump?.pdf === "/p/abc.pdf", jump);
  await checkReveal(page, (name) => showInPreview(page, name));
}

async function checkTabLinks() {
  const page = await openTab();
  await showInTab(page, "linked");
  await checkLinks("tab", page);
}

async function checkPreviewLinks() {
  const page = await openPreview();
  await showInPreview(page, "linked");
  await checkLinks("preview", page);
}

async function checkPreviewTools() {
  const page = await openPreview();
  const words = { text: 1100, headings: 34, notes: 100 };
  await checkTools("preview", page, async (name) => {
    await showInPreview(page, name, { words });
  });
  const label = await page.run(`[document.getElementById("words").textContent, document.getElementById("words").title]`);
  check("the words are counted", label[0] === "1,234 words", label);
  check("the words are split", label[1] === "Text 1,100 · Headings 34 · Captions and footnotes 100", label);
  await page.run(`stand.state({ hasPdf: true, words: null, dark: true })`);
  check("words that can't be counted are not shown", await page.run(`document.getElementById("words").hidden`));
  await page.run(`stand.state({ hasPdf: true, dark: false })`);
  check("the preview opens with the remembered choice",
    await page.run(`getComputedStyle(document.querySelector(".page canvas")).filter === "none"`));
}

try {
  const all = await Promise.allSettled([checkTab(), checkPreview(), checkTabTools(), checkPreviewTools(), checkTabClicks(), checkPreviewClicks(), checkFollow(), checkNoPdf()]);
  // Not with the others: the more pages draw at once, the less the time of a click is certain.
  all.push(...(await Promise.allSettled([checkTabLinks(), checkPreviewLinks()])));
  for (const { reason } of all) if (reason) throw reason;
} catch (error) {
  check("the checks run to their end", false, error.stack);
}
check("no script errors", scriptErrors.length === 0, scriptErrors);
check("no policy violation", violations.length === 0, violations);

await call("Browser.close");
await new Promise((done) => (browser.exitCode === null ? browser.once("exit", done) : done()));
server.close();
// The browser's helpers can hold its profile a little longer.
await rm(work, { recursive: true, force: true, maxRetries: 20, retryDelay: 200 }).catch(() => {});
console.log(failures ? `${failures} failed` : "all passed");
process.exit(failures ? 1 : 0);
