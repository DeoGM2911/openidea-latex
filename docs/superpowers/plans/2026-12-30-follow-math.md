# Follow the Cursor and Math Preview (0.4.0) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The side preview can follow the cursor, and resting the mouse on a formula shows it drawn.

**Architecture:** Two plain-Rust modules without IDE calls: `src/math.rs` finds the formula at a place and writes the card, `src/commands.rs` reads the user's commands and writes the ones a formula needs as `\def`s for KaTeX. `src/lib.rs` answers hovers from memory and follows the settled `caret-moved` event with the lookup of **Show in PDF**. The page gets a button and a gentler way to mark a place.

**Tech Stack:** Rust 2024 (`wasm32-wasip2`), `openidea-plugin` tag `v0.1.63`, PDF.js 6.5.438; KaTeX 0.19.1 only in tests.

**Spec:** `docs/superpowers/specs/2026-12-30-follow-math-design.md`

## Global Constraints

- No new capability; `engines.openidea` stays `^1.26`.
- KaTeX is a development dependency only. Nothing of it goes into the package.
- Following never notifies, and nothing is looked up while it is off.
- A hover for a known document makes no IDE call and reads no file.
- Nothing is pushed, signed for release or published without the user's go-ahead.
- Work on branch `feature/follow-and-math`. Commits end with `Co-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>`.

## Facts found while planning

- KaTeX takes `\def` for names it has, `\let`, delimited parameters, and `@` in names. `\@ifnextchar` works, so optional arguments and starred forms can be written as `\def`s; the plugin expands nothing itself.
- KaTeX stops after 1000 expansions, so a command that defines itself ends with an error, drawn in red.
- `\label`, `\ensuremath`, `\mathds`, `\mathbbm`, `\xspace`, `\intertext`, `\shoveleft`, `\lefteqn` and `\vspace` work when they are defined with `\def` in front of the formula. `\ref` does not: a label's `_` is an error in text.
- Subscriptions outlive an idle plugin, and events wake it after 2 s.
- A hover provider has 50 ms. TexLab's answer is asked for at the same time.

## Rulings

- `\let` is read too, though the spec does not list it: without it, `\let\epsilon\varepsilon` would be drawn as the wrong letter without a hint.
- Formulas inside a line are drawn in text style, as LaTeX sets them.
- `\be … \ee` shortcuts for environments give no card. *Changed on 2026-12-30 at the user's request, see the spec.*

## Review Focus

1. `$` or `%` inside `\url{…}`, `\verb` or a listing before a formula in the same paragraph: the formula is still found (Task 1, `skips_what_is_not_math`).
2. An unfinished formula above a finished one, as while typing: the finished one is found once a blank line lies between (Task 1, `an_unfinished_formula_has_no_card`).
3. A command redefined after an `\input`: the later definition wins (Task 2, `the_last_definition_wins_in_tex_order`).
4. A double-click in the PDF on the last lines of a file that became shorter: the PDF stays (Task 4, `a_double_click_does_not_move_the_pdf`).
5. Following while a new PDF loads or the preview is hidden: nothing jumps later to an old place, nothing is said (Task 5, Edge check).

## Files

| File | Responsibility |
| --- | --- |
| `src/math.rs` (new) | The formula at a place; the card's Markdown |
| `src/commands.rs` (new) | The user's commands; `\def`s for a formula |
| `src/lib.rs`, `plugin.toml` | Hover provider, what is kept in memory, following |
| `web-src/tools.js`, `viewer.js`, `preview.js` | Button, gentle marking |
| `web-src/katex.test.js`, `examples/cards.rs` (new) | Draws the cards that the plugin makes with KaTeX |

---

### Task 1: The formula at a place

**Files:** Create `src/math.rs`; modify `src/lib.rs` (module)

**Interfaces:**
- Produces: `math::formula_at(text: &str, at: usize) -> Option<Formula>`; `Formula { range: Range<usize>, body: Range<usize>, kind: Kind }` (byte offsets; `range` with delimiters); `Kind::{Inline, Display, Environment(&'static str)}`, where the name is the one KaTeX gets (`align*`, `gather*`, `equation*`, `alignat*`) or `eqnarray`.
- Produces for Task 2: `math::skip_group(text, at) -> Option<usize>`: the offset after the `{…}` that begins at `at`, minding escapes, comments and nesting.

- [ ] **Step 1: Failing tests:** `finds_every_form` (all delimiters and environments, starred or not, first and last byte inside, one byte outside gives none), `takes_the_whole_formula` (`aligned` in `equation`, `$` in `\text{…}` in `$…$` and `\[…\]`), `escapes_are_not_delimiters` (`\$`, `\\[2pt]`, `\\(`), `skips_what_is_not_math` (comments, `\verb|$|`, `\verb*`, `\lstinline`, `\url{a%b$}`, `verbatim` and `lstlisting` with blank lines, begun before or inside the paragraph), `an_unfinished_formula_has_no_card`, `an_empty_formula_has_no_card` (also only a comment), `a_formula_over_8_kb_has_no_card`, `reads_windows_line_ends_and_other_letters`, `every_place_in_every_prefix_is_safe` (no panic for all offsets of all prefixes of a sample), `a_megabyte_is_fast` (under 10 ms, also without any blank line).
- [ ] **Step 2:** `cargo test math::` fails to compile, then fails.
- [ ] **Step 3: Implement.** The paragraph ends at blank lines. If its start lies in a verbatim environment (looked for backwards), reading begins after that. A `$` inside braces belongs to an inner formula; without a partner outside braces, the first one at any depth is taken.
- [ ] **Step 4:** Tests pass. **Step 5:** Commit `feat: find the formula at a place`.

