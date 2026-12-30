//! Counts the words of LaTeX text, as TeX's `texcount` does.

use crate::target::code;
use serde::Serialize;

#[derive(Clone, Copy, Default, PartialEq, Debug, Serialize)]
pub struct Count {
    pub text: u32,
    pub headings: u32,
    /// Captions, footnotes and margin notes.
    pub notes: u32,
}

impl Count {
    pub fn total(&self) -> u32 {
        self.text + self.headings + self.notes
    }
}

impl std::ops::AddAssign for Count {
    fn add_assign(&mut self, other: Self) {
        self.text += other.text;
        self.headings += other.headings;
        self.notes += other.notes;
    }
}

/// The words of one file. Of a whole document only the body counts, and its title.
pub fn count(tex: &str) -> Count {
    let has_body = tex.lines().any(|line| code(line).contains("\\begin{document}"));
    let mut reader = Reader {
        rest: tex,
        count: Count::default(),
        kind: if has_body { Kind::Skipped } else { Kind::Text },
        in_word: false,
    };
    reader.read();
    reader.count
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Text,
    Heading,
    Note,
    /// Not printed as text; captions and headings inside still count.
    Skipped,
}

const HEADINGS: [&str; 8] =
    ["title", "part", "chapter", "section", "subsection", "subsubsection", "paragraph", "subparagraph"];
const NOTES: [&str; 5] = ["footnote", "footnotetext", "caption", "marginpar", "thanks"];
/// Letters written as commands.
const LETTERS: [&str; 15] = ["i", "j", "o", "O", "l", "L", "ae", "AE", "oe", "OE", "aa", "AA", "ss", "dh", "th"];
/// Accents written as commands; `\'` and the like are recognized by their sign.
const ACCENTS: [&str; 9] = ["c", "v", "u", "H", "r", "k", "b", "d", "t"];
/// Commands whose first arguments, as many as given, are not text. Names ending in "cite" or "ref" have one.
const ARGUMENTS: [(&str, usize); 52] = [
    ("label", 1),
    ("citep", 1),
    ("citet", 1),
    ("citeauthor", 1),
    ("citeyear", 1),
    ("bibitem", 1),
    ("bibliography", 1),
    ("bibliographystyle", 1),
    ("addbibresource", 1),
    ("input", 1),
    ("include", 1),
    ("subfile", 1),
    ("includeonly", 1),
    ("includegraphics", 1),
    ("includepdf", 1),
    ("graphicspath", 1),
    ("documentclass", 1),
    ("usepackage", 1),
    ("author", 1),
    ("date", 1),
    ("url", 1),
    ("path", 1),
    ("href", 1),
    ("hspace", 1),
    ("vspace", 1),
    ("hypersetup", 1),
    ("lstinputlisting", 1),
    ("lstset", 1),
    ("pagestyle", 1),
    ("thispagestyle", 1),
    ("pagenumbering", 1),
    ("selectlanguage", 1),
    ("foreignlanguage", 1),
    ("textcolor", 1),
    ("color", 1),
    ("colorbox", 1),
    ("definecolor", 3),
    ("index", 1),
    ("theoremstyle", 1),
    ("tikzset", 1),
    ("parbox", 1),
    ("raisebox", 1),
    ("scalebox", 1),
    ("resizebox", 2),
    ("rule", 2),
    ("fontsize", 2),
    ("setcounter", 2),
    ("addtocounter", 2),
    ("setlength", 2),
    ("addtolength", 2),
    ("newtheorem", 2),
    ("newenvironment", 3),
];
/// Environments with nothing in them that counts.
const SKIPPED: [&str; 22] = [
    "equation",
    "align",
    "alignat",
    "flalign",
    "gather",
    "multline",
    "eqnarray",
    "displaymath",
    "math",
    "tabular",
    "tabularx",
    "tabulary",
    "longtable",
    "array",
    "verbatim",
    "lstlisting",
    "minted",
    "tikzpicture",
    "thebibliography",
    "comment",
    "filecontents",
    "picture",
];
const FLOATS: [&str; 5] = ["figure", "table", "wrapfigure", "wraptable", "SCfigure"];

struct Reader<'a> {
    rest: &'a str,
    count: Count,
    kind: Kind,
    in_word: bool,
}

