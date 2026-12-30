# LaTeX Live Preview

An [OpenIDEA](https://github.com/l0ng-ai/openidea) plugin that compiles LaTeX and shows the PDF beside the source.

- **Compile** with the button above the editor or `Ctrl+Alt+X`: `abc.tex` gives `abc.pdf` in the same folder.
- **Live preview:** the PDF is compiled again and refreshed on every save, keeping your page and zoom.
- **Jump both ways:** double-click a word in the PDF to select it in the source, also in an included file. Press
  `Ctrl+Alt+G`, or use **Show in PDF** in the editor's right-click menu or above the editor, to mark the cursor's line in
  the PDF.
- **Follow the cursor**, with the last button above the preview: the PDF goes to the line where your cursor rests. The page
  only moves when that line is out of view.
- **See a formula drawn:** rest the mouse on it in the source, or press `F1` in it. It includes unsaved changes and the
  commands your document defines, also shortcuts for environments, such as `\be … \ee`.
- **Search** the PDF with `Ctrl+F`, open its **outline**, and turn its **pages dark**, all from the buttons above it. The
  search ignores accents: `luan` finds "luận". The outline needs the `hyperref` package in your document.
- **Word count** above the preview, or with **LaTeX: Count Words**: text, headings, and captions with footnotes, in all
  the document's files.
- **Errors** are listed under the preview and marked in the editor. Click one to go to its line. If an error keeps
  LaTeX from writing a PDF, the preview keeps showing the last good one, and jumps keep working on it.
- **Warnings** that mean the PDF is wrong are listed there too: undefined citations and references, and labels defined
  more than once. Mistakes in a `.bib` file that stop BibTeX or Biber are shown at their line.
- **Links** in the PDF work: those inside it go to their place, and web links open in your browser.
- **PDF files** open in a tab, which refreshes when the file is compiled again.
- **`.bib` files** have colours, folding, completion, formatting, renaming and warnings. See
  [Bibliographies](#bibliographies).

Completion and navigation come from TexLab, which OpenIDEA already supports for `.tex` files.

What is new in each version is in [CHANGELOG.md](CHANGELOG.md).

## Requirements

OpenIDEA 0.1.63 or later, and TeX Live or MiKTeX with `latexmk` on your `PATH`.

## Shortcuts

They work while a LaTeX file is open, and in its preview where marked. Change them in **Settings › Keymap**; the preview
itself always uses these keys.

| Keys | Command | In the preview |
| --- | --- | --- |
| `Ctrl+Alt+X` | Compile | yes |
| `Ctrl+Alt+Shift+X` | Stop compiling | yes |
| `Ctrl+Alt+G` | Show in PDF | |
| `Ctrl+Alt+Shift+M` | Set as main file | |
| `Ctrl+Alt+Shift+D` | Clear main file | |
| `Ctrl+Alt+Shift+F` | Clean helper files | |

In the preview and in a PDF tab, `Ctrl+F` searches the PDF, `Enter` and `Shift+Enter` go to the next and previous match,
and `Esc` closes the search.

## Update while you type

OpenIDEA does not save while you type, and the plugin compiles saved files. For a preview that follows your typing, turn
on **Settings › Appearance & Behavior › System Settings › Autosave › Save files if the IDE is idle for** and set it to
1 second. It saves all open files. Without it, press `Ctrl+S`; the preview says when typing is not saved yet.

## Documents in several files

A file is compiled on its own unless it belongs to a main document. The first of these applies:

1. The file starts with `% !TeX root = ../main.tex`.
2. You chose a file with **LaTeX: Set as Main File** (editor right-click menu). **LaTeX: Clear Main File** undoes it.
3. The file has no `\documentclass`, and exactly one document in its folder or a parent folder includes it.

## Bibliographies

- **Add an arXiv paper:** right-click in a `.bib` file and choose **Add arXiv Reference**, then paste a link or number
  such as `1706.03762`. The reference comes from arXiv and is added at the end of the file. It is not saved for you, and
  one undo removes it. A paper that is already in the file is shown instead.
- **Rename a key** with OpenIDEA's usual shortcut. The `\cite`s of the document change too.
- **Keep the document open** while you edit its `.bib` file. TexLab only knows the citations of open documents: without
  one, every entry looks unused and renaming a key does not change the citations. A notice reminds you, at most every
  12 hours for each file.

Colours, folding and adding papers work without TexLab.

## Settings

Settings › Plugins › LaTeX Live Preview: whether saving compiles, and the engine (pdfLaTeX, XeLaTeX or LuaLaTeX).

## Permissions

| Permission | Why |
| --- | --- |
| `process:latexmk` | Runs `latexmk` to compile your document. High risk: it runs a program on your machine. |
| `project.read` | Reads your `.tex` files to find the main document, to count their words and to know your own commands in formulas, and the log, PDF and SyncTeX file to show them. |
| `events` | Hears that a file was saved, to compile it again, and where the cursor is, for **Show in PDF** and for following it. |
| `storage` | Remembers when each `.bib` file was last told about, the main file you chose, the last errors, your place in each PDF, the last cursor place in a `.tex` file, dark pages, and whether the PDF follows the cursor. |
| `process:texlab` (optional) | OpenIDEA starts TexLab for `.bib` files. High risk: it runs a program on your machine. |
| `net:arxiv.org` (optional) | Gets the reference of a paper when you use **Add arXiv Reference**. |
| `editor.read` (optional) | Looks whether that paper is already in the open `.bib` file, and whether a LaTeX file is open. |
| `editor.write` (optional) | Adds the reference to the open `.bib` file. |

Copies of the last good PDFs of up to 8 documents, with their SyncTeX files, are kept in the plugin's own folder, which
uninstalling removes.

The plugin uses the network only for **Add arXiv Reference**: it sends the paper's number to arxiv.org, which also sees
your computer's address, as with any request. It never turns on TeX's shell escape. A `.latexmkrc` in your project can run code, as with
`latexmk` itself; OpenIDEA only runs programs in projects you trust.

## Limits

- It compiles saved files, not unsaved typing. The hint about unsaved typing needs a UTF-8 file.
- The side preview shows PDFs up to 16 MB; larger ones open in a tab (up to 64 MB).
- A double-click selects the word when the source has it near there. What LaTeX makes itself, such as the number of a
  citation, and math symbols go to the line. A word that is repeated close by can be the wrong one of them.
- Jumps use the last compile: after edits they can be off by the lines you added or removed.
  They need the `.synctex.gz` file that a compile leaves beside the PDF; a PDF from elsewhere has none.
- The word count is an estimate from the saved source, close to what `texcount` says. It leaves out the preamble, math,
  tables, code listings and the bibliography.
- Formulas are drawn by KaTeX, which OpenIDEA contains, not by LaTeX. Commands of special packages, such as `physics` or
  `nicematrix`, appear in red. Equation numbers are left out, and references show the label's name. Your own commands are
  read from saved files of the open project; in a file outside it, only standard commands are known. Formulas over 8 KB are
  not drawn.
- Following stays still while the document compiles, and where a line has nothing in the PDF.
- Dark pages reverse the lightness of photos as well.
- Helper files (`.aux`, `.log`, …) stay beside the source. **LaTeX: Clean Helper Files** removes them.
- After an update replaces `latexmk`, OpenIDEA asks you to approve it again.
- A `.latexmkrc` can move the output to another folder of the project (`$out_dir`, `$aux_dir`); the plugin learns the
  place from the first compile. A PDF outside the project can't be shown, and `$jobname` is not supported.
- On Windows, `latexmk` itself can't work in folders or on files whose names have letters outside the system's code
  page, such as "ậ" or "ế". Use plain names, or turn on Windows' "Use Unicode UTF-8 for worldwide language support".
- Remote projects are not supported.

## Build

```sh
(cd web-src && npm ci && npm run build && npm test)   # the tests also run cargo
(cd web-src && npm run check)                   # both pages in headless Edge or Chrome; needs pdflatex
cargo test                                      # add `--test real_latexmk -- --ignored` to run your own latexmk
openidea-plugin build                           # dist/plugin.wasm, checked like an install
openidea-plugin link                            # load this folder in OpenIDEA, then Settings › Plugins › Reload
```

Don't compile documents inside a linked folder, including `samples/`: OpenIDEA reloads a linked plugin whenever a file in
its folder changes, which stops the running compile. Copy the samples elsewhere first. Installed copies aren't affected.

## Credits

Inspired by [TeXiFy-IDEA](https://github.com/Hannah-Sten/TeXiFy-IDEA) for IntelliJ. This plugin is not affiliated with
it and contains none of its code. PDFs are drawn by [PDF.js](https://github.com/mozilla/pdf.js) (see `NOTICE`).

MIT licence.
