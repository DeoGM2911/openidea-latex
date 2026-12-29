# LaTeX live preview for OpenIDEA: design

Status: approved with one correction, now included: with no main document, `abc.tex` compiles to
`abc.pdf` (2026-12-28)

## Why

OpenIDEA highlights `.tex` files and runs TexLab, but you have to leave the IDE to compile
and to see the PDF. The goal is an Overleaf-like loop: press Compile, get a PDF with the same
name, see it beside the source, and have it update when the source changes.

Stated by the user: compile and preview matter most; `.bib` support comes after them; TexLab is
the base. Items marked *(call)* are proposals the user can change.

## Goals (version 1)

1. **Compile** from a button above the editor, a shortcut or the command search. The PDF
   has the same name and folder as the compiled file: `abc.tex` produces `abc.pdf`.
2. **Preview** the PDF beside the source, with page navigation, zoom and fit-to-width. A refresh
   keeps the page, scroll position and zoom.
3. **Recompile on save.** A setting turns it off. OpenIDEA does not save while typing by default; its
   setting "Save files if the IDE is idle for" (1 second) gives the live update, and the preview says
   when typing is not saved yet. (Chosen by the user on 2026-12-28 over letting the plugin save, which
   needs the high-risk `ide.commands` permission.)
4. **Show errors** in the preview, the editor and the Problems view. Clicking one opens its line.
5. **Open any `.pdf`** in the same viewer, in its own tab.

Bibliographies already appear in the PDF in version 1, because `latexmk` runs BibTeX or Biber.

## Not in version 1

- `.bib` highlighting and completion: the next piece of work.
- Jumping between source and PDF (SyncTeX). Version 1 passes `-synctex=1`, so the data is there.
- TeXiFy's inspections, intentions and other tools.
- Compiling unsaved text, and remote projects.

## Must not happen

- Existing completion and navigation from TexLab get worse or are replaced.
- A slow or broken compile freezes the editor or blanks the preview.
- A document gets to run arbitrary programs because the plugin enabled shell escape.

## Approaches

| Approach | Trade-off |
| --- | --- |
| **1. Preview beside the source (chosen by the user)** | Closest to Overleaf; the most work |
| 2. PDF in its own tab | Simpler, but the user arranges the windows |
| 3. External viewer | Least work, but the preview is outside the IDE |

Porting TeXiFy's code was ruled out: it is Kotlin on IntelliJ's APIs, and OpenIDEA plugins are
sandboxed WebAssembly.

## What the user sees

```
[▶ Compile]                 │  main.pdf   ◀ 1/4 ▶   − 100% +   ⟳ Compiling…
\section{Intro}             │  ┌────────────────────────────┐
Hello \cite{knuth}          │  │ 1  Intro                   │
\foo                        │  │ Hello [1]                  │
                            │  └────────────────────────────┘
                            │  ✗ main.tex:12  Undefined control sequence
```

- Opening a `.tex` file shows an existing PDF at once, or a Compile prompt if there is none.
  Opening a file does not start a compile *(call)*.
- **Errors.** LaTeX often still writes a PDF after an error. The preview shows it with the error
  list, as Overleaf does. If no new PDF is written, the previous one stays *(call)*.
- **Missing setup.** If `latexmk` is missing, not approved or changed, the preview says which and
  what to do.

## Which file gets compiled

With no main document, the open file is compiled: `abc.tex` gives `abc.pdf` (the user's rule). A main
document exists only in these cases, first match wins:

1. The open file names one with `% !TeX root = …` at its top.
2. One was chosen with **Set as Main File** (remembered per project, undone with **Clear Main File**).
3. The open file has no `\documentclass`, and exactly one file with `\documentclass` in its folder or a
   parent folder includes it through `\input`, `\include` or `\subfile`, directly or through other
   files *(call)*.

The preview's title always names the PDF on show.

Saving a `.tex`, `.bib`, `.sty` or `.cls` file recompiles the document on show.

## Parts

- **Plugin code (Rust to WebAssembly).** Picks the main file, runs `latexmk`, reads errors from the
  `.log` file, publishes problems and sends the PDF to the preview.
- **Preview page.** PDF.js (Apache-2.0), bundled in the plugin; it needs no network.
- **TexLab.** Unchanged. It keeps completion, navigation and its own checks.

Compile command, run in the compiled file's folder:

```
latexmk -cd -pdf -synctex=1 -interaction=nonstopmode -file-line-error abc.tex
```

- An engine setting offers pdfLaTeX (default), XeLaTeX and LuaLaTeX. A project's `.latexmkrc` is
  still read by `latexmk`.
- Helper files (`.aux`, `.log`, …) stay beside the source, as `latexmk` does by default. A
  **Clean Helper Files** command runs `latexmk -c` *(call)*.
- One compile runs at a time per document. Saves during a compile lead to one more run after it.
- The compile runs as a separate process that the plugin polls, so long documents are not cut off
  by the plugin's 60-second call limit. A Stop button ends it.

## Permissions

| Permission | Why |
| --- | --- |
| `process:latexmk` (high risk) | Runs the compiler |
| `project.read` | Finds the main file, reads the PDF, publishes problems |
| `events` | Hears about saves |
| `storage` | Remembers the main file |

`.latexmkrc` can run code, so the plugin compiles only in projects trusted in OpenIDEA. The plugin
never passes `-shell-escape`.

## Known limits

- The side preview reads PDFs up to 16 MiB, OpenIDEA's limit for a plugin read. Larger ones can be
  opened in a tab, up to 64 MiB. Messages to the page are capped at 8 MiB, so the PDF is sent in
  chunks.
- After a TeX Live update replaces `latexmk`, OpenIDEA asks for approval again.
- OpenIDEA's plugin API is a preview.

## Identity *(call)*

- Id `deogm2911.latex`, name "LaTeX Live Preview", MIT licence.
- This folder becomes the plugin's own git repository, to be published as `openidea-latex`.
- The README credits TeXiFy-IDEA as inspiration and says the plugin is not affiliated with it.
  Any code or data reused later keeps TeXiFy's MIT notice.

## Build order

1. **Prove the risky parts:** OpenIDEA starts `latexmk`, and PDF.js renders a PDF in the
   sandboxed page.
2. Compile button, main-file choice and error list.
3. Preview, refresh in place and recompile on save.
4. The `.pdf` tab viewer.
5. README, signed package and registry files. Publishing waits for the user's go-ahead.

## Done when

- Automated tests cover the main-file rules, error parsing, queued saves and PDF chunking.
- In OpenIDEA on the user's machine: Compile on `abc.tex` creates `abc.pdf`; an edit appears in the preview
  without another click and without losing the page; an error shows and opens the right line; a
  multi-file project with a bibliography compiles from a chapter file.
- `openidea-plugin check` passes on the package.

## Checked so far

Tested here with TeX Live 2024 (`latexmk` 4.85): PDF and bibliography from one command, 17.6 s cold
and 3.5 s after an edit; an undefined command exits with code 12, still writes a PDF and prints
`./bad.tex:2: Undefined control sequence.` The API points come from OpenIDEA's docs and source.
Not tested yet: anything running inside OpenIDEA, which is why build step 1 comes first.

## Left to the builder

Shortcut choice, icon, toolbar styling within OpenIDEA's theme, polling interval, chunk size.