impl<'a> Reader<'a> {
    fn read(&mut self) {
        // What each open brace or environment returns to, and whether it ends a word.
        let mut open: Vec<(Kind, bool)> = Vec::new();
        while let Some(c) = self.rest.chars().next() {
            let after = &self.rest[c.len_utf8()..];
            match c {
                '%' => {
                    // The line's end belongs to the comment, so a word can go on after it.
                    self.rest = after.split_once('\n').map_or("", |(_, rest)| rest.trim_start_matches([' ', '\t']));
                }
                '\\' => {
                    self.rest = after;
                    if self.command(&mut open) {
                        return;
                    }
                }
                '{' => {
                    open.push((self.kind, false));
                    self.rest = after;
                }
                '}' => {
                    if let Some((kind, ends_word)) = open.pop() {
                        self.kind = kind;
                        self.in_word &= !ends_word;
                    }
                    self.rest = after;
                }
                '$' => {
                    self.in_word = false;
                    let (rest, end) = after.strip_prefix('$').map_or((after, "$"), |rest| (rest, "$$"));
                    self.rest = after_math(rest, end);
                }
                _ => {
                    self.letter(c, after);
                    self.rest = after;
                }
            }
        }
    }

    fn letter(&mut self, c: char, after: &str) {
        let is_word = |c: char| c.is_alphanumeric();
        if is_ideograph(c) {
            self.add();
            self.in_word = false;
        } else if is_word(c) {
            if !self.in_word {
                self.add();
            }
            self.in_word = true;
        } else if ('\u{300}'..='\u{36f}').contains(&c) {
            // An accent written after its letter.
        } else {
            let joins = matches!(c, '-' | '.' | '\'' | '’') && after.starts_with(|next| is_word(next) || next == '\\');
            self.in_word &= joins;
        }
    }

    fn add(&mut self) {
        match self.kind {
            Kind::Text => self.count.text += 1,
            Kind::Heading => self.count.headings += 1,
            Kind::Note => self.count.notes += 1,
            Kind::Skipped => {}
        }
    }

    /// Reads a command after its backslash. Returns whether the document ends here.
    fn command(&mut self, open: &mut Vec<(Kind, bool)>) -> bool {
        let length = self.rest.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(self.rest.len());
        let (name, rest) = self.rest.split_at(length);
        if name.is_empty() {
            self.sign();
            return false;
        }
        self.rest = rest;
        if LETTERS.contains(&name) {
            self.letter('a', "");
            self.rest = rest.trim_start_matches([' ', '\t']);
            return false;
        }
        if ACCENTS.contains(&name) {
            self.accented();
            return false;
        }
        self.in_word = false;
        self.rest = rest.strip_prefix('*').unwrap_or(rest);
        match name {
            "begin" => self.begin(open),
            "end" => {
                let environment = self.argument().unwrap_or_default();
                if environment == "document" {
                    return true;
                }
                if let Some((kind, _)) = open.pop() {
                    self.kind = kind;
                }
            }
            "verb" | "lstinline" => {
                if name == "lstinline" {
                    self.options();
                }
                if let Some(quote) = self.rest.chars().next() {
                    let rest = &self.rest[quote.len_utf8()..];
                    let end = if quote == '{' { closing(rest, '{', '}') } else { rest.find(quote) };
                    self.rest = end.and_then(|end| rest.get(end + quote.len_utf8()..)).unwrap_or_default();
                }
            }
            "def" | "gdef" | "edef" => {
                self.rest = self.rest.find('{').map_or("", |at| &self.rest[at..]);
                self.argument();
            }
            "newcommand" | "renewcommand" | "providecommand" | "DeclareMathOperator" => {
                if !self.rest.trim_start().starts_with('{') {
                    // `\newcommand\x{…}`
                    self.rest = self.rest.find(['{', '[']).map_or("", |at| &self.rest[at..]);
                    self.argument();
                } else {
                    self.argument();
                    self.argument();
                }
            }
            _ if HEADINGS.contains(&name) => self.group(open, Kind::Heading),
            _ if NOTES.contains(&name) => self.group(open, Kind::Note),
            // Its option is printed.
            "item" => {}
            _ => {
                let known = ARGUMENTS.iter().find(|(known, _)| *known == name).map(|(_, arguments)| *arguments);
                let named = usize::from(name.ends_with("cite") || name.ends_with("ref"));
                for _ in 0..known.unwrap_or(named) {
                    self.argument();
                }
                self.options();
                if self.rest.starts_with('{') {
                    open.push((self.kind, true));
                    self.rest = &self.rest[1..];
                }
            }
        }
        false
    }

    /// A command of one sign, such as `\%` or `\'`.
    fn sign(&mut self) {
        let Some(sign) = self.rest.chars().next() else { return };
        self.rest = &self.rest[sign.len_utf8()..];
        match sign {
            '\'' | '"' | '`' | '^' | '~' | '=' | '.' => self.accented(),
            '-' => {}
            '(' => self.rest = after_math(self.rest, "\\)"),
            '[' => self.rest = after_math(self.rest, "\\]"),
            '\\' => {
                // A new line, with the space below it: `\\*[2pt]`.
                self.in_word = false;
                self.rest = self.rest.strip_prefix('*').unwrap_or(self.rest);
                self.options();
            }
            _ => self.in_word = false,
        }
    }

