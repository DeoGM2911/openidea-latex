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
