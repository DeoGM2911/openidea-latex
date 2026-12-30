//! Reads the commands a document defines, and writes the ones a formula needs for KaTeX, which draws it.

use crate::math::{MOST_BYTES, after_command, line_end, math_environment, skip_group};
use crate::target::{Files, code, folder, join, same, with_tex};
use std::collections::{BTreeMap, BTreeSet};

const MOST_FILES: usize = 300;

/// What KaTeX lacks: a command, its parameters, and the nearest thing it has.
const MISSING: [(&str, &str, &str); 15] = [
    ("\\label", "#1", ""),
    ("\\ensuremath", "#1", "{#1}"),
    ("\\mbox", "", "\\text"),
    ("\\mathds", "", "\\mathbb"),
    ("\\mathbbm", "", "\\mathbb"),
    ("\\xspace", "", ""),
    ("\\intertext", "#1", "\\text{#1}\\\\"),
    ("\\shortintertext", "#1", "\\text{#1}\\\\"),
    ("\\shoveleft", "#1", "#1"),
    ("\\shoveright", "#1", "#1"),
    ("\\lefteqn", "#1", "\\mathrlap{#1}"),
    ("\\displaybreak", "", ""),
    ("\\vspace", "#1", ""),
    ("\\leftroot", "#1", ""),
    ("\\uproot", "#1", ""),
];

/// A document's commands, in the order LaTeX reads them.
#[derive(Debug, Default)]
pub struct Commands {
    /// Each name, and its definition for KaTeX.
    definitions: Vec<(String, String)>,
    /// The last definition of each name.
    last: BTreeMap<String, usize>,
    /// The commands that can begin or end a formula, such as `\be` for `\begin{equation}`.
    shortcuts: BTreeMap<String, Meaning>,
    /// The user's own environments: what they begin with and end with.
    environments: BTreeMap<String, (Meaning, String)>,
}

/// What a command stands for.
#[derive(Clone, Debug)]
struct Meaning {
    /// How many arguments it takes.
    count: usize,
    /// The first of them, when it can be left out.
    default: Option<String>,
    body: String,
}

/// A command or environment that can begin a formula.
pub struct Opening {
    /// What it stands for, with its arguments.
    pub tex: String,
    /// The offset after it and its arguments.
    pub after: usize,
    /// The text that ends it, and what that stands for. None for a command.
    pub end: Option<(String, String)>,
}

/// The commands of the document `main`, from its files and from the packages and classes beside it.
pub fn read(main: &str, files: &impl Files) -> Commands {
    let mut reader =
        Reader { dir: folder(main), files, seen: Vec::new(), commands: Commands::default(), macros: BTreeMap::new() };
    reader.file(main.to_owned());
    reader.finish()
}

impl Commands {
    /// Definitions of what `tex` uses, for KaTeX, and of what those use.
    pub fn needed(&self, tex: &str) -> String {
        let (mut own, mut missing) = (BTreeSet::new(), BTreeSet::new());
        let mut open = vec![tex];
        while let Some(tex) = open.pop() {
            for name in names(tex) {
                if let Some(index) = self.last.get(name) {
                    if own.insert(*index) {
                        open.push(&self.definitions[*index].1);
                    }
                } else if let Some(index) = MISSING.iter().position(|(known, ..)| *known == name) {
                    missing.insert(index);
                }
            }
        }
        let missing = missing.into_iter().map(|index| MISSING[index]);
        let missing = missing.map(|(name, parameters, body)| format!("\\def{name}{parameters}{{{body}}}"));
        missing.chain(own.into_iter().map(|index| self.definitions[index].1.clone())).collect()
    }