    /// The letter under an accent, with or without braces.
    fn accented(&mut self) {
        let rest = self.rest.trim_start_matches([' ', '\t']);
        let (rest, braced) = rest.strip_prefix('{').map_or((rest, false), |rest| (rest, true));
        let letter = rest.strip_prefix('\\').unwrap_or(rest);
        let Some(c) = letter.chars().next().filter(|c| c.is_alphabetic()) else { return };
        self.letter(c, "");
        let after = &letter[c.len_utf8()..];
        self.rest = if letter.len() < rest.len() { after.trim_start_matches([' ', '\t']) } else { after };
        if braced {
            self.rest = self.rest.strip_prefix('}').unwrap_or(self.rest);
        }
    }

    fn begin(&mut self, open: &mut Vec<(Kind, bool)>) {
        let name = self.argument().unwrap_or_default();
        let plain = name.trim_end_matches('*');
        if name == "document" {
            self.kind = Kind::Text;
            open.clear();
            return;
        }
        if SKIPPED.contains(&plain) {
            let end = format!("\\end{{{name}}}");
            self.rest = self.rest.split_once(&end).map_or("", |(_, rest)| rest);
            return;
        }
        open.push((self.kind, true));
        // `\begin{minipage}{5cm}`: arguments, not text. An option can be a theorem's name.
        while self.rest.starts_with('{') {
            self.argument();
        }
        if FLOATS.contains(&plain) {
            self.kind = Kind::Skipped;
        }
    }

    /// Reads what follows as `kind`, up to its closing brace.
    fn group(&mut self, open: &mut Vec<(Kind, bool)>, kind: Kind) {
        self.options();
        let rest = self.rest.trim_start();
        if let Some(rest) = rest.strip_prefix('{') {
            open.push((self.kind, true));
            self.kind = kind;
            self.rest = rest;
        }
    }

    /// Skips `[…]`, as many as there are.
    fn options(&mut self) {
        /// Longer than any real option. Without a limit, many open brackets would each be looked for to the end.
        const LONGEST: usize = 2000;
        while let Some(rest) = self.rest.strip_prefix('[') {
            let near = rest.char_indices().nth(LONGEST).map_or(rest, |(end, _)| &rest[..end]);
            let near = near.split("\n\n").next().unwrap_or_default();
            let Some(end) = closing(near, '[', ']') else { return };
            self.rest = &rest[end + 1..];
        }
    }

    /// Skips the next `{…}` and the options around it, and returns what is in it.
    fn argument(&mut self) -> Option<&'a str> {
        self.options();
        let inside = self.rest.trim_start().strip_prefix('{')?;
        let end = closing(inside, '{', '}');
        self.rest = end.map_or("", |end| &inside[end + 1..]);
        self.options();
        Some(&inside[..end.unwrap_or(inside.len())])
    }
}

/// Where the bracket closes that was opened just before `text`.
fn closing(text: &str, open: char, close: char) -> Option<usize> {
    let mut depth = 0;
    let mut escaped = false;
    for (at, c) in text.char_indices() {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == open {
            depth += 1;
        } else if c == close {
            if depth == 0 {
                return Some(at);
            }
            depth -= 1;
        }
    }
    None
}

/// What follows `end`. Math never goes over an empty line, so a forgotten `$` costs one paragraph.
fn after_math<'a>(text: &'a str, end: &str) -> &'a str {
    let mut from = 0;
    let mut blank = false;
    while let Some(c) = text[from..].chars().next() {
        let rest = &text[from..];
        if let Some(after) = rest.strip_prefix(end) {
            return after;
        }
        match c {
            '\n' if blank => return rest,
            '\n' => blank = true,
            c if c.is_whitespace() => {}
            _ => blank = false,
        }
        from += c.len_utf8();
        if c == '\\' {
            from += text[from..].chars().next().map_or(0, char::len_utf8);
        }
    }
    ""
}

