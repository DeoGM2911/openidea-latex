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

const documents = {
  short: String.raw`\documentclass{article}\begin{document}Hi\end{document}`,
  long: String.raw`\documentclass{article}\begin{document}1\newpage 2\newpage 3\newpage 4\newpage 5\end{document}`,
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
        problems: [], message: null, view: null, dark: false, words: null, ...more,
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
  ["--headless=new", "--remote-debugging-port=0", `--user-data-dir=${join(work, "profile")}`, "--no-first-run", "about:blank"],
  { stdio: ["ignore", "ignore", "pipe"] },
);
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
  await ask("Emulation.setDeviceMetricsOverride", { width, height: 700, deviceScaleFactor: 1, mobile: false });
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
    text: (selector) => page.run(`document.querySelector(${JSON.stringify(selector)}).textContent`),
  };
  await page.until("!!window.stand?.sent");
  return page;
}

/** True when one PDF of `count` pages is on screen, and no other is being drawn. */
const shows = (count) =>
  `document.querySelectorAll(".slot").length === 1 && document.querySelectorAll(".page").length === ${count}`;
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

try {
  await Promise.all([checkTab(), checkPreview()]);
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