    /// The user's own command or environment at `at`, if it can begin a formula.
    pub fn opening(&self, text: &str, at: usize) -> Option<Opening> {
        let name = name_at(text, at);
        let mut arguments = Arguments { text, pos: at + name.len() };
        let (meaning, end) = if name == "\\begin" {
            let name = arguments.group()?;
            let (begin, end) = self.environments.get(name)?;
            (begin, Some((format!("\\end{{{name}}}"), end.clone())))
        } else {
            (self.shortcuts.get(name)?, None)
        };
        let mut values = Vec::new();
        if let Some(default) = meaning.default.as_deref().filter(|_| meaning.count > 0) {
            values.push(arguments.optional().unwrap_or(default));
        }
        while values.len() < meaning.count {
            values.push(arguments.value()?);
        }
        Some(Opening { tex: substituted(&meaning.body, &values), after: arguments.pos, end })
    }

    /// The user's own command that `text` begins with and what it stands for, if that has `close` in it.
    pub fn closing<'a>(&'a self, text: &'a str, close: &str) -> Option<(&'a str, &'a str)> {
        let name = if text.starts_with('\\') { name_at(text, 0) } else { return None };
        let meaning = self.shortcuts.get(name).filter(|meaning| meaning.count == 0 && meaning.body.contains(close))?;
        Some((name, &meaning.body))
    }

    fn define(&mut self, name: &str, definition: String) {
        self.last.insert(name.to_owned(), self.definitions.len());
        self.definitions.push((name.to_owned(), definition));
    }
}

/// `tex` without comments, and with the names of labels in place of references.
pub fn adapted(tex: &str) -> String {
    let tex = uncommented(tex);
    let mut result = String::with_capacity(tex.len());
    let mut pos = 0;
    while let Some(at) = tex[pos..].find('\\').map(|i| pos + i) {
        result.push_str(&tex[pos..at]);
        let name = name_at(&tex, at);
        pos = at + name.len();
        let star = tex[pos..].starts_with('*');
        let group = pos + usize::from(star);
        let known = matches!(name, "\\ref" | "\\eqref" | "\\pageref" | "\\autoref" | "\\nameref" | "\\cref" | "\\Cref");
        match skip_group(&tex, group).filter(|_| known) {
            Some(end) => {
                let label: String = tex[group + 1..end - 1].chars().fold(String::new(), |mut label, c| {
                    if matches!(c, '_' | '&' | '%' | '$') {
                        label.push('\\');
                    }
                    label.push(c);
                    label
                });
                let (open, close) = if name == "\\eqref" { ("(", ")") } else { ("", "") };
                result.push_str(&format!("{open}\\text{{{label}}}{close}"));
                pos = end;
            }
            None => result.push_str(name),
        }
    }
    result + &tex[pos..]
}

fn uncommented(tex: &str) -> String {
    tex.lines().map(code).collect::<Vec<_>>().join("\n")
}

/// The command that begins at the backslash at `at`. `@` counts as a letter, as in packages and in KaTeX.
fn name_at(text: &str, at: usize) -> &str {
    let rest = &text[at + 1..];
    let letters = rest.bytes().take_while(|byte| byte.is_ascii_alphabetic() || *byte == b'@').count();
    let length = if letters > 0 { letters } else { rest.chars().next().map_or(0, char::len_utf8) };
    &text[at..at + 1 + length]
}

/// The commands in `tex`.
fn names(tex: &str) -> impl Iterator<Item = &str> {
    let mut pos = 0;
    std::iter::from_fn(move || {
        let at = pos + tex[pos..].find('\\')?;
        let name = name_at(tex, at);
        pos = at + name.len();
        Some(name)
    })
}

struct Reader<'a, F> {
    /// LaTeX looks files up from the document's folder.
    dir: &'a str,
    files: &'a F,
    seen: Vec<String>,
    commands: Commands,
    /// What each command stands for now.
    macros: BTreeMap<String, Meaning>,
}

