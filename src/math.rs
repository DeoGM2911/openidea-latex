//! Finds the formula at a place in LaTeX source.

use crate::commands::{Commands, Opening, adapted, definition_end};
use crate::target::code;
use std::ops::Range;

/// Longer formulas are not drawn.
pub const MOST_BYTES: usize = 8 << 10;
/// OpenIDEA takes up to 64 KiB.
const MOST_CARD_BYTES: usize = 60 << 10;

/// Environments that LaTeX sets in math mode, and the ones they are drawn with, without numbers.
const ENVIRONMENTS: [(&str, Kind); 9] = [
    ("math", Kind::Inline),
    ("displaymath", Kind::Display),
    ("equation", Kind::Environment("equation*")),
    ("align", Kind::Environment("align*")),
    ("gather", Kind::Environment("gather*")),
    ("multline", Kind::Environment("gather*")),
    ("eqnarray", Kind::Environment("eqnarray")),
    ("flalign", Kind::Environment("align*")),
    ("alignat", Kind::Environment("alignat*")),
];

/// Environments whose text is not read as LaTeX.
const VERBATIM: [&str; 9] =
    ["verbatim", "Verbatim", "BVerbatim", "LVerbatim", "lstlisting", "minted", "alltt", "comment", "filecontents"];

#[derive(Clone, Debug, PartialEq)]
pub struct Formula {
    /// With its delimiters.
    pub range: Range<usize>,
    /// Without them, and with the user's own commands for them replaced.
    pub body: String,
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Inline,
    Display,
    /// An environment, by the name it is drawn with.
    Environment(&'static str),
}

/// The formula around the byte offset `at`, also when it begins or ends with one of the user's own `commands`. A formula
/// can't contain an empty line, so only one paragraph is read.
pub fn formula_at(text: &str, at: usize, commands: &Commands) -> Option<Formula> {
    let paragraph = paragraph(text, at.min(text.len()))?;
    let (mut pos, end) = (paragraph.start, paragraph.end);
    if let Some(after) = verbatim_end(text, pos) {
        pos = after;
    }
    while pos <= at && pos < end {
        let rest = &text[pos..end];
        match rest.as_bytes()[0] {
            b'%' => {
                pos = line_end(text, pos);
                continue;
            }
            b'$' | b'\\' => {}
            _ => {
                pos += rest.find(['%', '$', '\\']).unwrap_or(rest.len());
                continue;
            }
        }
        // Definitions hold parts of formulas.
        if let Some(after) = definition_end(text, pos) {
            pos = after;
            continue;
        }
        let (opening, next) = match opener(rest) {
            Some((length, ..)) => {
                (Some(Opening { tex: rest[..length].to_owned(), after: pos + length, end: None }), pos + length)
            }
            None => (commands.opening(text, pos).filter(|opening| opening.after <= end), after_command(text, pos)),
        };
        // Without its partner it is no formula, but another one can follow.
        let Some((stop, body, kind)) = opening.and_then(|opening| finish(text, end, opening, commands)) else {
            pos = next;
            continue;
        };
        if at <= stop {
            let is_empty = body.lines().all(|line| code(line).trim().is_empty());
            return (!is_empty).then_some(Formula { range: pos..stop, body, kind });
        }
        pos = stop;
    }
    None
}

/// Finds the end of the formula that `opening` begins. Returns the offset after it, its inside and its kind.
fn finish(text: &str, end: usize, opening: Opening, commands: &Commands) -> Option<(usize, String, Kind)> {
    let tex = opening.tex.trim_start();
    let (length, close, kind) = opener(tex)?;
    let closed = |tex: &str| {
        let stop = closing(tex, length..tex.len(), &close, |_| false)?;
        Some((tex[length..stop].to_owned(), stop + close.len()))
    };
    if let Some((literal, last)) = opening.end {
        let stop = closing(text, opening.after..end, &literal, |_| false)?;
        let (body, _) = closed(&format!("{tex}{}{last}", &text[opening.after..stop]))?;
        return Some((stop + literal.len(), body, kind));
    }
    // A command can hold a whole formula. With other text beside it, it is not only that.
    if let Some((body, after)) = closed(tex) {
        let more = tex[after..].trim_start();
        return (more.is_empty() || more.starts_with('\\')).then_some((opening.after, body, kind));
    }
    // A command that ends a short formula would mostly be one inside this one, such as `\newcommand{\eps}{$\varepsilon$}`.
    let ends = |rest: &str| close != "$" && commands.closing(rest, &close).is_some();
    let stop = closing(text, opening.after..end, &close, ends)?;
    let (name, last) = commands.closing(&text[stop..], &close).unwrap_or((&close, &close));
    let (body, _) = closed(&format!("{tex}{}{last}", &text[opening.after..stop]))?;
    Some((stop + name.len(), body, kind))
}

/// What `rest` begins, if that is a formula: the length of its start, its end, and its kind.
fn opener(rest: &str) -> Option<(usize, String, Kind)> {
    for (open, close, kind) in [
        ("$$", "$$", Kind::Display),
        ("$", "$", Kind::Inline),
        ("\\(", "\\)", Kind::Inline),
        ("\\[", "\\]", Kind::Display),
    ] {
        if rest.starts_with(open) {
            return Some((open.len(), close.to_owned(), kind));
        }
    }
    let name = rest.strip_prefix("\\begin{")?.split_once('}')?.0;
    Some(("\\begin{}".len() + name.len(), format!("\\end{{{name}}}"), math_environment(name)?))
}

/// The lines around `at` up to the nearest empty ones; none when it is on one.
fn paragraph(text: &str, at: usize) -> Option<Range<usize>> {
    let is_empty = |line: &[u8]| line.iter().all(u8::is_ascii_whitespace);
    let bytes = text.as_bytes();
    let line_start = |at: usize| bytes[..at].iter().rposition(|byte| *byte == b'\n').map_or(0, |i| i + 1);
    let mut start = line_start(at);
    let mut end = line_end(text, at);
    if is_empty(&bytes[start..end]) {
        return None;
    }
    while start > 0 {
        let before = line_start(start - 1);
        if is_empty(&bytes[before..start]) {
            break;
        }
        start = before;
    }
    while end < text.len() {
        let after = line_end(text, end);
        if is_empty(&bytes[end..after]) {
            break;
        }
        end = after;
    }
    Some(start..end)
}

/// The start of the line after the one of `at`.
pub fn line_end(text: &str, at: usize) -> usize {
    text.as_bytes()[at..].iter().position(|byte| *byte == b'\n').map_or(text.len(), |i| at + i + 1)
}

/// Where the verbatim environment around `at` ends, if there is one.
fn verbatim_end(text: &str, at: usize) -> Option<usize> {
    let last = |command: &str| {
        text[..at].rmatch_indices(command).find_map(|(pos, _)| {
            let name = verbatim_name(&text[pos + command.len()..])?;
            let line = &text[text[..pos].rfind('\n').map_or(0, |i| i + 1)..pos];
            (code(line).len() == line.len()).then_some((pos, name))
        })
    };
    let (begin, name) = last("\\begin{")?;
    if last("\\end{").is_some_and(|(end, _)| end > begin) {
        return None;
    }
    Some(after_verbatim(text, at, name))
}

fn after_verbatim(text: &str, from: usize, name: &str) -> usize {
    let close = format!("\\end{{{name}}}");
    text[from..].find(&close).map_or(text.len(), |i| from + i + close.len())
}

/// The verbatim environment that `rest`, the text after `{`, names.
fn verbatim_name(rest: &str) -> Option<&str> {
    let known = VERBATIM.iter().find(|name| rest.starts_with(**name))?.len();
    let name = &rest[..if rest[known..].starts_with('*') { known + 1 } else { known }];
    rest[name.len()..].starts_with('}').then_some(name)
}

/// The kind of the environment `name`, if it is math.
pub fn math_environment(name: &str) -> Option<Kind> {
    let plain = name.strip_suffix('*').unwrap_or(name);
    ENVIRONMENTS.iter().find(|(known, _)| *known == plain).map(|(_, kind)| *kind)
}

/// The offset after the command at `at`, and after its argument when that is not read as LaTeX.
pub fn after_command(text: &str, at: usize) -> usize {
    let rest = &text[at + 1..];
    let letters = rest.bytes().take_while(u8::is_ascii_alphabetic).count();
    if letters == 0 {
        return at + 1 + rest.chars().next().map_or(0, char::len_utf8);
    }
    let mut end = at + 1 + letters;
    match &rest[..letters] {
        "begin" => {
            if let Some(name) = text[end..].strip_prefix('{').and_then(verbatim_name) {
                return after_verbatim(text, end, name);
            }
        }
        "url" | "path" | "nolinkurl" | "href" => return group_end(text, end, false).unwrap_or(end),
        name @ ("verb" | "lstinline") => {
            if name == "verb" && text[end..].starts_with('*') {
                end += 1;
            } else if text[end..].starts_with('[') {
                end += text[end..].find(']').map_or(0, |i| i + 1);
            }
            if name == "lstinline" && text[end..].starts_with('{') {
                return group_end(text, end, false).unwrap_or(end);
            }
            let Some(mark) = text[end..].chars().next() else { return end };
            let inner = end + mark.len_utf8();
            let line = text[inner..].lines().next().unwrap_or_default();
            return line.find(mark).map_or(end, |i| inner + i + mark.len_utf8());
        }
        _ => {}
    }
    end
}

/// Where `close`, or something else that `ends` it, ends the math that starts at `range.start`.
fn closing(text: &str, range: Range<usize>, close: &str, ends: impl Fn(&str) -> bool) -> Option<usize> {
    let mut end = range.end.min(range.start + MOST_BYTES + close.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    // In braces it belongs to a formula inside this one, as in `$a \text{ if $b$}$`, unless a brace is missing.
    let find = |in_braces: bool| {
        let (mut pos, mut depth) = (range.start, 0_usize);
        while pos < end {
            let rest = &text[pos..end];
            if (depth == 0 || in_braces) && (rest.starts_with(close) || rest.starts_with('\\') && ends(rest)) {
                return Some(pos);
            }
            match text.as_bytes()[pos] {
                b'%' => pos = line_end(text, pos) - 1,
                b'\\' => pos += text[pos + 1..].chars().next().map_or(0, char::len_utf8),
                b'{' => depth += 1,
                b'}' => depth = depth.saturating_sub(1),
                _ => {}
            }
            pos += 1;
            while !text.is_char_boundary(pos) {
                pos += 1;
            }
        }
        None
    };
    find(false).or_else(|| find(true))
}

/// The offset after the `{…}` group that begins at `at`.
pub fn skip_group(text: &str, at: usize) -> Option<usize> {
    group_end(text, at, true)
}

fn group_end(text: &str, at: usize, comments: bool) -> Option<usize> {
    let bytes = text.as_bytes();
    if bytes.get(at) != Some(&b'{') {
        return None;
    }
    let (mut pos, mut depth) = (at, 0_usize);
    while let Some(byte) = bytes.get(pos) {
        match byte {
            b'\\' => pos += 1,
            b'%' if comments => pos = line_end(text, pos) - 1,
            b'{' => depth += 1,
            b'}' => depth -= 1,
            _ => {}
        }
        pos += 1;
        if depth == 0 {
            return Some(pos);
        }
    }
    None
}

/// The formula as Markdown that OpenIDEA draws, with the commands of its document.
pub fn card(formula: &Formula, commands: &Commands) -> Option<String> {
    let body = adapted(&formula.body);
    let drawn = match formula.kind {
        Kind::Inline => format!("\\textstyle {}", body.trim()),
        Kind::Display => body.trim().to_owned(),
        Kind::Environment("eqnarray") => format!("\\begin{{align*}}{}\\end{{align*}}", two_columns(&body)),
        Kind::Environment(name) => format!("\\begin{{{name}}}{body}\\end{{{name}}}"),
    };
    let needed = commands.needed(&drawn);
    let line = if needed.is_empty() { "" } else { "\n" };
    let tex = format!("{needed}{line}{drawn}");
    let ticks = tex.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(3.max(ticks + 1));
    (tex.len() <= MOST_CARD_BYTES).then(|| format!("{fence}math\n{tex}\n{fence}"))
}

/// The rows of an `eqnarray` for `align`, which has no column for the sign between the sides.
fn two_columns(body: &str) -> String {
    let mut result = String::with_capacity(body.len());
    let (mut pos, mut depth, mut columns) = (0, 0_usize, 0);
    while let Some(c) = body[pos..].chars().next() {
        let mut length = c.len_utf8();
        match c {
            '\\' => {
                let rest = &body[pos + 1..];
                length += rest.chars().next().map_or(0, char::len_utf8);
                if rest.starts_with("begin{") {
                    depth += 1;
                } else if rest.starts_with("end{") {
                    depth = depth.saturating_sub(1);
                } else if rest.starts_with('\\') && depth == 0 {
                    columns = 0;
                }
            }
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            '&' if depth == 0 => {
                columns += 1;
                if columns == 2 {
                    length = 0;
                    pos += 1;
                }
            }
            _ => {}
        }
        result.push_str(&body[pos..pos + length]);
        pos += length;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::target::Files;

    fn formula_at(text: &str, at: usize) -> Option<Formula> {
        super::formula_at(text, at, &Commands::default())
    }

    struct One<'a>(&'a str);

    impl Files for One<'_> {
        fn read(&self, path: &str) -> Option<String> {
            (path == "/p/a.tex").then(|| self.0.to_owned())
        }

        fn tex_files(&self, _: &str) -> Vec<String> {
            Vec::new()
        }
    }

    /// The card of the only formula in `text`, in a document that says `preamble`.
    fn card_of(preamble: &str, text: &str) -> String {
        let commands = crate::commands::read("/p/a.tex", &One(preamble));
        card(&super::formula_at(text, text.len() - 1, &commands).unwrap(), &commands).unwrap_or_default()
    }

    /// The body of the formula at `‸`, which is taken out of `marked`.
    fn body(marked: &str) -> Option<String> {
        let at = marked.find('‸').expect("a cursor");
        let text = marked.replacen('‸', "", 1);
        formula_at(&text, at).map(|formula| formula.body)
    }

    #[test]
    fn finds_every_form() {
        let mut forms = vec![
            ("$".to_owned(), "$".to_owned(), Kind::Inline),
            ("\\(".into(), "\\)".into(), Kind::Inline),
            ("\\begin{math}".into(), "\\end{math}".into(), Kind::Inline),
            ("$$".into(), "$$".into(), Kind::Display),
            ("\\[".into(), "\\]".into(), Kind::Display),
            ("\\begin{displaymath}".into(), "\\end{displaymath}".into(), Kind::Display),
        ];
        for (name, drawn) in [
            ("equation", "equation*"),
            ("align", "align*"),
            ("gather", "gather*"),
            ("multline", "gather*"),
            ("eqnarray", "eqnarray"),
            ("flalign", "align*"),
            ("alignat", "alignat*"),
        ] {
            for star in ["", "*"] {
                let kind = Kind::Environment(drawn);
                forms.push((format!("\\begin{{{name}{star}}}"), format!("\\end{{{name}{star}}}"), kind));
            }
        }
        for (open, close, kind) in forms {
            let text = format!("Say {open}a+b{close} now, {open}c{close}.");
            let start = 4;
            let end = start + open.len() + 3 + close.len();
            let wanted = Formula { range: start..end, body: "a+b".to_owned(), kind };
            for at in start..=end {
                assert_eq!(formula_at(&text, at).as_ref(), Some(&wanted), "{at} in {text}");
            }
            assert_eq!(formula_at(&text, start - 1), None, "{text}");
            assert_eq!(formula_at(&text, end + 1), None, "{text}");
            assert_eq!(formula_at(&text, text.len() - 1).unwrap().body, "c", "{text}");
        }
    }

    #[test]
    fn takes_the_whole_formula() {
        for (marked, wanted) in [
            (
                "\\begin{equation}\\begin{aligned}a&=‸b\\end{aligned}\\end{equation}",
                "\\begin{aligned}a&=b\\end{aligned}",
            ),
            ("$a \\text{if $‸x$} b$ and $c$", "a \\text{if $x$} b"),
            ("$a \\text{if $x$} ‸b$ and $c$", "a \\text{if $x$} b"),
            ("\\(a \\text{if \\(x\\)} ‸b\\) c", "a \\text{if \\(x\\)} b"),
            ("\\[a \\text{if $x$} ‸b\\] c", "a \\text{if $x$} b"),
            ("$$a \\mbox{if $x$} ‸b$$ c", "a \\mbox{if $x$} b"),
            ("\\begin{theorem}Let $x‸$ be\\end{theorem}", "x"),
            ("\\begin{align}\na &= b \\\\\nc &= ‸d\n\\end{align}", "\na &= b \\\\\nc &= d\n"),
        ] {
            assert_eq!(body(marked).as_deref(), Some(wanted), "{marked}");
        }
    }

    #[test]
    fn escapes_are_not_delimiters() {
        assert_eq!(body("It costs 5\\$ and ‸6\\$."), None);
        assert_eq!(body("5\\$ and $‸x$").as_deref(), Some("x"));
        assert_eq!(body("$a\\$‸b$").as_deref(), Some("a\\$b"));
        assert_eq!(body("one\\\\[2pt] ‸two \\]"), None);
        assert_eq!(body("one\\\\(two‸\\)"), None);
        assert_eq!(body("\\[a\\\\[2pt] ‸b\\]").as_deref(), Some("a\\\\[2pt] b"));
        assert_eq!(body("\\{ $‸x$ \\}").as_deref(), Some("x"));
        assert_eq!(body("$\\{‸x$").as_deref(), Some("\\{x"));
    }

    #[test]
    fn skips_what_is_not_math() {
        for none in [
            "% $‸x$",
            "a % $x$ and $‸y$\nb",
            "\\verb|$‸x$|",
            "\\verb*+$‸x$+",
            "\\lstinline{$‸x$}",
            "\\begin{verbatim}\n$‸x$\n\\end{verbatim}",
            "\\begin{lstlisting}[language=TeX]\na\n\n$‸x$\n\n\\end{lstlisting}",
            "\\begin{Verbatim}\n\n$‸x$",
            "\\begin{comment}\n\n$‸x$\n\\end{comment}",
        ] {
            assert_eq!(body(none), None, "{none}");
        }
        for found in [
            "a % one $\n$‸x$",
            "10\\% of $‸x$",
            "\\verb|$| and $‸x$",
            "\\verb*|$| and $‸x$",
            "\\lstinline|$| and $‸x$",
            "\\lstinline[language=C]{$} and $‸x$",
            "\\url{http://a/%20$b} and $‸x$",
            "\\href{http://a/%20$b}{here} and $‸x$",
            "\\begin{verbatim}\n$\n\\end{verbatim}\nand $‸x$",
            "\\begin{verbatim}\n\n$\n\\end{verbatim}\nand $‸x$",
            "\\begin{verbatim}\n$\n\\end{verbatim}\n\nand $‸x$",
            "% \\begin{verbatim}\n\nand $‸x$",
            "\\verbatiminput{a} $‸x$",
        ] {
            assert_eq!(body(found).as_deref(), Some("x"), "{found}");
        }
        assert_eq!(body("$a % $ no\n ‸b$").as_deref(), Some("a % $ no\n b"));
        assert_eq!(body("\\begin{align}a % \\end{align}\n ‸b\\end{align}").as_deref(), Some("a % \\end{align}\n b"));
    }

    #[test]
    fn an_unfinished_formula_has_no_card() {
        for none in ["$‸x", "$‸x\n\ny$", "\\[‸x\n\\end{a}", "\\begin{align}‸a", "\\(‸a", "$$‸a$", "$‸x\r\n \t\r\ny$"]
        {
            assert_eq!(body(none), None, "{none}");
        }
        assert_eq!(body("$x and\n\n$‸y$").as_deref(), Some("y"));
        assert_eq!(body("$x and\n  \n$‸y$").as_deref(), Some("y"));
        // A missing brace is shown as an error, not as a longer formula.
        assert_eq!(body("$\\frac{a‸$ and $b$").as_deref(), Some("\\frac{a"));
        assert_eq!(body("$\\frac{a$ and $‸b$").as_deref(), Some("b"));
        // The end of another environment is not this one's.
        assert_eq!(body("\\begin{align}‸a\\end{align*}"), None);
    }

    #[test]
    fn an_empty_formula_has_no_card() {
        for none in ["$‸ $", "\\[‸\\]", "\\begin{align}\n‸\\end{align}", "$$‸$$", "$‸ % x\n $"] {
            assert_eq!(body(none), None, "{none}");
        }
    }

    #[test]
    fn a_formula_over_8_kb_has_no_card() {
        assert!(body(&format!("$‸{}$", "x".repeat(8192))).is_some());
        assert!(body(&format!("$‸{}$", "x".repeat(8193))).is_none());
    }

    #[test]
    fn reads_windows_line_ends_and_other_letters() {
        assert_eq!(body("Vì vậy\r\n$ế +‸ 1$\r\nđúng").as_deref(), Some("ế + 1"));
        assert_eq!(body("a\r\n\r\n\\begin{align*}\r\nx‸\r\n\\end{align*}").as_deref(), Some("\r\nx\r\n"));
        // Not on the boundary of a character.
        assert!(formula_at("$ế$", 2).is_some());
    }

    #[test]
    fn cards_are_math_blocks() {
        let math = |tex: &str| format!("```math\n{tex}\n```");
        for (text, wanted) in [
            ("$ a+b $", "\\textstyle a+b"),
            ("\\(a\\)", "\\textstyle a"),
            ("$$a$$", "a"),
            ("\\[\na\r\n\\]", "a"),
            ("\\begin{equation}a\\end{equation}", "\\begin{equation*}a\\end{equation*}"),
            ("\\begin{multline*}a\\\\b\\end{multline*}", "\\begin{gather*}a\\\\b\\end{gather*}"),
            ("\\begin{alignat}{2}a&=b\\end{alignat}", "\\begin{alignat*}{2}a&=b\\end{alignat*}"),
            ("$$a % $x$\n+b$$", "a \n+b"),
            ("$$\\eqref{a_b}$$", "(\\text{a\\_b})"),
        ] {
            assert_eq!(card_of("", text), math(wanted), "{text}");
        }
        assert_eq!(card_of(r"\newcommand{\R}{\mathbb{R}}", "$$x\\in\\R$$"), math("\\def\\R{\\mathbb{R}}\nx\\in\\R"));
        assert_eq!(card_of("", "$$\\text{```` a}$$"), "`````math\n\\text{```` a}\n`````");
    }

    /// The card at `‸` in `marked`, in a document that says `preamble`, without its fence.
    fn at_cursor(preamble: &str, marked: &str) -> Option<String> {
        let commands = crate::commands::read("/p/a.tex", &One(preamble));
        let text = marked.replacen('‸', "", 1);
        let card = card(&super::formula_at(&text, marked.find('‸').unwrap(), &commands)?, &commands)?;
        Some(card.strip_prefix("```math\n")?.strip_suffix("\n```")?.to_owned())
    }

    #[test]
    fn pairs_of_commands_are_environments() {
        let drawn = Some(r"\begin{equation*} a=b \end{equation*}".to_owned());
        for preamble in [
            r"\newcommand{\be}{\begin{equation}}\newcommand{\ee}{\end{equation}}",
            r"\def\be{\begin{equation}}\def\ee{\end{equation}}",
            r"\let\be\equation \let\ee=\endequation",
            r"\newcommand\ee{\end{equation}}\newcommand\beq{\begin{equation}}\newcommand\be{\beq}",
        ] {
            for marked in
                [r"So \be a=‸b \ee and", r"So ‸\be a=b \ee and", r"So \be a=b \e‸e and", r"$x$ \be a=‸b \ee $y$"]
            {
                assert_eq!(at_cursor(preamble, marked), drawn, "{preamble} {marked}");
            }
            assert_eq!(at_cursor(preamble, r"So \be a=b \ee an‸d"), None, "{preamble}");
            // One of the two can be written out.
            assert_eq!(at_cursor(preamble, r"\be a=‸b \end{equation}"), drawn, "{preamble}");
            assert_eq!(at_cursor(preamble, r"\begin{equation} a=‸b \ee"), drawn, "{preamble}");
            assert_eq!(at_cursor(preamble, "\\be a=‸b\n\n\\ee"), None, "{preamble}");
        }
        let more = r"\newcommand{\bd}{\[}\newcommand{\ed}{\]}\def\bea{\begin{eqnarray}}\def\eea{\end{eqnarray}}
            \newcommand{\bal}{\begin{equation}\begin{aligned}}\newcommand{\eal}{\end{aligned}\end{equation}}
            \newcommand{\bel}[1]{\begin{equation}\label{#1}}\newcommand{\ee}{\end{equation}}";
        for (marked, wanted) in [
            (r"\bd a‸ \ed", r"a"),
            (r"\bea a&=&‸b \eea", r"\begin{align*} a&=b \end{align*}"),
            (r"\bal a&=‸b \eal", r"\begin{equation*}\begin{aligned} a&=b \end{aligned}\end{equation*}"),
            (r"\bel{eq:a_1} a‸ \ee", "\\def\\label#1{}\n\\begin{equation*}\\label{eq:a_1} a \\end{equation*}"),
        ] {
            assert_eq!(at_cursor(more, marked).as_deref(), Some(wanted), "{marked}");
        }
    }

    #[test]
    fn the_users_own_environments() {
        for (preamble, marked, wanted) in [
            (
                r"\newenvironment{eq}{\begin{equation}}{\end{equation}}",
                r"\begin{eq}a‸\end{eq}",
                r"\begin{equation*}a\end{equation*}",
            ),
            (
                r"\newenvironment{eq*}{\align}{\endalign}",
                r"\begin{eq*}a&=b‸\end{eq*}",
                r"\begin{align*}a&=b\end{align*}",
            ),
            (
                r"\renewenvironment{eq}[2][x]{\begin{equation}#1#2}{\end{equation}}",
                r"\begin{eq}{y}a‸\end{eq}",
                r"\begin{equation*}xya\end{equation*}",
            ),
        ] {
            assert_eq!(at_cursor(preamble, marked).as_deref(), Some(wanted), "{preamble}");
        }
        assert_eq!(at_cursor(r"\newenvironment{eq}{\begin{center}}{\end{center}}", r"\begin{eq}a‸\end{eq}"), None);
    }

    #[test]
    fn a_command_around_a_formula() {
        for (preamble, marked, wanted) in [
            (
                r"\newcommand{\eqn}[1]{\begin{equation}#1\end{equation}}",
                "\\eqn{a\n=‸b}",
                "\\begin{equation*}a\n=b\\end{equation*}",
            ),
            (r"\newcommand{\eqn}[2][l]{\[#2_{#1}\]}", r"\eqn{a‸}", "a_{l}"),
            (r"\newcommand{\eqn}[2][l]{\[#2_{#1}\]}", r"\eqn[m]{a‸}", "a_{m}"),
            (
                r"\def\be{\begin{gather}}\def\ee{\end{gather}}\newcommand{\g}[1]{\be#1\ee}",
                r"\g{a‸}",
                r"\begin{gather*}a\end{gather*}",
            ),
            (r"\newcommand{\eps}{$\varepsilon$}", r"an \ep‸s here", r"\textstyle \varepsilon"),
        ] {
            assert_eq!(at_cursor(preamble, marked).as_deref(), Some(wanted), "{preamble}");
        }
        // Inside a formula it is only a part, and with other text it is no formula.
        let eps = r"\newcommand{\eps}{$\varepsilon$}\newcommand{\co}{CO$_2$}\newcommand{\ah}{$\alpha$-helix}";
        assert_eq!(
            at_cursor(eps, r"$a \mbox{\eps} ‸b$").unwrap().lines().last().unwrap(),
            r"\textstyle a \mbox{\eps} b"
        );
        assert_eq!(at_cursor(eps, r"\c‸o"), None);
        assert_eq!(at_cursor(eps, r"\a‸h"), None);
    }

    #[test]
    fn definitions_are_no_formulas() {
        let preamble = "\\newcommand{\\be}{\\begin{equation}}\n\\newcommand{\\ee}{\\end{equation}}\n";
        for at in 0..preamble.len() {
            let marked = format!("{}‸{}", &preamble[..at], &preamble[at..]);
            assert_eq!(at_cursor(preamble, &marked), None, "{marked}");
        }
        assert_eq!(at_cursor("", r"\newcommand{\x}{y} $‸a$").as_deref(), Some(r"\textstyle a"));
    }

    #[test]
    fn shortcuts_that_never_end_are_left_alone() {
        let preamble = r"\def\a{\b\[}\def\b{\a}\def\c{\c}\def\d{\[\e\e\e\e}\def\e{\f\f\f\f}\def\f{\g\g\g\g}\def\g{\h\h\h\h}\def\h{\i\i\i\i}
            \def\i{\j\j\j\j}\def\j{\k\k\k\k}\def\k{\l\l\l\l}\def\l{\m\m\m\m}\def\m{\[\[\[\[}\newcommand{\be}[1]{\[#1}";
        for text in [r"\a x‸ \]", r"\c‸", r"\d ‸x \]", r"\be", r"\be‸{", r"\be{x‸}"] {
            let marked = if text.contains('‸') { text.to_owned() } else { format!("{text}‸") };
            at_cursor(preamble, &marked);
        }
        assert_eq!(at_cursor(preamble, r"\be{x‸}"), None);
    }

    #[test]
    fn eqnarray_becomes_align() {
        for (body, wanted) in [
            ("a &=& b", "a &= b"),
            ("a &=& b \\\\ &=& c \\& d", "a &= b \\\\ &= c \\& d"),
            ("a &=& \\begin{array}{cc}1&2&3\\\\4&5&6\\end{array}", "a &= \\begin{array}{cc}1&2&3\\\\4&5&6\\end{array}"),
            ("a &=& {b&c&d}", "a &= {b&c&d}"),
            ("a & b", "a & b"),
        ] {
            let text = format!("\\begin{{eqnarray}}{body}\\end{{eqnarray}}");
            assert_eq!(card_of("", &text), format!("```math\n\\begin{{align*}}{wanted}\\end{{align*}}\n```"));
        }
    }

    #[test]
    fn a_card_over_60_kb_is_none() {
        let preamble = format!(r"\newcommand{{\x}}{{{}}}", "y".repeat(60 << 10));
        assert_eq!(card_of(&preamble, r"$\x$"), "");
    }

    #[test]
    fn skips_groups() {
        for (text, end) in [("{a}b", Some(3)), ("{a{b}\\}}c", Some(8)), ("{a%}\n}", Some(6)), ("{a", None), ("a", None)]
        {
            assert_eq!(skip_group(text, 0), end, "{text}");
        }
        assert_eq!(skip_group("a", 5), None);
    }

    #[test]
    fn every_place_in_every_prefix_is_safe() {
        let sample = "é $a$ \\verb|x| \\url{b%} % c\n\n\\begin{align*}[t] \\text{$ế$}\\\\[2pt]\\end{align*}\r\n\\[x\\] \
                      \\begin{verbatim}$\n\n\\end{verbatim} \\(y\\) \\lstinline[a]{b} $$z$$ \\";
        let own = r"\be[é]{ế}a\ee \begin{eq}[é]{b}\end{eq} \eqn{ế} \newcommand{\x}[1]{é} \be x \end{equation}";
        let preamble = r"\newcommand{\be}[2][ế]{\begin{equation}#1#2}\def\ee{\end{equation}}
            \newenvironment{eq}[2][é]{\[#2}{\]}\newcommand{\eqn}[1]{$#1$}";
        let commands = crate::commands::read("/p/a.tex", &One(preamble));
        for text in [sample, own] {
            for (end, _) in text.char_indices().chain([(text.len(), ' ')]) {
                for at in 0..=end + 1 {
                    super::formula_at(&text[..end], at, &commands);
                }
            }
        }
    }

    #[test]
    fn a_megabyte_is_fast() {
        for between in ["\n\n", "\n"] {
            let line = format!("Some words about $a_1+b$ and \\emph{{more}} of them.{between}");
            let text = line.repeat((1 << 20) / line.len());
            let at = text.rfind("a_1").unwrap();
            let start = std::time::Instant::now();
            assert!(formula_at(&text, at).is_some());
            let took = start.elapsed().as_secs_f64() * 1000.0;
            println!("{took:.2} ms");
            assert!(took < if cfg!(debug_assertions) { 200.0 } else { 10.0 }, "{took} ms");
        }
    }
}
