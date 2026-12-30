# Version 0.2.0, PDF tools: design

Status: approved (2026-12-29)

## Why

Version 0.1 compiles and shows the PDF, but the PDF is a picture beside the text: finding the source of a sentence, or
a sentence in the PDF, is done by eye. The user asked for an Overleaf-like loop and chose five features to build next:
jumping, search, outline with dark pages, `.bib` editing and word count. All but `.bib` editing work with the
permissions the plugin already has.

Stated by the user: do the first five features of the list, leave math preview for later, and use approach A below.
Items marked *(call)* are proposals the user can change.

## Goals

1. **Jump from the PDF to the source, and from the source to the PDF.**
2. **Search** in the PDF.
3. **Outline** of the PDF.
4. **Dark pages.**
5. **Word count** of the document.

Version 0.2.0 also carries the fixes made for 0.1.1, which was never published *(call)*.

## Not in 0.2.0

- `.bib` editing: 0.3.0, because it needs the high-risk `process:texlab` permission.
- Math preview.
- The PDF following the cursor by itself.
- Jumping from the source to the exact word. SyncTeX from the usual engines knows lines, not columns.
- The outline in OpenIDEA's Structure window.

## Must not happen

- The update asks for a new permission. OpenIDEA keeps such an update off until the user reviews it.
- Moving the cursor or typing gets slower, in LaTeX files or any other.
- A refresh after a compile closes the search or outline, or loses the place in the PDF.
- A jump lands somewhere wrong without a word. If there is no answer, the plugin says why.

## Approaches

| Approach | Trade-off |
| --- | --- |
| **A. Two releases, built in (chosen by the user)** | 0.2.0 needs no approval; `.bib` follows in 0.3.0. The plugin reads the sync file and counts words itself |
| B. Run TeX's `synctex` and `texcount` | TeX's own results, but two more high-risk permissions |
| C. One release with everything | One update, but nobody gets the first features before approving TexLab |

## What the user sees

```
main.pdf  ‹ 3 / 12 ›  − 110% +  Fit  🔍 ☰ ◐      1,234 words   Up to date  [Compile]
┌ find: method     2 of 17  ‹ › ✕ ┐
├ Outline ───────┬────────────────┴──────────┐
│ 1 Introduction │  2  Method                │
│ 2 Method       │  We measure the …         │
│   2.1 Data     │                           │
└────────────────┴───────────────────────────┘
```

A PDF opened in its own tab has the same buttons, without the word count and Compile.

### Jumping

- **PDF to source:** double-click in the PDF. The file opens with the word selected, in an included file too.
  (Added after the first trial, at the user's request.) The page sends the word and the text around it; the plugin looks
  for it up to 40 lines around the line that SyncTeX tells, and the neighbouring words choose between equal ones. If it
  is not there, the cursor goes to the line.
  This works in the preview and in a PDF tab.
- **Source to PDF:** `Ctrl+Alt+G`, **Show in PDF** in the editor's right-click menu, or a button above the editor. The
  preview scrolls to the place and marks it for a moment. From a chapter it shows the main document's PDF.
- A line that prints nothing, such as a comment, goes to the next line of the same file that does.
- `Ctrl+Alt+G` is free in OpenIDEA's Windows keymaps; `Ctrl+Alt+J`, proposed first, is not.

When a jump can't be made, a short message says why:

| Case | Message |
| --- | --- |
| No sync file (a PDF from elsewhere) | This PDF has no link to its source. Compile it here first. |
| Nothing of this file or place is in the PDF | Nothing from this line is in the PDF. |
| The PDF is over 16 MB (added after the review) | This PDF is too large for the side preview, so the place can't be shown. |
| The preview is hidden | Show the PDF preview first. |
| The cursor was never placed in this file | Click in the text first, then try again. |
| The source is outside the project, such as a package | This part comes from a file outside the project: *name*. |

After edits that are not compiled yet, lines can be off by as many as were added or removed. The status already says
"Out of date" then.

### Search

- `Ctrl+F` while the PDF has focus, or the button. `Enter` and `Shift+Enter` go to the next and previous match, `Esc`
  closes. The bar shows "2 of 17" or "No results".
- Case is ignored, and so are accents *(call)*: searching `luan` finds `luận`.
- The search stays after a refresh and is run again on the new PDF, without moving the page.

### Outline

- The button opens a panel with the PDF's bookmarks; clicking one goes there. LaTeX writes bookmarks when the document
  uses `hyperref`. Without any, the panel says so and names `hyperref`.
- The panel stays open over a refresh. Whether it is open is not remembered between sessions *(call)*.

### Dark pages

- The button turns the pages dark, in all PDFs. Off at first; the choice is remembered.
- Colours keep their hue, but lightness is reversed, in photos as well *(call)*: PDF.js can recolour text only by
  dropping all colours.

### Word count

- The preview's header shows the document's words. Its tooltip splits them: text, headings, captions and footnotes.
- Counted from the saved source, following `\input`, `\include` and `\subfile`. Not counted: the preamble, commands,
  math, comments, citation keys, labels, tables, code listings and the bibliography (`texcount` leaves tables out too).
- **LaTeX: Count Words** shows the same numbers as a notification.
- It updates when a file is saved and when the preview opens.
- It is an estimate. On the test documents it must be within 2 % of `texcount` *(call)*, which is run only in tests.

## How it works

- **Sync data.** latexmk already writes `name.synctex.gz` beside the PDF. The plugin reads it from the start for each jump
  and keeps none of it in memory. A 131-page test document has 1 MB packed and
  6.7 MB unpacked. A file over 16 MB packed can't be read by plugins, and one over 128 MB unpacked is refused; both get
  a message.
- **PDF to source.** The page sends the page number and the point, in PDF points from the top left. The plugin finds
  the smallest box there, takes its file and line, and opens it.
- **Source to PDF.** OpenIDEA's `caret-moved` event, covered by the `events` permission the plugin has, gives the
  cursor. The plugin keeps only the last place in a `.tex` file, in memory; it stores it when OpenIDEA unloads the
  plugin and reads it back. The command finds the first box of that line and sends the page its place. The page answers;
  without an answer the preview is hidden.
- **Search** uses PDF.js's own find controller, the **outline** its `getOutline`, and **dark pages** a CSS filter.
- **Links inside the PDF** keep working: a click on one follows it, and never jumps to the source.
- **Dark pages** are stored once for the plugin; the page of a PDF tab can send messages to the plugin for this and for
  jumps, which it could not before.
- **New dependency:** a small gzip reader in pure Rust.

## Checks

- Sync data: files made by real pdfLaTeX, XeLaTeX and LuaLaTeX, with an included file, a moved output folder and spaces
  in the path. Each jump is compared with TeX's `synctex` program.
- Time: a jump in the 131-page document takes under one second in an optimized build, and is tried in OpenIDEA,
  which stops a call after five.
- Words: the samples and a document with each excluded case, compared with `texcount`.
- Pages in Edge, now under OpenIDEA's content security policy: search over a refresh, the outline, dark pages, and both
  jumps.
- In OpenIDEA, by the user: a list of about ten steps, before publishing.

## Left to the builder

The parser's structure, the message formats, the icons, the look of the mark after a jump, and how the page's modules
are split.

## Later

0.3.0, `.bib` editing: OpenIDEA learns the `.bib` language from the plugin, and its own TexLab does the work. It gets
its own design. Two findings from 2026-12-29 shape it: `.tex` and `.bib` share one TexLab only if both definitions have
the same name and root markers, and with only a `.bib` file open TexLab wrongly calls every entry unused.
