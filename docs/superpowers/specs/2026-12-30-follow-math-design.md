# Version 0.4.0, follow the cursor and math preview: design

Status: approved by the user on 2026-12-30

## Why

The user asked for two features: the PDF follows the cursor as an option, and a math preview that is "as efficient as
possible". They chose the hover card for the math preview (approach A below). Items marked *(call)* are proposals the
user can change.

## Goals

1. **Follow:** while it is on, the side preview shows the place of the cursor's line.
2. **Math preview:** resting the mouse on a formula, or pressing `F1` in it, shows it drawn, with unsaved changes.
3. **No work unless it is needed:** nothing is computed for a formula nobody points at, or for a cursor that is moving.
4. **No new permission.**

## Not in 0.4.0

- A formula that is redrawn while typing, and formulas drawn inside the source text.
- Drawings (TikZ), and packages that the renderer does not know.
- Following in PDF tabs, and the source following the PDF while scrolling.
- Marking the exact word in the PDF; following marks the line, as **Show in PDF** does.
- References by DOI, and citing arXiv papers from a `.tex` file.

## Must not happen

- The PDF moves away from the place the user just double-clicked.
- Following shows messages, moves the page while the user types on one line, or slows down typing.
- A formula is drawn wrongly without a hint. What is not known is shown as its source text.
- The math preview hides or delays what TexLab shows.

## Approaches to the math preview

| Approach | Trade-off |
| --- | --- |
| **A. OpenIDEA's hover card (chosen by the user)** | OpenIDEA draws math in hover cards already, with KaTeX. Nothing to bundle, and no work until asked |
| B. A, and a box in the preview that redraws while typing | Work on every pause, and a second copy of KaTeX in the plugin |
| C. LaTeX compiles each formula | Every package works, but a LaTeX run for each new formula |

For following there is one sensible way: OpenIDEA's cursor event says when the cursor has rested for 0.6 s, and the
lookup of **Show in PDF** exists. Asking on a timer would cost work all the time.

## What the user sees

### Follow

- A **Follow** button above the side preview, off at first. The choice is remembered and applies to all previews, like
  dark pages. Turning it on goes to the cursor's line at once.
- When the cursor rests on another line, the page scrolls only if that line is not fully visible, and the line is marked
  briefly.
- Nothing happens, and nothing is said, when the line is not in the PDF, when the file is not part of the previewed
  document, when there is no link data, or while the document compiles.
- After a double-click in the PDF, the cursor's jump to that source line does not move the PDF. The next move does.
- After edits that are not compiled yet, the place can be off by some lines, as with **Show in PDF**.

### Math preview

- It works in `$…$`, `$$…$$`, `\(…\)`, `\[…\]` and the environments `math`, `displaymath`, `equation`, `align`, `gather`,
  `multline`, `eqnarray`, `flalign` and `alignat`, with and without `*`. It shows the whole formula around the place.
- What TexLab says about the place, such as a command's description, stays above it.
- Commands the user defines with `\newcommand`, `\renewcommand`, `\providecommand`, `\def`, `\DeclareMathOperator` or
  `\DeclarePairedDelimiter` are used, from all files of the document and from its own `.sty` and `.cls` files in the
  project.
- `\label` is left out, `\ref` and `\eqref` show the label's name *(call)*, and equations have no numbers *(call)*,
  because the preview can't know the right ones.
- Something the renderer does not know appears in the card as its source text, in red.
- No card for comments, `\verb`, `verbatim` and `lstlisting`, for an empty formula, and for a `$` without its partner in
  the same paragraph. Formulas over 8 KB have none either *(call)*.

**Shortcuts**, added on 2026-12-30 at the user's request: a formula can also begin and end with the user's own commands
(`\be … \ee`, by `\newcommand`, `\def` or `\let`), stand in an environment made with `\newenvironment`, or be the argument
of a command such as `\eqn{…}`. Only what the document defines counts, and only once the definition is saved. Definitions
themselves have no card.

There is no setting to turn the card off *(call)*: it appears only where the mouse rests.

## How it works

- **Follow** uses the settled `caret-moved` event. The plugin ignores it while the button is off, and when the line is
  the one it handled last. It sends the page the same message as **Show in PDF**, marked as following, so that the page
  scrolls only when needed and does not have to answer.
- **Speed of following:** one lookup on page 131 of a long document takes 0.12 s natively. It is measured in the plugin's
  own WebAssembly form too. If it takes over 0.3 s there, what was read is kept in memory until the PDF changes.
- **The formula** is found by a small scanner that reads from the start of the paragraph around the place, not the whole
  file; `verbatim` and the like are looked for backwards from there. It is sent as a fenced `math` block, which OpenIDEA
  draws. This has been so since 0.1.63, the oldest version the plugin supports.
- **The user's commands** are read once for each document, and again only after a save. The plugin puts in only the ones
  that the formula uses, and expands those that KaTeX can't define itself, such as ones with an optional argument.
- **Translations** for what KaTeX lacks: `multline`, `eqnarray` and `flalign` become similar environments it has, and
  common commands such as `\ensuremath`, `\mathds`, `\mathbbm`, `\xspace` and `\intertext` become their nearest form.
  Which ones were missing was tried with KaTeX 0.19.1, the version OpenIDEA uses.
- **The first card** in a document may need many files read. OpenIDEA drops answers after 50 ms, so the commands are read
  when the cursor first rests in the document, not when the card is asked for.

## Permissions

None are added. OpenIDEA hands the text to a hover provider without one. `project.read`, `events` and `storage` are used
a little more: for the user's commands, for following, and for remembering the button.

## Checks

- Formula scanner: every delimiter and environment, nested ones, escapes (`\$`, `\\[2pt]`), comments, verbatim, text
  before and after a formula, unfinished formulas, Windows line ends, and letters outside ASCII.
- Every translated formula is drawn with KaTeX 0.19.1 in a test, with its options as OpenIDEA sets them. The formulas
  include the user's commands with and without arguments, and one that defines itself, which must end.
- Time: a card in a 1 MB file, and the reading of the commands of a document with 100 files. Lookups for following in
  the plugin's WebAssembly form.
- Follow: only on a new line, silent where nothing can be shown, not after a double-click in the PDF, and nothing at all
  while it is off.
- Pages in Edge: a visible line is marked without scrolling, a hidden one is scrolled to, and the button keeps its state.
- In OpenIDEA, by the user: a list of about eight steps, before publishing.

## Left to the builder

The scanner's structure, the button's icon and place in the row, and how the user's commands are kept between saves.