impl<F: Files> Reader<'_, F> {
    fn file(&mut self, path: String) {
        if self.seen.len() >= MOST_FILES || self.seen.iter().any(|seen| same(seen, &path)) {
            return;
        }
        let text = self.files.read(&path);
        self.seen.push(path);
        let Some(text) = text else { return };
        let mut pos = 0;
        while let Some(found) = text[pos..].find(['\\', '%']) {
            pos += found;
            pos = if text[pos..].starts_with('%') {
                line_end(&text, pos)
            } else {
                self.command(&text, pos).unwrap_or_else(|| after_command(&text, pos))
            };
        }
    }

    /// Reads the command at `at` when it defines something or names files. Returns the offset after it.
    fn command(&mut self, text: &str, at: usize) -> Option<usize> {
        let (statement, end) = statement(text, at)?;
        match statement {
            Statement::Files(names) => {
                for name in names {
                    self.file(join(self.dir, &name));
                }
            }
            Statement::Command { name, only_if_new, .. } if only_if_new && self.commands.last.contains_key(name) => {}
            Statement::Command { name, definition, meaning, .. } => {
                self.commands.define(name, definition);
                // `\let` takes the meaning that the other command has now.
                let meaning = meaning.map(|meaning| self.macros.get(&meaning.body).cloned().unwrap_or(meaning));
                match meaning {
                    Some(meaning) => self.macros.insert(name.to_owned(), meaning),
                    None => self.macros.remove(name),
                };
            }
            Statement::Environment { name, begin, end } => {
                self.commands.environments.insert(name.to_owned(), (begin, end));
            }
        }
        Some(end)
    }

    /// Keeps the commands and environments that can begin or end a formula.
    fn finish(mut self) -> Commands {
        let mut unfolder = Unfolder { macros: &self.macros, known: BTreeMap::new() };
        for (name, meaning) in &self.macros {
            if let Some(body) = unfolder.tex(&meaning.body, 0).filter(|body| has_delimiter(body)) {
                self.commands.shortcuts.insert(name.clone(), Meaning { body, ..meaning.clone() });
            }
        }
        for (name, (begin, end)) in std::mem::take(&mut self.commands.environments) {
            if let (Some(body), Some(end)) = (unfolder.tex(&begin.body, 0), unfolder.tex(&end, 0)) {
                self.commands.environments.insert(name, (Meaning { body, ..begin }, end));
            }
        }
        self.commands
    }
}

/// Replaces the commands that stand for the start or end of an environment or formula.
struct Unfolder<'a> {
    macros: &'a BTreeMap<String, Meaning>,
    /// What each command stands for, if it is such a one. While that is looked for, it counts as none.
    known: BTreeMap<String, Option<String>>,
}

impl Unfolder<'_> {
    fn tex(&mut self, tex: &str, depth: usize) -> Option<String> {
        const MOST_DEPTH: usize = 20;
        let mut result = String::new();
        let mut pos = 0;
        while let Some(at) = tex[pos..].find('\\').map(|i| pos + i) {
            let name = name_at(tex, at);
            result.push_str(&tex[pos..at]);
            result.push_str(self.command(name, depth).as_deref().unwrap_or(name));
            pos = at + name.len();
            if depth > MOST_DEPTH || result.len() > MOST_BYTES {
                return None;
            }
        }
        Some(result + &tex[pos..])
    }

    fn command(&mut self, name: &str, depth: usize) -> Option<String> {
        if let Some(known) = self.known.get(name) {
            return known.clone();
        }
        self.known.insert(name.to_owned(), None);
        let environment = |name: &str| math_environment(name).map(|_| name.to_owned());
        let tex = match self.macros.get(name) {
            Some(meaning) if meaning.count == 0 => self.tex(&meaning.body, depth + 1).filter(|tex| has_delimiter(tex)),
            Some(_) => None,
            // LaTeX defines `\equation` and `\endequation` for the environment.
            None => match name[1..].strip_prefix("end").and_then(environment) {
                Some(name) => Some(format!("\\end{{{name}}}")),
                None => environment(&name[1..]).map(|name| format!("\\begin{{{name}}}")),
            },
        };
        self.known.insert(name.to_owned(), tex.clone());
        tex
    }
}

