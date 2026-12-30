# Changes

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