### Task 2: The user's commands and the card

**Files:** Create `src/commands.rs`, `examples/cards.rs`, `web-src/katex.test.js`; modify `src/math.rs`, `web-src/package.json`

**Interfaces:**
- Consumes: Task 1, `target::Files`.
- Produces: `commands::read(main: &str, files: &impl Files) -> Commands`; `Commands::needed(&self, tex: &str) -> String` (the `\def`s for `tex`, in the order they were read, with those they need); `math::card(text: &str, formula: &Formula, commands: &Commands) -> Option<String>`.

- [ ] **Step 1: Failing tests** in `commands.rs`: `reads_every_kind_of_definition` (table of source → `\def`s, with and without braces, stars, arguments, optional argument, over several lines, with comments), `takes_only_what_is_used` (transitively, once), `the_last_definition_wins_in_tex_order`, `provide_does_not_replace`, `reads_the_documents_own_packages` (`\usepackage[x]{a,b}`, `\documentclass`, `\RequirePackage`, `.sty` in the document's folder), `a_loop_of_files_ends`, `broken_definitions_are_skipped` (all prefixes of a sample), `a_hundred_files_are_fast` (under 50 ms).
- [ ] **Step 2: Failing tests** in `math.rs`: `cards_are_math_blocks` (fence longer than backticks inside), `labels_and_references`, `eqnarray_becomes_align` (second `&` of each row goes; `\&` and inner environments stay), `comments_go`, `a_card_over_60_kb_is_none`.
- [ ] **Step 3: Implement.** KaTeX's missing commands are a table of `\def`s with the lowest rank, so a user's own definition wins.
- [ ] **Step 4: KaTeX.** `examples/cards.rs` prints the cards of a list of sources as JSON lines `{name, card, ok}`; `katex.test.js` draws each with OpenIDEA's options and `throwOnError: true`, expects success exactly where `ok`, and compares the text drawn for some.
- [ ] **Step 5:** `cargo test`, `npm test` pass. **Step 6:** Commit `feat: draw formulas with the document's own commands`.

### Task 3: The hover

**Files:** Modify `src/lib.rs`, `plugin.toml`

**Interfaces:**
- Produces: `Main::document_of(&mut self, path: &str) -> Option<String>` (the target, kept until a save, `set-main`, `clear-main` or a page's `open`); `Main::commands_of(&mut self, path: &str) -> Option<Rc<Commands>>`.

- [ ] **Step 1: Failing tests:** `a_formula_is_drawn_with_unsaved_changes`, `the_card_covers_the_formula`, `commands_come_from_other_files`, `commands_are_read_when_the_cursor_rests` (a file changed without a save afterwards does not change the card; after a save it does), `a_chapter_uses_its_documents_commands`, `text_has_no_card`, `a_file_without_a_project_still_has_cards`.
- [ ] **Step 2: Implement** `HoverProvider`, `register_plugin!(Main, views, syntax, hover)`, and in the manifest `[[contributes.providers]] kinds = ["hover"] languages = ["latex"]`.
- [ ] **Step 3:** Tests and `openidea-plugin build .` pass. **Step 4:** Commit `feat: show a formula when the mouse rests on it`.

### Task 4: Following in the plugin

**Files:** Modify `src/lib.rs`

**Interfaces:**
- Produces: page message `{"op":"follow","on":bool}` → stored under `follow`, sent to all previews; `state.follow`; `{"op":"reveal","follow":true,"target",…}` without `id`.

- [ ] **Step 1: Failing tests:** `following_sends_each_new_line_once`, `nothing_is_sent_while_it_is_off`, `a_moving_cursor_is_not_followed` (`settled: false`), `turning_it_on_goes_to_the_cursor`, `the_choice_is_remembered`, `following_is_silent` (no place, no link data, too large, outside any document: no message, no notice, no timer), `a_compile_pauses_following` (the same line is followed after it), `a_double_click_does_not_move_the_pdf` (nor for a line past the file's end; the next move does).
- [ ] **Step 2: Implement.** A jump notes the line it goes to as the one handled last.
- [ ] **Step 3: Time in WebAssembly:** lookups in the long document of `a_long_document_is_read_in_time`. Over 0.3 s: keep what was read until the PDF changes.
- [ ] **Step 4:** Commit `feat: the PDF can follow the cursor`.

### Task 5: Following in the page

**Files:** Modify `web-src/tools.js`, `web-src/viewer.js`, `web-src/preview.js`, `web-src/edge.check.mjs`

- [ ] **Step 1: Failing Edge checks:** the button is off at first, says its choice, follows `state.follow` and the `follow` message; a followed place in view is marked without scrolling; one out of view, or partly, is scrolled to the middle; no `revealed` answer; PDF tabs have no such button; a hidden preview stays where it is.
- [ ] **Step 2: Implement** `viewer.mark(area, { gently })`, the button **Follow the cursor**, `tools.setFollow(on)`.
- [ ] **Step 3:** `npm run build && npm test && npm run check` pass. **Step 4:** Commit `feat: a button to follow the cursor`.

### Task 6: Review, documents, trial

- [ ] Self-review of the whole branch; fixes test-first.
- [ ] `CHANGELOG.md`, `README.md`, `docs/verification.md`, version 0.4.0.
- [ ] All checks: unit, real TeX, TexLab, arXiv, pages, Edge, clippy, fmt, `openidea-plugin check`.
- [ ] Link `dist/trial-0.4.0` in place of 0.3.0, and give the user about eight steps.