fn has_delimiter(tex: &str) -> bool {
    tex.contains('$') || names(tex).any(|name| matches!(name, "\\begin" | "\\end" | "\\[" | "\\]" | "\\(" | "\\)"))
}

/// `body` with the `arguments` in place of `#1`, `#2`, …
fn substituted(body: &str, arguments: &[&str]) -> String {
    let mut result = String::with_capacity(body.len());
    let mut chars = body.chars();
    while let Some(c) = chars.next() {
        let digit = chars.clone().next().and_then(|c| c.to_digit(10)).filter(|_| c == '#');
        match digit.and_then(|digit| arguments.get((digit as usize).wrapping_sub(1))) {
            Some(argument) => {
                result.push_str(argument);
                chars.next();
            }
            None => {
                result.push(c);
                if c == '\\' {
                    result.extend(chars.next());
                }
            }
        }
    }
    result
}

/// What one command in a file says.
enum Statement<'a> {
    /// Names files, as seen from the document's folder.
    Files(Vec<String>),
    Command {
        name: &'a str,
        /// For KaTeX.
        definition: String,
        /// None when it can't be the start or end of a formula.
        meaning: Option<Meaning>,
        only_if_new: bool,
    },
    Environment {
        name: &'a str,
        begin: Meaning,
        end: String,
    },
}

/// The offset after the definition at `at`, if there is one.
pub fn definition_end(text: &str, at: usize) -> Option<usize> {
    if text[at..].starts_with('\\') { statement(text, at).map(|(_, end)| end) } else { None }
}

/// Reads the command at `at` when it defines something or names files, and returns the offset after it.
fn statement(text: &str, at: usize) -> Option<(Statement<'_>, usize)> {
    let command = name_at(text, at);
    let mut arguments = Arguments { text, pos: at + command.len() };
    let mut only_if_new = false;
    let (name, definition, meaning) = match command {
        "\\input" | "\\include" | "\\subfile" => {
            let name = arguments.file()?;
            let name = if name.ends_with(".sty") { name.to_owned() } else { with_tex(name) };
            return Some((Statement::Files(vec![name]), arguments.pos));
        }
        "\\usepackage" | "\\RequirePackage" | "\\documentclass" | "\\LoadClass" => {
            arguments.optional();
            let extension = if command.ends_with("ackage") { "sty" } else { "cls" };
            let names = arguments.group()?.split(',').map(|name| format!("{}.{extension}", name.trim())).collect();
            return Some((Statement::Files(names), arguments.pos));
        }
        "\\newenvironment" | "\\renewenvironment" => {
            arguments.star();
            let name = arguments.group()?.trim();
            let begin = arguments.meaning()?;
            let end = adapted(arguments.value()?);
            return Some((Statement::Environment { name, begin, end }, arguments.pos));
        }
        "\\newcommand" | "\\renewcommand" | "\\providecommand" | "\\DeclareRobustCommand" => {
            only_if_new = command == "\\providecommand";
            arguments.star();
            let name = arguments.name()?;
            let meaning = arguments.meaning()?;
            (name, with_arguments(name, &meaning)?, Some(meaning))
        }
        "\\def" | "\\gdef" | "\\edef" | "\\xdef" => {
            let name = arguments.name()?;
            let open = arguments.pos + text[arguments.pos..].find(['{', '}'])?;
            let parameters = uncommented(&text[arguments.pos..open]);
            let parameters = parameters.trim();
            arguments.pos = open;
            let body = adapted(arguments.group()?);
            let definition = format!("\\def{name}{parameters}{{{body}}}");
            let count = parameters.matches('#').count();
            let is_plain = parameters == numbered(1, count);
            (name, definition, is_plain.then_some(Meaning { count, default: None, body }))
        }
        "\\let" => {
            let name = arguments.name()?;
            arguments.skip_space();
            arguments.pos += usize::from(text[arguments.pos..].starts_with('='));
            let other = arguments.value()?;
            let meaning = Meaning { count: 0, default: None, body: other.to_owned() };
            (name, format!("\\let{name}={other} "), Some(meaning))
        }
        "\\DeclareMathOperator" => {
            let star = if arguments.star() { "*" } else { "" };
            let name = arguments.name()?;
            let body = adapted(arguments.value()?);
            (name, format!("\\def{name}{{\\operatorname{star}{{{body}}}}}"), None)
        }
        "\\DeclarePairedDelimiter" => {
            let name = arguments.name().filter(|name| is_word(name))?;
            let (left, right) = (arguments.value()?, arguments.value()?);
            let definition = format!(
                "\\def{name}{{\\@ifnextchar*{{{name}@s}}{{\\@ifnextchar[{{{name}@b}}{{{name}@o}}}}}}\
                 \\def{name}@s*#1{{\\left{left}#1\\right{right}}}\
                 \\def{name}@b[#1]#2{{\\mathopen{{#1{left}}}#2\\mathclose{{#1{right}}}}}\
                 \\def{name}@o#1{{{left}#1{right}}}"
            );
            (name, definition, None)
        }
        _ => return None,
    };
    Some((Statement::Command { name, definition, meaning, only_if_new }, arguments.pos))
}

