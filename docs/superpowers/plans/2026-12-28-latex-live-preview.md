# LaTeX Live Preview Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** An OpenIDEA plugin that compiles the open `.tex` file and shows its PDF beside the source, updating on every save.

**Architecture:** A Rust/WebAssembly plugin picks the file to compile, runs `latexmk` as a polled child process, and reads errors from the `.log`. A sandboxed web page in a split editor renders the PDF with PDF.js; the two exchange JSON messages. Rules, parsing and queueing are plain Rust with no IDE calls, so they are tested directly.

**Tech Stack:** Rust 2024 (`wasm32-wasip2`), `openidea-plugin` SDK tag `v0.1.63`, `serde_json`, `pdfjs-dist` 6.5.438, `esbuild`, Node's test runner.

**Spec:** `docs/superpowers/specs/2026-12-28-latex-live-preview-design.md`

## Global Constraints

- Plugin id `deogm2911.latex`, name "LaTeX Live Preview", MIT licence, `engines.openidea = "^1.26"` (the API of OpenIDEA 0.1.63, the user's version).
- Capabilities, all required: `process:latexmk`, `project.read`, `events`, `storage`. No others without asking the user.
- With no main document, `abc.tex` gives `abc.pdf` in the same folder.
- Never pass `-shell-escape`. Never contribute or change a language server.
- No network use by the plugin or its page. The page bundle is not minified (registry rule).
- PDFs over 16 MiB are not read for the side preview. Messages to the page stay under 8 MiB.
- Paths are compared with `/` separators. File names may contain spaces and non-English letters.
- The signing key `~/.openidea/deogm2911.key` is never printed, copied into the repo or committed.
- Nothing is pushed or published without the user's go-ahead.

## Facts found while planning

- `latexmk` starts in the project root, so `-cd` is needed to compile in the file's folder.
- With `-cd`, a `.latexmkrc` in the file's folder is ignored unless passed with `-r`.
- TeX wraps log lines at 79 characters, which breaks long paths. `max_print_line=1000` prevents it.
- The IDE rebuilds a preview on tab switches, so the plugin must remember page, scroll and zoom.
- An idle plugin is unloaded after 5 minutes along with its processes, unless a detached task is open.

## Files

| File | Responsibility |
| --- | --- |
| `Cargo.toml`, `plugin.toml`, `settings.schema.json`, `icon.svg`, `.gitignore`, `LICENSE`, `NOTICE` | Package |
| `src/lib.rs` | Connects IDE commands, events and messages to the modules below |
| `src/target.rs` | Which file to compile |
| `src/latexmk.rs` | Command line and log parsing |
| `src/jobs.rs` | One compile at a time per document, plus one queued |
| `src/pdf.rs` | Splits a PDF into message-sized parts |
| `web-src/viewer.js` | PDF.js viewer: load, page, zoom, swap without blanking |
| `web-src/preview.js`, `web/preview.html` | Side preview: status, errors, Compile and Stop |
| `web-src/tab.js`, `web/pdf.html` | `.pdf` tab |
| `web-src/logic.js`, `web-src/logic.test.js` | Page logic without a browser |
| `web-src/build.mjs`, `web-src/package.json` | Builds `web/*.js` and copies PDF.js's fonts and maps |

## Messages

Page to plugin (JSON, each with `from`, a random page id):

| `op` | Fields | Meaning |
| --- | --- | --- |
| `open` | | Page loaded; send its state |
| `compile` | | Compile button in the page |
| `stop` | | Stop the running compile |
| `saved` | `seq` | This live page heard save number `seq` |
| `load` | `pdf` | Send this PDF |
| `goto` | `file`, `line` | Open an error's line (`line` is 1-based) |
| `view` | `pdf`, `page`, `top`, `zoom` | Remember the position |

Plugin to page:

| `op` | Fields |
| --- | --- |
| `state` | `target`, `pdf`, `hasPdf`, `status` (`idle`, `running`, `done`, `failed`), `problems`, `message`, `view`; `to` when it answers one page |
| `saved` | `seq` (sent to all pages; only live ones answer) |
| `part` | `to`, `pdf`, `index`, `count`, `data` (base64) |

## Review Focus

1. A file in a folder with spaces or Vietnamese letters: it compiles and errors open the right line. (Tasks 2, 3)
2. Two unrelated documents in one folder: `abc.tex` is not redirected to `main.tex`. (Task 2)
3. The user keeps typing during a long compile: one more compile runs after it, not a pile. (Task 4)
4. A half-typed command breaks a compile: the preview keeps showing pages. (Tasks 4, 5)
5. The document gets shorter than the page being viewed: the preview goes to the last page. (Task 5)

---

### Task 1: Trial of the risky parts

Proves that OpenIDEA can start `latexmk` and that PDF.js works in the sandboxed page. The package skeleton is kept; the trial command is removed in Task 4.

**Files:** Create `Cargo.toml`, `plugin.toml`, `icon.svg`, `.gitignore`, `LICENSE`, `src/lib.rs`, `web-src/package.json`, `web-src/build.mjs`, `web-src/viewer.js`, `web-src/preview.js`, `web/preview.html`

**Interfaces — Produces:**
- `web-src/viewer.js`: `export async function createViewer(container: HTMLElement): Promise<Viewer>`, where `Viewer` has `show(bytes: Uint8Array): Promise<void>`
- `npm run build` in `web-src/` writes `web/preview.js` and `web/pdfjs/`
- View id `preview`

- [ ] **Step 1:** Run `git init -b main`. `.gitignore`: `/target`, `/dist`, `/web/*.js`, `/web/pdfjs`, `node_modules`, `*.key`, `*.oiplugin`. Commit the existing `docs/` and `registry/`.
- [ ] **Step 2:** Run `rustup target add wasm32-wasip2`. Create the package: crate types `cdylib` and `rlib`, the constraints above, custom editor `preview` (`patterns = ["*.tex"]`, `priority = "default"`, `layout = "split"`, `web = "web/preview.html"`), and command `trial`.
- [ ] **Step 3:** `trial` runs `latexmk -cd -pdf -interaction=nonstopmode <open file>` with `host::run_command` inside `host::begin_task`, then sends the PDF to the page in one message.
- [ ] **Step 4:** `createViewer` uses `PDFViewer` from `pdfjs-dist/web/pdf_viewer.mjs`. Try a module worker first; if the sandbox refuses it, import the worker module on the main thread through `globalThis.pdfjsWorker`. Load character maps, standard fonts and wasm from `web/pdfjs/`. Record in a comment which way worked.
- [ ] **Step 5:** Run `npm install && npm run build` in `web-src/`, then `openidea-plugin build` and `openidea-plugin link`. Expected: `check` passes and lists only the four capabilities.
- [ ] **Step 6 (needs the user):** In OpenIDEA, reload plugins, accept the permissions, open a sample `.tex` and run the trial command. Expected: the PDF shows beside the source. If either part fails, stop and bring the finding to the user before Task 2.
- [ ] **Step 7:** Commit `feat: prove latexmk and PDF.js run inside OpenIDEA`.

### Task 2: Which file to compile

**Files:** Create `src/target.rs` (tests inside it); modify `src/lib.rs`

**Interfaces — Produces:**

```rust
pub trait Files {
    fn read(&self, path: &str) -> Option<String>;
    /// `.tex` files directly in `dir`, absolute, with `/` separators.
    fn tex_files(&self, dir: &str) -> Vec<String>;
}
pub fn resolve(open: &str, chosen: Option<&str>, project_root: &str, files: &impl Files) -> String;
pub fn pdf_path(tex: &str) -> String;
```

- [ ] **Step 1:** Write failing tests with an in-memory `Files`, root `C:/p`:

```rust
no_main_compiles_itself:           resolve("C:/p/abc.tex", None)  == "C:/p/abc.tex"      // abc has \documentclass
no_documentclass_still_itself:     resolve("C:/p/abc.tex", None)  == "C:/p/abc.tex"      // main.tex exists, does not include abc
root_comment_wins:                 "% !TeX root = ../main.tex" in C:/p/ch/one.tex  => "C:/p/main.tex", even with another file chosen
root_comment_to_missing_file:      falls through to the next rule
chosen_wins_over_documentclass:    resolve("C:/p/abc.tex", Some("C:/p/main.tex")) == "C:/p/main.tex"
chosen_but_deleted:                resolve("C:/p/abc.tex", Some("C:/p/gone.tex")) == "C:/p/abc.tex"
included_chapter:                  main.tex has \include{ch/one}  => ch/one.tex resolves to main.tex
included_through_another_file:     main.tex -> parts.tex -> ch/one.tex => main.tex
two_files_include_it:              => itself
commented_out_include:             "% \input{abc}" does not count; "\%\input{abc}" does
include_loop:                      a.tex and b.tex input each other => returns, no hang
backslash_paths_and_spaces:        "C:\\p\\Luận văn\\abc.tex" => "C:/p/Luận văn/abc.tex"
pdf_path("C:/p/my abc.v2.tex")     == "C:/p/my abc.v2.pdf"
```

- [ ] **Step 2:** Run `cargo test target`. Expected: fails to compile.
- [ ] **Step 3:** Implement the spec's rules in order. The root comment counts in the first 5 lines, case-insensitive. Includes are `\input`, `\include` and `\subfile`, relative to the document's folder, `.tex` optional. Search upward from the open file's folder to the project root; follow at most 200 files.
- [ ] **Step 4:** Run `cargo test target`. Expected: all pass.
- [ ] **Step 5:** Implement `Files` for `openidea_plugin::Project` in `src/lib.rs`. Commit `feat: choose the document to compile`.

### Task 3: Command line and errors

**Files:** Create `src/latexmk.rs` (tests inside it)

**Interfaces — Produces:**

```rust
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Engine { PdfLatex, XeLatex, LuaLatex }
#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct Problem { pub file: Option<String>, pub line: Option<u32>, pub message: String }

pub fn compile_args(engine: Engine, tex: &str, rc: Option<&str>) -> Vec<String>;
pub fn clean_args(tex: &str) -> Vec<String>;
pub const ENV: (&str, &str) = ("max_print_line", "1000");
pub fn parse_log(log: &[u8], dir: &str) -> Vec<Problem>;
```

- [ ] **Step 1:** Write failing tests:

```rust
assert_eq!(compile_args(PdfLatex, "C:/p/abc.tex", None),
    ["-cd", "-pdf", "-synctex=1", "-interaction=nonstopmode", "-file-line-error", "C:/p/abc.tex"]);
// XeLatex uses "-pdfxe", LuaLatex "-pdflua"; rc Some(x) puts "-r", x first; no engine yields "shell-escape"
assert_eq!(clean_args("C:/p/abc.tex"), ["-cd", "-c", "C:/p/abc.tex"]);

"./bad.tex:2: Undefined control sequence."   => file "C:/p/bad.tex", line 2, "Undefined control sequence."
"C:/x/my.sty:10: LaTeX Error: Boom."         => file "C:/x/my.sty", line 10
"./ch/Luận văn.tex:7: Missing $ inserted."   => file "C:/p/ch/Luận văn.tex"
"! Emergency stop."                          => file None, line None
"Package foo Info: at 10:30: ok"             => nothing
invalid UTF-8 bytes elsewhere in the log     => errors are still found
the same error twice                         => one Problem
more than 100 errors                         => the first 100
```

- [ ] **Step 2:** Run `cargo test latexmk`. Expected: fails to compile.
- [ ] **Step 3:** Implement. Decode with `from_utf8_lossy`. An error line's path must end in a file extension before `:<number>: `.
- [ ] **Step 4:** Run `cargo test latexmk`. Expected: all pass. Commit `feat: latexmk command line and error parsing`.

### Task 4: Compile from the IDE

**Files:** Create `src/jobs.rs` (tests inside it), `settings.schema.json`; modify `src/lib.rs`, `plugin.toml`

**Interfaces:**
- Consumes: `target::{resolve, pdf_path}`, `latexmk::{compile_args, clean_args, parse_log, ENV, Engine, Problem}`
- Produces:

```rust
pub struct Jobs<H> { /* target path -> running handle, queued flag, last save number */ }
pub enum Ask { Start, Queued, Ignored }
impl<H> Jobs<H> {
    /// `save`: the save number for a recompile on save, `None` for the Compile button.
    pub fn request(&mut self, target: &str, save: Option<u64>) -> Ask;
    pub fn started(&mut self, target: &str, handle: H);
    pub fn finished(&mut self, target: &str) -> bool;      // true: compile once more
    pub fn stop(&mut self, target: &str) -> Option<H>;     // also drops the queued run
    pub fn running(&self) -> impl Iterator<Item = (&str, &H)>;
}
```

- The `state` message, and commands `compile`, `stop`, `set-main`, `clear-main`, `clean`

- [ ] **Step 1:** Write failing `Jobs` tests: the first request is `Start`; three requests during a run give one more run; the same save number twice is `Ignored`; two documents run independently; `stop` means `finished` returns `false`; after a failed start the next request is `Start`.
- [ ] **Step 2:** Run `cargo test jobs` and see it fail, implement, run it again. Expected: all pass.
- [ ] **Step 3:** Write failing `MockHost` tests in `src/lib.rs`:
  - `set_main_is_stored_per_project` and `clear_main_removes_it`
  - `auto_compile_off_ignores_saves` (setting `compileOnSave` is `false`, a page answers `saved`, nothing starts)
  - `background_save_does_not_ask_for_approval` (state `NotApproved` gives a `state` with status `failed` and a message naming the Compile button)
  - `changed_program_explains_settings` (state `Changed` gives a message naming Settings › Plugins)
  - `goto_opens_zero_based_line` (`line: 12` calls `open_location(file, 11, 0)`)
- [ ] **Step 4:** Implement the wiring:
  - **Start:** check `host::program_state`. Only for Compile, call `approve_program` when `NotApproved`. Then `host::start` with `ENV`, and `host::begin_detached_task`. Pass `rc` when the document's folder is not the project root and holds `.latexmkrc` or `latexmkrc`.
  - **Poll:** `host::schedule("poll", 250)` while anything runs. Collect the output and keep its last 4 KiB for failures that leave no parsed error.
  - **Finish:** read the `.log` next to the document, publish its errors with `publish_diagnostics`, clear files that no longer have any, and send `state`. Status is `failed` for a non-zero exit code. `hasPdf` says whether the PDF exists.
  - **Saves:** on `FileSaved` for `.tex`, `.bib`, `.sty` or `.cls`, raise the save number and send `saved` to all pages. Compile for each page that answers.
  - **Closing:** on `ProjectClosed` or `task-cancelled`, stop the matching compiles.
- [ ] **Step 5:** In `plugin.toml`, add the five commands. `compile` has a run icon, sits in `customEditor.toolbar`, and has the shortcut `Ctrl+Alt+X` (unused in OpenIDEA's keymaps). `set-main` and `clear-main` go in `editor.context` for LaTeX files. Settings: `compileOnSave` (boolean, default `true`) and `engine` (`pdflatex`, `xelatex`, `lualatex`; default `pdflatex`). Remove `trial`.
- [ ] **Step 6:** Run `cargo test` and `openidea-plugin build`. Expected: all pass. Commit `feat: compile with latexmk and report errors`.

### Task 5: The side preview

**Files:** Create `src/pdf.rs`, `web-src/logic.js`, `web-src/logic.test.js`; modify `web-src/viewer.js`, `web-src/preview.js`, `web/preview.html`, `src/lib.rs`

**Interfaces:**
- Consumes: the messages above; `createViewer` from Task 1
- Produces:

```rust
pub const PART_BYTES: usize = 3 << 20;               // about 4 MiB as base64
pub fn parts(pdf: &[u8]) -> Vec<String>;             // base64, in order; an empty PDF gives none
```

```js
// logic.js
export class Parts { add(message) /* -> Uint8Array once complete, else null; a new load drops the old one */ }
export function restore(view, pageCount) // -> { page, top, zoom }, page limited to 1..pageCount
// viewer.js: Viewer gains
//   show(bytes, view?), position(), setZoom(value | "page-width"), goTo(page), onChange(fn)
```

- [ ] **Step 1:** Write failing Rust tests: 7 MiB gives 3 parts that decode to the same bytes; each `part` message is under 8 MiB; a PDF over 16 MiB gives a `state` message naming the limit and offering **Open in Tab**.
- [ ] **Step 2:** Write failing Node tests: parts arriving in order give the original bytes; parts of an older load are dropped; `restore({page: 9, top: 0.5, zoom: 1.2}, 4)` gives page 4; no saved view gives page 1 at `page-width`.
- [ ] **Step 3:** Run `cargo test pdf` and `node --test web-src/`. Expected: both fail. Implement `src/pdf.rs` and `logic.js`, then run them again. Expected: all pass.
- [ ] **Step 4:** Make `show` load the new PDF in a hidden second container, restore the position, and swap once the visible page is drawn. If loading fails, keep the old one. Free the replaced document.
- [ ] **Step 5:** Build the page: a top bar with the PDF's name, page back and forward, `n/total`, zoom out and in, fit width, and status with Stop; the pages; a list of errors below, each a button that sends `goto`. With no PDF, show "No PDF yet" and a Compile button. Use OpenIDEA's CSS variables, keyboard-reachable buttons and `role="status"`.
- [ ] **Step 6:** The page sends `view` 200 ms after scrolling stops. The plugin remembers it per PDF and returns it in `state`.
- [ ] **Step 7:** Run all tests and `openidea-plugin build`. Commit `feat: live PDF preview beside the source`.

### Task 6: PDFs in a tab

**Files:** Create `web-src/tab.js`, `web/pdf.html`; modify `plugin.toml`, `web-src/build.mjs`

**Interfaces — Consumes:** `createViewer` with `show`, `goTo`, `setZoom`, `position`

- [ ] **Step 1:** Add custom editor `pdf`: `patterns = ["*.pdf"]`, `priority = "default"`, `layout = "tab"`, `binary = true`, `web = "web/pdf.html"`.
- [ ] **Step 2:** The page reads `openidea.document.bytes()` and shows it with the same page and zoom controls. A damaged, password-protected or over-64 MiB file shows a plain message.
- [ ] **Step 3:** Make **Open in Tab** in the side preview call `host::open_editor(pdf, None)`.
- [ ] **Step 4:** Run `openidea-plugin build`. Expected: passes. Commit `feat: open PDF files in a tab`.

### Task 7: Check it in OpenIDEA

**Files:** Create `samples/single/abc.tex`, `samples/thesis/main.tex`, `samples/thesis/chapters/one.tex`, `samples/thesis/refs.bib`

- [ ] **Step 1:** Run in parallel: `cargo test`, `cargo clippy --all-targets -- -D warnings`, `node --test web-src/`. Then `openidea-plugin build`. Expected: all pass.
- [ ] **Step 2 (needs the user's IDE):** Check each and record the result in `docs/verification.md` with screenshots:
  - Compile on `abc.tex` creates `abc.pdf` beside it, and the preview shows it.
  - An edit appears without a click; page, scroll and zoom stay.
  - `\foo` on line 5 shows an error; clicking it opens line 5; pages stay visible. Fixing it clears the error.
  - Typing during a compile leads to one more compile. Stop works.
  - `chapters/one.tex` compiles `main.pdf` with its bibliography.
  - A folder named `Luận văn 1` works.
  - A `.pdf` opens in a tab. Light and dark themes are readable.
  - TexLab completion still works.
- [ ] **Step 3:** Fix what fails, each with a test first where one is possible. Commit `test: verify in OpenIDEA`.

### Task 8: Package for publishing

**Files:** Create `README.md`, `NOTICE`, `registry/plugins/deogm2911.latex.toml`

- [ ] **Step 1:** Write the README: what it does, that it needs TeX Live or MiKTeX with `latexmk`, each permission and why (the spec's table), limits, how to build, and credit to TeXiFy-IDEA with "not affiliated". `NOTICE` carries PDF.js's Apache-2.0 notice.
- [ ] **Step 2:** Run `openidea-plugin pack . --key ~/.openidea/deogm2911.key --publisher deogm2911`, then `openidea-plugin check` on the package. Expected: passes, signed by the public key in `registry/publishers/deogm2911.toml`.
- [ ] **Step 3:** Write the registry entry for version `0.1.0` with the package's SHA-256 and the release URL under `https://github.com/DeoGM2911/openidea-latex`. Validate it with the registry's `registry.py validate`. Expected: `ok`.
- [ ] **Step 4:** Commit `docs: README and registry entry`. Stop here. Creating the GitHub repository, pushing, making the release and opening the registry PR each wait for the user.
