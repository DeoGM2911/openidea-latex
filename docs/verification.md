# Verification of 0.1.0

2026-12-28, Windows 11, OpenIDEA 0.1.63, TeX Live 2024.

- **In OpenIDEA:** the user was given the checklist below, tried the linked plugin and reported "it works well". Results
  were not reported item by item.
  - Compile creates `abc.pdf` beside `abc.tex` and shows it; an edit appears after an idle save.
  - `\foo` gives an error that opens its line, and the error clears when fixed.
  - `samples/thesis/chapters/one.tex` builds `main.pdf` with its bibliography.
  - A `.pdf` opens in a tab. TexLab completion still works.
- **Automated:** 72 Rust tests, 3 runs with real `latexmk`, 12 page tests, and 28 checks of the pages in Edge under
  OpenIDEA's content security policy.
- **Not checked in OpenIDEA:** two windows compiling at once, PDFs over 16 MB, macOS and Linux.