/// `#1#2…`, from the parameter `from` to the last of `count`.
fn numbered(from: usize, count: usize) -> String {
    (from..=count).map(|n| format!("#{n}")).collect()
}

/// `\newcommand` as `\def`, which also replaces what KaTeX has by the same name.
fn with_arguments(name: &str, meaning: &Meaning) -> Option<String> {
    let Meaning { count, default, body } = meaning;
    match default {
        Some(default) if *count > 0 => is_word(name).then(|| {
            format!(
                "\\def{name}{{\\@ifnextchar[{{{name}@o}}{{{name}@o[{{{default}}}]}}}}\\def{name}@o[#1]{}{{{body}}}",
                numbered(2, *count)
            )
        }),
        _ => Some(format!("\\def{name}{}{{{body}}}", numbered(1, *count))),
    }
}

/// Whether other names can be made from the command `name`.
fn is_word(name: &str) -> bool {
    name[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '@')
}

/// Reads the arguments after a command.
struct Arguments<'a> {
    text: &'a str,
    pos: usize,
}

impl<'a> Arguments<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.pos..]
    }

    fn skip_space(&mut self) {
        loop {
            self.pos += self.rest().len() - self.rest().trim_start().len();
            if !self.rest().starts_with('%') {
                return;
            }
            self.pos = line_end(self.text, self.pos);
        }
    }

    fn star(&mut self) -> bool {
        self.skip_space();
        let star = self.rest().starts_with('*');
        self.pos += usize::from(star);
        star
    }

    /// The inside of `{…}`.
    fn group(&mut self) -> Option<&'a str> {
        self.skip_space();
        let (start, end) = (self.pos, skip_group(self.text, self.pos)?);
        self.pos = end;
        Some(&self.text[start + 1..end - 1])
    }

    /// The inside of `[…]`, if it comes next.
    fn optional(&mut self) -> Option<&'a str> {
        self.skip_space();
        let start = self.pos + self.rest().strip_prefix('[').map(|_| 1)?;
        let mut pos = start;
        loop {
            pos += self.text[pos..].find(['{', ']', '\\'])?;
            pos = match self.text.as_bytes()[pos] {
                b'{' => skip_group(self.text, pos)?,
                b'\\' => pos + name_at(self.text, pos).len(),
                _ => break,
            };
        }
        self.pos = pos + 1;
        Some(&self.text[start..pos])
    }

    /// What a new command or environment stands for: its number of arguments, a default for the first, and its body.
    fn meaning(&mut self) -> Option<Meaning> {
        let count = self.optional().map_or(Some(0), |count| count.trim().parse().ok()).filter(|count| *count <= 9)?;
        let default = self.optional().map(str::to_owned);
        Some(Meaning { count, default, body: adapted(self.value()?) })
    }

    /// An argument: a group, a command or a character.
    fn value(&mut self) -> Option<&'a str> {
        self.skip_space();
        let start = self.pos;
        match self.rest().chars().next()? {
            '{' => self.group(),
            '}' => None,
            '\\' => {
                let name = name_at(self.text, start);
                self.pos += name.len();
                Some(name)
            }
            c => {
                self.pos += c.len_utf8();
                Some(&self.text[start..self.pos])
            }
        }
    }

    /// The command to define, in braces or not.
    fn name(&mut self) -> Option<&'a str> {
        let name = self.value()?.trim();
        let is_command = name.len() > 1 && name.starts_with('\\') && name_at(name, 0) == name;
        // Without these no formula could be drawn.
        (is_command && !matches!(name, "\\\\" | "\\begin" | "\\end" | "\\def" | "\\let")).then_some(name)
    }

    /// A file's name, in braces or up to the next space.
    fn file(&mut self) -> Option<&'a str> {
        self.skip_space();
        let name = if self.rest().starts_with('{') {
            self.group()?
        } else {
            let length = self.rest().find([' ', '\t', '\r', '\n', '\\', '%', '}']).unwrap_or(self.rest().len());
            self.pos += length;
            &self.text[self.pos - length..self.pos]
        };
        Some(name.trim().trim_matches('"')).filter(|name| !name.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    struct Fake(BTreeMap<String, String>);

    impl Files for Fake {
        fn read(&self, path: &str) -> Option<String> {
            self.0.get(path).cloned()
        }

        fn tex_files(&self, _: &str) -> Vec<String> {
            Vec::new()
        }
    }

    fn project(files: &[(&str, &str)]) -> Commands {
        let files = files.iter().map(|(path, text)| (format!("/p/{path}"), (*text).to_owned())).collect();
        read("/p/main.tex", &Fake(files))
    }

    #[test]
    fn reads_every_kind_of_definition() {
        for (source, wanted) in [
            (r"\newcommand{\x}{\mathbb{R}}", r"\def\x{\mathbb{R}}"),
            (r"\newcommand\x{a}", r"\def\x{a}"),
            (r"\newcommand*{\x}[2]{#1^{#2}}", r"\def\x#1#2{#1^{#2}}"),
            (r"\newcommand { \x } [1] {a#1}", r"\def\x#1{a#1}"),
            (r"\newcommand\x\alpha", r"\def\x{\alpha}"),
            ("\\newcommand{\\x}% why\n  [1]% one\n  {a% b\n#1}", "\\def\\x#1{a\n#1}"),
            (r"\renewcommand{\x}{b}", r"\def\x{b}"),
            (r"\providecommand{\x}{c}", r"\def\x{c}"),
            (r"\DeclareRobustCommand{\x}{d}", r"\def\x{d}"),
            (
                r"\newcommand{\x}[2][2]{\|#2\|_{#1}}",
                r"\def\x{\@ifnextchar[{\x@o}{\x@o[{2}]}}\def\x@o[#1]#2{\|#2\|_{#1}}",
            ),
            (r"\newcommand{\x}[1][{[a]}]{#1}", r"\def\x{\@ifnextchar[{\x@o}{\x@o[{{[a]}}]}}\def\x@o[#1]{#1}"),
            (r"\def\x{e}", r"\def\x{e}"),
            (r"\global\long\def\x#1{e#1}", r"\def\x#1{e#1}"),
            (r"\gdef\x<#1,#2>{\langle#1|#2\rangle}", r"\def\x<#1,#2>{\langle#1|#2\rangle}"),
            (r"\let\x\phi", r"\let\x=\phi "),
            (r"\let\x = \phi", r"\let\x=\phi "),
            (r"\DeclareMathOperator{\x}{arg\,min}", r"\def\x{\operatorname{arg\,min}}"),
            (r"\DeclareMathOperator*\x{lim}", r"\def\x{\operatorname*{lim}}"),
            (
                r"\DeclarePairedDelimiter{\x}{\lvert}{\rvert}",
                concat!(
                    r"\def\x{\@ifnextchar*{\x@s}{\@ifnextchar[{\x@b}{\x@o}}}",
                    r"\def\x@s*#1{\left\lvert#1\right\rvert}",
                    r"\def\x@b[#1]#2{\mathopen{#1\lvert}#2\mathclose{#1\rvert}}",
                    r"\def\x@o#1{\lvert#1\rvert}"
                ),
            ),
            (r"\newcommand{\x}{\ref{a_b}}", r"\def\x{\text{a\_b}}"),
        ] {
            assert_eq!(project(&[("main.tex", source)]).needed(r"a\x b"), wanted, "{source}");
        }
        assert_eq!(project(&[("main.tex", r"\renewcommand{\|}{\Vert}")]).needed(r"\|x\|"), r"\def\|{\Vert}");
    }

    #[test]
    fn takes_only_what_is_used() {
        let commands = project(&[(
            "main.tex",
            r"\newcommand{\a}{\b\b}\newcommand{\b}{\c}\newcommand{\c}{x}\newcommand{\ab}{no}\newcommand{\s}{\s}",
        )]);
        assert_eq!(commands.needed(r"\a+\a"), r"\def\a{\b\b}\def\b{\c}\def\c{x}");
        assert_eq!(commands.needed(r"\c1"), r"\def\c{x}");
        assert_eq!(commands.needed(r"\abc + a \\ab"), "");
        assert_eq!(commands.needed(r"\s"), r"\def\s{\s}");
    }

    #[test]
    fn adds_what_katex_lacks_unless_the_user_defined_it() {
        assert_eq!(project(&[]).needed(r"a\label{x}\xspace"), r"\def\label#1{}\def\xspace{}");
        let commands = project(&[("main.tex", r"\newcommand{\mathds}{\mathbf}\newcommand{\one}{\mathbbm{1}}")]);
        assert_eq!(commands.needed(r"\mathds{1}"), r"\def\mathds{\mathbf}");
        assert_eq!(commands.needed(r"\one"), r"\def\mathbbm{\mathbb}\def\one{\mathbbm{1}}");
    }

    #[test]
    fn the_last_definition_wins_in_tex_order() {
        let commands = project(&[
            ("main.tex", "\\newcommand{\\a}{1}\n\\input{sub/more}\n\\renewcommand{\\b}{main}"),
            ("sub/more.tex", "\\renewcommand{\\a}{more}\\newcommand{\\b}{more}"),
        ]);
        assert_eq!(commands.needed(r"\a\b"), r"\def\a{more}\def\b{main}");
        // The old meaning is taken before the command changes.
        let commands = project(&[("main.tex", r"\let\oldphi\phi \renewcommand{\phi}{\oldphi'}")]);
        assert_eq!(commands.needed(r"\phi"), r"\let\oldphi=\phi \def\phi{\oldphi'}");
    }

    #[test]
    fn provide_does_not_replace() {
        let commands = project(&[("main.tex", r"\newcommand{\a}{1}\providecommand{\a}{2}")]);
        assert_eq!(commands.needed(r"\a"), r"\def\a{1}");
    }

    #[test]
    fn reads_the_documents_own_packages() {
        let commands = project(&[
            (
                "main.tex",
                "\\documentclass[a4paper]{own}\n\\usepackage{amsmath, mine}\\usepackage[x]{sub/deep}\\input ch\n\\input{more.sty}",
            ),
            ("more.sty", r"\newcommand{\f}{more}"),
            ("own.cls", "\\RequirePackage{base}\\newcommand{\\a}{cls}"),
            ("base.sty", r"\newcommand{\b}{sty}"),
            ("mine.sty", r"\newcommand{\c}{mine}"),
            ("sub/deep.sty", r"\newcommand{\d}{deep}"),
            ("ch.tex", r"\newcommand{\e}{ch}"),
        ]);
        assert_eq!(
            commands.needed(r"\a\b\c\d\e\f"),
            r"\def\b{sty}\def\a{cls}\def\c{mine}\def\d{deep}\def\e{ch}\def\f{more}"
        );
    }

    #[test]
    fn definitions_that_are_only_text_do_not_count() {
        for source in [
            r"% \newcommand{\a}{1}",
            "\\begin{verbatim}\n\\newcommand{\\a}{1}\n\\end{verbatim}",
            r"\verb|\newcommand{\a}{1}|",
            r"\newcommand{\b}{\newcommand{\a}{1}}",
        ] {
            assert_eq!(project(&[("main.tex", source)]).needed(r"\a"), "", "{source}");
        }
    }

    #[test]
    fn a_loop_of_files_ends() {
        let commands = project(&[
            ("main.tex", r"\input{a}\input{main}\newcommand{\x}{1}"),
            ("a.tex", r"\input{b}\newcommand{\y}{2}"),
            ("b.tex", r"\input{a}\input{b}"),
        ]);
        assert_eq!(commands.needed(r"\x\y"), r"\def\y{2}\def\x{1}");
    }

    #[test]
    fn broken_definitions_are_skipped() {
        for source in [r"\newcommand{\a", r"\newcommand{a}{b}", r"\newcommand", r"\def\a#1", r"\let\a", r"\def\a}{b}"] {
            assert_eq!(project(&[("main.tex", source)]).needed(r"\a"), "", "{source}");
        }
        let after = project(&[("main.tex", "\\newcommand{\\a}[x]\n\n\\newcommand{\\b}{1}")]);
        assert_eq!(after.needed(r"\b"), r"\def\b{1}");
        let sample = "\\newcommand*{\\ä}[2][é]{#1} % é\n\\let\\x= é\\def\\y#1é{\\é}\\DeclarePairedDelimiter\\z{é}{\\}}\
                      \\usepackage[é]{é,b}\\input é \\ref{é_}\\DeclareMathOperator*{\\o}{é}\\";
        for (end, _) in sample.char_indices().chain([(sample.len(), ' ')]) {
            project(&[("main.tex", &sample[..end])]).needed(&sample[..end]);
            adapted(&sample[..end]);
        }
    }

    #[test]
    fn labels_stand_for_references() {
        for (tex, wanted) in [
            (r"a \ref{eq:a_1&b}", r"a \text{eq:a\_1\&b}"),
            (r"\eqref{x} \cref{y} \Cref*{z}", r"(\text{x}) \text{y} \text{z}"),
            (r"\refstepcounter{x} \reff{x} \ref", r"\refstepcounter{x} \reff{x} \ref"),
            (r"\ref{#1}", r"\text{#1}"),
            ("a % \\ref{x}\n b \\% c", "a \n b \\% c"),
        ] {
            assert_eq!(adapted(tex), wanted);
        }
    }

    #[test]
    fn a_hundred_files_are_fast() {
        let text = "Some words with $x_1$ and \\emph{more} words.\n\\newcommand{\\n}{a}\n".repeat(300);
        let mut files = BTreeMap::from([("/p/main.tex".to_owned(), String::new())]);
        for n in 0..100 {
            files.insert(format!("/p/c{n}.tex"), text.clone());
            *files.get_mut("/p/main.tex").unwrap() += &format!("\\input{{c{n}}}\n");
        }
        let files = Fake(files);
        let start = std::time::Instant::now();
        assert_eq!(read("/p/main.tex", &files).needed(r"\n"), r"\def\n{a}");
        let took = start.elapsed().as_secs_f64() * 1000.0;
        println!("{took:.1} ms");
        assert!(took < if cfg!(debug_assertions) { 1000.0 } else { 50.0 }, "{took} ms");
    }
}
