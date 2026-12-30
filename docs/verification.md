# Verification of 0.4.1

2026-12-30, Windows 11, TeX Live 2024.

- **Automated:** 255 Rust tests, 14 runs with real TeX, 1 with the installed TexLab, 69 page tests, and 132 checks of the
  pages in Edge. The new ones click a web link, an e-mail link and an address that is only printed, in the preview and in
  a PDF tab, also twice in a row and with `Enter`.
- **Not checked:** clicking a link inside OpenIDEA. The tests end where the plugin asks OpenIDEA to open the browser.
  macOS and Linux were not tried.

# Verification of 0.4.0

2026-12-30, Windows 11, TeX Live 2024, TexLab 5.26.0, KaTeX 0.19.1.

- **In OpenIDEA:** the user tried the linked plugin and answered "Okay good"; results were not reported step by step. After
  the shortcuts for environments were added, they first saw no cards for formulas, and then reported "it works now". The
  cause was not established. OpenIDEA's log shows that the sample file was outside every open project at that time, where
  the plugin can't read a document's own commands.
- **Automated:** 253 Rust tests, 14 runs with real TeX, 1 with the installed TexLab, 1 that asks arXiv, 69 page tests, and
  116 checks of the pages in Edge (`npm run check`). The Edge checks fail when much else runs at the same time.
- **Formulas:** 50 cards, as the plugin writes them, are drawn with KaTeX and OpenIDEA's options and compared with the text
  they should show. In a trial with 118 documentation files from TeX Live, 4,023 of 4,636 formulas were drawn; most of the
  others need special packages, above all `nicematrix` and `physics`. `\mbox`, 15 of them, and the user's own shortcuts
  for environments were added after that.
- **Speed**, in WebAssembly under Node: finding a formula in a 1 MB file takes 1 ms, reading the commands of a document with
  100 files 20 to 45 ms without the time to open them, and one lookup for following in 1 MB of link data (3,000
  paragraphs) 0.1 s. Not measured inside OpenIDEA.
- **Not checked:** following in link data of more than 1 MB, and macOS and Linux.

# Verification of 0.3.0

2026-12-29, Windows 11, TeX Live 2024, TexLab 5.26.0.

- **In OpenIDEA:** the user was given eight steps for the linked plugin, among them renaming a key that a chapter cites,
  and reported "it works well"; results were not reported step by step.
- **Automated:** 210 Rust tests, 14 runs with real TeX, 1 with the installed TexLab, 1 that asks arXiv, 19 page tests, and
  the pages in Edge (`npm run check`).
- **TexLab**, with the document and its `.bib` file open in one server: completion, a rename that changes both files, and
  the warnings for unused and duplicate entries.
- **A fatal error** removes the link data with pdfLaTeX, XeLaTeX and LuaLaTeX. All three left the PDF of the last good
  compile, unchanged. Jumps with the kept link data are tested with a stand-in for OpenIDEA.
- **Speed:** the colours of a 1 MB `.bib` file take 8 ms natively, and 24 ms when no entry in it is ever closed. Not
  measured inside OpenIDEA, which drops results after 50 ms.
- **Not checked:** each new permission refused inside OpenIDEA, and macOS and Linux.

# Verification of 0.2.0

2026-12-29, Windows 11, TeX Live 2024. It includes 0.1.1, which was never published.

- **In OpenIDEA:** the user tried the linked plugin and reported "it works well"; results were not reported item by item.
  Selecting the word after a double-click was added after that; the user tried it too and reported "it works well".
- **Automated:** 180 Rust tests, 13 runs with real TeX, and 19 page tests. In the runs, for pdfLaTeX, XeLaTeX and LuaLaTeX,
  a 16-page document writes down where each word is printed, and jumps in both directions are compared with that. List
  items, headings and captions are exact. The mark can be one printed line too low when only the first word of a source
  line fits on the line above, and one row too high in XeLaTeX's tables. Word counts are within 2 % of `texcount`.
  In a two-column document that repeats a few dozen words, a double-click on each of about 4,000 words selected a wrong
  one once with pdfLaTeX, once with XeLaTeX and never with LuaLaTeX.
- **Pages in Edge** under OpenIDEA's content security policy (`npm run check`): refresh, warnings, search, outline, dark
  pages, word count, double-clicks compared with `synctex`, and the mark after a jump, in the preview and in a PDF tab.
- **Not checked:** the time of a jump inside OpenIDEA, whether its cursor event arrives as documented, and macOS and Linux.

# Verification of 0.1.1

2026-12-29, Windows 11, TeX Live 2024. Not tried in OpenIDEA yet.

- **Automated:** 106 Rust tests, 8 runs with real `latexmk` (undefined names in an included file with natbib, a missing
  package, broken entries with BibTeX and Biber, configured output folders), and 16 page tests.
- **Pages in Edge**, with a stand-in for OpenIDEA's page API and without its content security policy: 15 checks of the
  PDF tab's refresh and of the list of warnings.
- **Not checked:** the PDF tab inside OpenIDEA. 0.1.63 does not tell it about file changes, so there it refreshes only
  after the plugin's own compiles; 0.1.64 tells it about every change.

# Verification of 0.1.0

2026-12-28, Windows 11, OpenIDEA 0.1.63, TeX Live 2024.

- **In OpenIDEA:** the user was given the checklist below, tried the linked plugin and reported "it works well". Results
  were not reported item by item.
  - Compile creates `abc.pdf` beside `abc.tex` and shows it; an edit appears after an idle save.
  - `\foo` gives an error that opens its line, and the error clears when fixed.
  - `samples/thesis/chapters/one.tex` builds `main.pdf` with its bibliography.
  - A `.pdf` opens in a tab. TexLab completion still works.
- **Second trial:** the signed package's own files, unpacked and linked outside the samples. A first press of Compile
  showed no PDF while the project folder itself was linked, because OpenIDEA reloads a linked plugin when a file in its
  folder changes. From the separate folder the user reported "it works now".
- **Not checked:** installing from the package file in OpenIDEA. The Plugins page's gear menu did not open for the user.
  `openidea-plugin check` accepts the package, and `openidea-plugin index` accepts it with its signature.
- **Added before the second trial; the user did not report on each:** the last good PDF after a fatal error, the shortcuts (also in the
  preview), notifications when a compile can't start, the "Stopped" status, and errors and place after an idle unload.
- **Automated:** 80 Rust tests, 3 runs with real `latexmk`, 14 page tests, and 32 checks of the pages in Edge under
  OpenIDEA's content security policy.
- **Not checked in OpenIDEA:** two windows compiling at once, PDFs over 16 MB, macOS and Linux.
