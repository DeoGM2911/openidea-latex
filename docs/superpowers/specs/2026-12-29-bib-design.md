# Version 0.3.0, `.bib` editing: design

Status: waiting for the user's approval

## Why

OpenIDEA opens `.bib` files as plain text: no colours, no completion, and a mistake shows up only when BibTeX fails. The
user wants general `.bib` support and says their references are often arXiv papers. They chose approach B below.
Items marked *(call)* are proposals the user can change.

## Goals

1. **Editing `.bib` files** like source code: colours, folding, completion, hover, formatting, and mistakes shown at
   their line. For any BibTeX or biblatex file, wherever its entries come from.
2. **Renaming a key** changes it in the `.bib` file and in every `\cite` of the document.
3. **Adding an arXiv paper** from its link or number.
4. **Jumps after a failed compile:** they keep working for the last good PDF, which the preview already keeps showing.

## Not in 0.3.0

- Searching for papers by title, and other sources such as DOI, Crossref, Google Scholar or Zotero.
- Adding a paper from a `.tex` file, with its `\cite`.
- Replacing an arXiv entry by the published version of the paper.
- Pairing `$`, `\(` and `\[`: only OpenIDEA can do it well, requested in l0ng-ai/openidea#15141.
- Math preview.

## Must not happen

- A rename changes the key in the `.bib` file only, and the citations break without a word.
- Refusing a new permission takes away anything 0.2.0 does.
- Adding a paper changes any other entry, or adds one that is already there.
- The network is used without the user asking for a paper.

## Approaches

| Approach | Trade-off |
| --- | --- |
| A. TexLab only | One new permission, but arXiv entries are copied by hand |
| **B. TexLab and arXiv (chosen by the user)** | Fits how the user works; three more permissions, each of which can be refused |
| C. All in the plugin | No new permission, but no renaming or formatting, and much code that TexLab already has |

## What the user sees

### In a `.bib` file

- Colours for entry types, keys, field names, values, numbers, comments and `@string` names. An unfinished entry does not
  spoil the colours of the ones after it. Entries can be folded.
- From TexLab: completion of entry types and fields, hover, formatting with OpenIDEA's usual command, renaming with
  OpenIDEA's usual shortcut, and warnings for syntax mistakes, duplicate keys and unused entries.

### When only the `.bib` file is open

TexLab then knows no document: it calls every entry unused, and a rename misses the `.tex` files. When a `.bib` file is
opened and no LaTeX file is open in the window, a notification says:

> Open the document that uses refs.bib too. Until then its entries look unused, and renaming a key does not change your
> citations. **[Open main.tex]**

- The button is there when exactly one document of the project uses the file, through `\bibliography` or
  `\addbibresource`.
- It is shown once per file until OpenIDEA restarts *(call)*.

### LaTeX: Add arXiv Reference

In the command palette and in the right-click menu of a `.bib` file. It has no shortcut *(call)*.

1. It asks for a link or number. It takes `1706.03762`, `1706.03762v5`, `hep-th/9711200`, `arXiv:1706.03762`, and
   `arxiv.org` links to the abstract, PDF or HTML page.
2. If the file already has that paper, in any version, it goes to the entry and says "This paper is already here as
   `vaswani2023attentionneed`."
3. Otherwise it gets the entry that arXiv itself offers and adds it at the end of the file, after an empty line. The new
   key is selected. One undo removes the entry.

- The entry stays as arXiv writes it, with two changes *(call)*: a key that the file already uses for another paper gets
  a letter (`smith2024a`), and `doi={https://doi.org/10…}` becomes `doi={10…}`, because styles add the address again.
- The file is changed in the editor and not saved.

| Case | Message |
| --- | --- |
| Not an arXiv link or number | "That is not an arXiv link or number. Example: 1706.03762" |
| arXiv does not know it | "arXiv has no paper 9999.99999." |
| No connection, or no answer in 10 seconds | "arXiv could not be reached. Try again later." |
| Any other answer | "arXiv did not send a reference for 1706.03762." |
| A permission was refused | "Allow the plugin to connect to arxiv.org and to edit the open file first.", with a button to the permissions |

### Jumps after a failed compile

When LaTeX fails so badly that it deletes its files, the preview keeps the last good PDF, but jumps say "Compile it here
first". The plugin will keep the link data together with that PDF, so that both jumps work on it. Lines can be off by
what was edited since, as after any edit.

## Permissions

| Permission | Risk | Why |
| --- | --- | --- |
| `process:texlab` | high | OpenIDEA starts TexLab for `.bib` files on the plugin's behalf |
| `net:arxiv.org` | medium | Gets the reference of a paper the user asks for |
| `editor.write` | medium | Adds it to the open file |
| `editor.read` | low | Looks for the paper in the open file, and whether a LaTeX file is open |

All four are optional. The other four stay as they are. OpenIDEA keeps the updated plugin off until the user has
reviewed the new permissions, which the release notes and the changelog say first.

arXiv receives the paper's number and what any request shows, such as the address of the computer. Nothing about the
user or the document is sent.

Without TexLab installed, colours, folding and adding papers still work.

## How it works

- **Language.** The plugin contributes `bibtex` for `.bib`, with TexLab as its server. The server has the same name and
  root markers as the one in OpenIDEA's own `latex`; OpenIDEA then gives both languages one server. This was read in its
  source, and is to be tried in OpenIDEA before anything is built on it.
- **Colours and folds** come from a small lexer in the plugin (`syntax-provider`), as OpenIDEA has no grammar for BibTeX.
- **arXiv** serves `https://arxiv.org/bibtex/<number>` as text, and answers 400 for numbers it does not know (tried
  2026-12-29).
- **A paper that is already there** is found by its number in an entry's `eprint`, `url`, `doi`, `journal` or `note`,
  without the version.
- **Kept link data** goes beside the kept PDF in the plugin's own folder, under the same limit of 8 documents. A PDF
  and its data are always of the same compile.

## Checks

- Lexer: entries with braces, quotes, `#` and `@string`, comments, unfinished entries, old encodings; a file of 1 MB in
  under 50 ms in an optimized build, as OpenIDEA drops later results.
- arXiv: every form of link and number, both changes to an entry, each message, and a paper that is there already in
  other forms. The unit tests use stored answers; one test, run by hand, asks arXiv.
- TexLab, by a test that runs the installed one: completion, a rename across files, and the warnings, with the document
  open.
- A compile that fails after a good one: both jumps still land on the right lines.
- Refusing each permission: everything of 0.2.0 still works.
- In OpenIDEA, by the user: a list of about ten steps, before publishing. It includes whether a document in a background
  tab after a restart is enough for TexLab.

## Left to the builder

The lexer's structure, the exact colour of each part, how the waiting for arXiv is shown, and whether the entry list in
the Structure window comes from TexLab or the plugin.

## If the shared server does not work as read

A rename would then never reach the `.tex` files. The plugin's own rename provider (plugin API 1.21) would have to supply
those changes; the design is brought back to the user before that is built.