/// Chinese and Japanese have no spaces between words; `texcount` counts their characters.
pub fn is_ideograph(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{20000}'..='\u{2ffff}')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counted(tex: &str) -> (u32, u32, u32) {
        let Count { text, headings, notes } = count(tex);
        (text, headings, notes)
    }

    fn body(tex: &str) -> (u32, u32, u32) {
        counted(&format!("\\documentclass{{article}}\n\\begin{{document}}\n{tex}\n\\end{{document}}\n"))
    }

    #[test]
    fn counts_like_texcount() {
        for (tex, expected) in [
            ("In 1984 and 3.14 or x2", (6, 0, 0)),
            ("well-known two--three it's e.g.", (5, 0, 0)),
            (r"A~b c---d 50\% x\,y {\bf g h} \textbf{i}j", (11, 0, 0)),
            (r"\begin{tabular}{ll} one & two\end{tabular} z", (1, 0, 0)),
            (r"\begin{itemize}\item one two\end{itemize}", (2, 0, 0)),
            (r"\href{http://a.b/c}{link text} \url{http://x}", (2, 0, 0)),
            (r"\emph{a} \textcolor{red}{b c}", (3, 0, 0)),
            (r"\title{My Title}\maketitle", (0, 2, 0)),
            (r"\section*{Star head}\subsection[short]{Long head}", (0, 4, 0)),
            (r"a \[x+y\] b \(z\) c $$q$$ d $e$", (4, 0, 0)),
            (r"\begin{align}a&=b\\\text{if so}\end{align}", (0, 0, 0)),
            (r"\begin{lstlisting}int a;\end{lstlisting} \verb|q r| x", (1, 0, 0)),
            (r"\begin{thebibliography}{9}\bibitem{a} Some\end{thebibliography}", (0, 0, 0)),
            (r#"Luận văn caf\'e na\"\i ve"#, (4, 0, 0)),
            (r"\mycommand{hidden words} after", (3, 0, 0)),
            (r"\newcommand{\x}{def words} hi", (1, 0, 0)),
            (r"x\footnote{In a note}", (1, 0, 3)),
            (r"\begin{figure}\includegraphics[width=1cm]{pic}\caption{A cap}\end{figure}", (0, 0, 2)),
            (r"\cite[see][p. 3]{k} \ref{a} \label{c d} \hspace{1cm} w", (1, 0, 0)),
            ("a % b c\nd", (2, 0, 0)),
            (r"50\% off", (2, 0, 0)),
            (r"a \lstinline[language=C]{int x} b \lstinline{f{}(y)} c \lstinline!z w! d", (4, 0, 0)),
            (r"a \\[2pt] b \\*[1 cm] c", (3, 0, 0)),
        ] {
            assert_eq!(body(tex), expected, "{tex}");
        }
    }

    #[test]
    fn accents_belong_to_their_word() {
        for tex in [r"gar\c{c}on", r"\'{E}cole", r"\o re", r"Stra\ss e", "wo%\nrd", r"hy\-phen", "Vie\u{302}\u{323}t"] {
            assert_eq!(body(tex), (1, 0, 0), "{tex}");
        }
    }

    #[test]
    fn a_character_of_chinese_or_japanese_is_a_word() {
        assert_eq!(body("你好 world"), (3, 0, 0));
    }

    #[test]
    fn definitions_with_options_are_skipped() {
        assert_eq!(body(r"\newcommand{\x}[2][a b]{c d} \setlength{\parindent}{0 pt} \def\y#1{e f} w"), (1, 0, 0));
        assert_eq!(body(r"\parencite{a} \cref{b} \textcite[p. 3]{c} w"), (1, 0, 0));
        assert_eq!(body(r"\begin{minipage}{0.5\textwidth}in it\end{minipage}"), (2, 0, 0));
    }

    #[test]
    fn a_figure_counts_only_its_caption() {
        assert_eq!(body("a\n\\begin{table}[h]\\centering\\caption[c]{One two}\\label{t}\\end{table} b"), (2, 0, 2));
    }

    #[test]
    fn many_unclosed_brackets_are_read_in_time() {
        let start = std::time::Instant::now();
        assert_eq!(body(&r"\a[".repeat(100_000)), (0, 0, 0));
        assert_eq!(body("\\a[b\n\nc d"), (3, 0, 0), "an option never goes over an empty line");
        assert!(start.elapsed().as_secs() < 4, "{:?}", start.elapsed());
    }

    #[test]
    fn only_the_body_counts() {
        let tex = "\\documentclass[a4 paper]{article}\nstray\n\\title{Two words}\\author{A B}\n% \\begin{document} no\n\
                   \\begin{document}\nOne \\end{document}\nafter it";
        assert_eq!(counted(tex), (1, 2, 0));
    }

    #[test]
    fn a_file_without_a_body_counts_whole() {
        assert_eq!(counted("\\section{Data}\nSome text."), (2, 1, 0));
    }

    #[test]
    fn unclosed_things_do_not_hang_or_panic() {
        assert_eq!(body(r"\footnote{a b"), (0, 0, 2));
        assert_eq!(body("a $x\n\nb c"), (3, 0, 0));
        assert_eq!(counted(r"a \begin{tabular} b"), (1, 0, 0));
        for tex in [
            "\\",
            "\\begin",
            "\\begin{",
            "\\verb",
            "\\verb|",
            "$$",
            "\\(",
            "\\cite[",
            "}}}",
            "{",
            "\\'",
            "%",
            "\\section",
            "",
        ] {
            counted(tex);
            body(tex);
        }
    }

    #[test]
    fn windows_line_endings() {
        assert_eq!(body("a b\r\n\r\n% c\r\nd-\r\ne"), (4, 0, 0));
    }
}
