# Changes

## 0.4.1 (2026-12-30)

No new permission.

### New

- **Web links in the PDF** open in your browser, in the preview and in a PDF tab. Rest the mouse on a link to see where it
  goes. Other addresses, such as an e-mail address, are shown in a notice, because OpenIDEA opens only web links.

## 0.4.0 (2026-12-30)

No new permission.

### New

- **Formulas under the mouse:** rest the mouse on a formula, or press `F1` in it, to see it drawn, with changes you have
  not saved. It uses the commands your document defines, in all its files and in its own packages, also shortcuts such as
  `\be … \ee` for an environment. What can't be drawn, such as a command of a special package, is shown in red.
- **Follow the cursor:** a button above the preview. While it is on, the PDF goes to the line where your cursor rests, and
  marks it. The page only moves when that line is out of view. The choice is remembered.

## 0.3.0 (2026-12-29)

**OpenIDEA keeps this update off until you review its new permissions** in Settings › Plugins. All four are optional:
without them, everything from 0.2.0 still works.

### New

- **`.bib` files** have colours, folding and an outline. With TexLab they also have completion, hover, formatting, and
  warnings for mistakes, duplicate keys and entries that are never cited.
- **Renaming a key** in a `.bib` file also changes the `\cite`s of the document, while the document is open. When a
  `.bib` file is open on its own, a notice says so and offers to open the document.
- **LaTeX: Add arXiv Reference**, in the command palette and in the right-click menu of a `.bib` file: paste a link or
  number, and the reference that arXiv offers is added at the end of the file. A paper that is already there is shown
  instead of added again.

### Fixed

- Jumps between source and PDF keep working after a compile that fails so badly that LaTeX deletes its files.

### Permissions

| New, optional | Why |
| --- | --- |
| `process:texlab` | OpenIDEA starts TexLab for `.bib` files. High risk: it runs a program on your machine. |
| `net:arxiv.org` | Gets the reference of a paper you ask for. Only the paper's number is sent. |
| `editor.read` | Looks whether the paper is already in the open file, and whether a LaTeX file is open. |
| `editor.write` | Adds the reference to the open file. |

The plugin's own folder now also keeps the link data of the last good PDFs.

## 0.2.0 (2026-12-29)

No new permission. It includes the fixes planned as 0.1.1, which was never published.

### New

- **From the PDF to the source:** double-click a word in the PDF. Its source file opens with the word selected, also when
  it is in an included file. Where the source does not have the printed text, as for the number of a citation, the cursor
  goes to the line.
- **From the source to the PDF:** `Ctrl+Alt+G`, or **Show in PDF** in the editor's right-click menu or above the editor,
  marks the cursor's line in the preview.
- **Search** in the PDF with `Ctrl+F`. It ignores accents and survives a recompile.
- **Outline** of the PDF, for documents that use `hyperref`.
- **Dark pages**, remembered for the preview and PDF tabs.
- **Word count** above the preview and with **LaTeX: Count Words**: text, headings, and captions with footnotes, in all
  files of the document.

The preview and PDF tabs both have jumps to the source, search, outline and dark pages.

### Fixed

- Undefined citations and references, and labels defined more than once, are listed with their file and line. The preview
  said "Up to date" before.
- Errors of BibTeX and Biber are shown at their line in the `.bib` file, not as raw output of `latexmk`.
- The error for a missing package points at the line that loads it.
- Open PDF tabs refresh after a compile and keep their place.
- Output folders set in a `.latexmkrc` (`$out_dir`, `$aux_dir`) are found and cleaned.

### Permissions

The same four as before. `project.read` now also reads the `.synctex.gz` file and the document's `.tex` files for jumps
and the word count, `events` also tells where the cursor is, and `storage` also keeps the last cursor place and the
choice of dark pages.

## 0.1.0 (2026-12-28)

First release: compile with `latexmk`, a live preview beside the source, errors in the preview and the editor, documents
in several files, and PDF tabs.
