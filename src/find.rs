//! Finds a printed word in the source, near the line that SyncTeX tells: it knows no columns.

use crate::words::is_ideograph;
use openidea_plugin::{Position, Range};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

/// A word that was clicked, and the printed text around it. `\n` ends a printed line, `SEAM` is where PDF.js starts a new
/// piece of text without a space.
#[derive(Clone, Copy, Debug)]
pub struct Click<'a> {
    pub text: &'a str,
    /// What the browser selected in `text`, in UTF-16 units.
    pub from: usize,
    pub to: usize,
}

const SEAM: char = '\u{200b}';
/// How many lines before and after the told one are searched: the source may have changed since the last compile.
const LINES: usize = 40;
/// How many printed words on each side tell equal words apart, and among how many of the source they are looked for.
/// A source has more, such as the names of colours or files.
const NEIGHBOURS: usize = 8;
const REACH: usize = 16;

/// Letters and digits without accents and capitals, so that `\'E`, `É` and `´E` are the same.
#[derive(Default, Debug)]
struct Word {
    text: String,
    start: usize,
    end: usize,
}

/// Where the clicked word is in `source`; `line` (1-based) is where it should be.
pub fn find(source: &str, line: u32, click: &Click) -> Option<Range> {
    let told = (line as usize).checked_sub(1)?;
    let mut starts = vec![0];
    starts.extend(source.match_indices('\n').map(|(at, _)| at + 1));
    if told >= starts.len() {
        return None;
    }
    let from = starts[told.saturating_sub(LINES)];
    let to = starts.get(told + LINES + 1).map_or(source.len(), |next| next - 1);
    let words = source_words(&source[from..to]);
    let line_of = |word: &Word| starts.partition_point(|start| *start <= from + word.start) - 1;

    // A hyphen that ends a printed line is mostly TeX's, but can be the word's own.
    let (first, last) = [true, false].into_iter().find_map(|joined| {
        let printed = printed_words(click.text, joined);
        let first = printed.iter().position(|word| word.end > click.from && word.start < click.to)?;
        let count = printed[first..].iter().take_while(|word| word.start < click.to).count();
        let (before, rest) = printed.split_at(first);
        let (clicked, after) = rest.split_at(count);
        let before: Vec<&Word> = before.iter().rev().take(NEIGHBOURS).collect();
        let after: Vec<&Word> = after.iter().take(NEIGHBOURS).collect();
        let mut best: Option<((usize, std::cmp::Reverse<usize>), usize)> = None;
        for (at, found) in words.windows(count).enumerate() {
            if !found.iter().zip(clicked).all(|(a, b)| a.text == b.text) {
                continue;
            }
            let alike = in_order(&before, words[..at].iter().rev()) + in_order(&after, words[at + count..].iter());
            let away = line_of(&found[0]).abs_diff(told);
            // Common words are everywhere: on another line the neighbours have to agree.
            let all = before.len() + after.len();
            if away > 0 && (alike == 0 || alike * 2 < all) {
                continue;
            }
            // The told line is seldom wrong by more than one; a better place far away has to be much better.
            let rank = (alike * 4 + if away <= 1 { all } else { 0 }, std::cmp::Reverse(away));
            if best.is_none_or(|(other, _)| rank > other) {
                best = Some((rank, at));
            }
        }
        best.map(|(_, at)| (at, at + count - 1))
    })?;

    let (start, end) = with_braces(source, from + words[first].start, from + words[last].end);
    let position = |at: usize| {
        let line = starts.partition_point(|start| *start <= at) - 1;
        Position::new(line as u32, source[starts[line]..at].encode_utf16().count() as u32)
    };
    Some(Range::new(position(start), position(end)))
}

/// How many of `printed` are among the first of `source`, in the same order.
fn in_order<'a>(printed: &[&Word], source: impl Iterator<Item = &'a Word>) -> usize {
    let mut most = [0; NEIGHBOURS + 1];
    for word in source.take(REACH) {
        let mut diagonal = 0;
        for (at, other) in printed.iter().enumerate() {
            let above = most[at + 1];
            most[at + 1] = if word.text == other.text { diagonal + 1 } else { above.max(most[at]) };
            diagonal = above;
        }
    }
    most[printed.len()]
}

/// Takes in the brace that an accent's group or a part in another font leaves outside: `caf\'{e` or `un}able`.
fn with_braces(source: &str, start: usize, end: usize) -> (usize, usize) {
    let (mut open, mut unopened) = (0, 0);
    for c in source[start..end].chars() {
        match c {
            '{' => open += 1,
            '}' if open > 0 => open -= 1,
            '}' => unopened += 1,
            _ => {}
        }
    }
    let after = source[end..].chars().take(open).take_while(|c| *c == '}').count();
    let before = source[..start].chars().rev().take(unopened).take_while(|c| *c == '{').count();
    (start - before, end + after)
}

#[derive(Default)]
struct Words {
    done: Vec<Word>,
    open: Word,
    /// Where an accent before the word's first letter begins.
    accent: Option<usize>,
}

impl Words {
    fn is_open(&self) -> bool {
        !self.open.text.is_empty()
    }

    /// Adds what is written from `start` to `end`.
    fn add(&mut self, text: &str, start: usize, end: usize) {
        if !self.is_open() {
            self.open.start = self.accent.unwrap_or(start);
        }
        self.accent = None;
        self.open.text += text;
        self.open.end = end;
    }

    fn close(&mut self) {
        self.accent = None;
        if self.is_open() {
            self.done.push(std::mem::take(&mut self.open));
        }
    }

    /// Adds a character that has the same meaning in print and in the source, or ends the word there.
    fn take(&mut self, c: char, start: usize, end: usize, next: Option<char>) {
        if is_combining_mark(c) {
            if self.is_open() {
                self.open.end = end;
            }
            return;
        }
        if matches!(c, '\'' | '’') && self.is_open() && next.is_some_and(char::is_alphanumeric) || c == '\u{ad}' {
            return;
        }
        let plain = plain(c);
        if plain.is_empty() || is_ideograph(c) {
            self.close();
        }
        if !plain.is_empty() {
            self.add(&plain, start, end);
        }
        if is_ideograph(c) {
            self.close();
        }
    }
}

/// The letters and digits that `c` stands for, small and without accents.
fn plain(c: char) -> String {
    if c.is_ascii() {
        return if c.is_ascii_alphanumeric() { c.to_ascii_lowercase().into() } else { String::new() };
    }
    let mut text = String::new();
    for c in c.nfkd().flat_map(char::to_lowercase).filter(|c| c.is_alphanumeric() && !is_combining_mark(*c)) {
        match c {
            'ß' => text += "ss",
            'æ' => text += "ae",
            'œ' => text += "oe",
            'ø' => text.push('o'),
            'ł' => text.push('l'),
            'đ' => text.push('d'),
            'ı' => text.push('i'),
            'ȷ' => text.push('j'),
            c => text.push(c),
        }
    }
    text
}

/// The words of printed text, in UTF-16 units. `joined` puts those together that a hyphen divides at the end of a line.
fn printed_words(text: &str, joined: bool) -> Vec<Word> {
    let mut words = Words::default();
    let mut chars = text.chars().peekable();
    let (mut at, mut last) = (0, ' ');
    while let Some(c) = chars.next() {
        let (start, next) = (at, chars.peek().copied());
        at += c.len_utf16();
        let is_letter = |c: Option<char>| c.is_some_and(char::is_alphabetic);
        match c {
            '-' | '‐' if joined && next == Some('\n') && words.is_open() => {
                chars.next();
                at += 1;
            }
            // The usual fonts of pdfLaTeX print an accent as a letter of its own.
            '´' | '¨' | 'ˆ' | '˜' | '¯' | '˘' | '˙' | '¸' | '˝' | '˚' | 'ˇ' | '˛' => {}
            '`' if is_letter(next) => {}
            // The number of a footnote is no part of the word.
            SEAM if is_letter(Some(last)) == is_letter(next) || !last.is_alphanumeric() => {}
            SEAM => words.close(),
            _ => words.take(c, start, at, next),
        }
        last = c;
    }
    words.close();
    words.done
}

/// Commands whose argument is not printed.
const UNPRINTED: [&str; 24] = [
    "label",
    "ref",
    "eqref",
    "pageref",
    "autoref",
    "cref",
    "Cref",
    "nameref",
    "cite",
    "citep",
    "citet",
    "autocite",
    "parencite",
    "textcite",
    "footcite",
    "index",
    "begin",
    "end",
    "input",
    "include",
    "includegraphics",
    "href",
    "vspace",
    "hspace",
];

/// The words of LaTeX source, in bytes. Commands and comments are not among them.
fn source_words(tex: &str) -> Vec<Word> {
    let mut words = Words::default();
    let mut at = 0;
    let peek = |at: usize| tex[at..].chars().next();
    let mut last = ' ';
    while let Some(c) = peek(at) {
        let start = at;
        at += c.len_utf8();
        match c {
            '\\' => {
                let name = tex[at..].bytes().take_while(u8::is_ascii_alphabetic).count();
                let name = &tex[at..at + name];
                at += name.len();
                if name.is_empty() {
                    let Some(symbol) = peek(at) else { break };
                    at += symbol.len_utf8();
                    match symbol {
                        '\'' | '`' | '"' | '^' | '~' | '=' | '.' => accent(&mut words, start),
                        '-' | '/' => {}
                        _ => words.close(),
                    }
                } else if let "c" | "v" | "u" | "H" | "k" | "r" | "d" | "b" | "t" = name {
                    accent(&mut words, start);
                    at += spaces(&tex[at..]);
                } else if let Some(letter) = letter(name) {
                    words.add(letter, start, at);
                    at += if tex[at..].starts_with("{}") { 2 } else { spaces(&tex[at..]) };
                } else {
                    words.close();
                    if UNPRINTED.contains(&name) {
                        let (options, end) = argument(tex, at);
                        // What is in brackets can be printed, as the page of a citation.
                        words.done.extend(source_words(&tex[options.clone()]).into_iter().map(|word| Word {
                            start: word.start + options.start,
                            end: word.end + options.start,
                            ..word
                        }));
                        at = end;
                    }
                }
            }
            '%' => {
                words.close();
                at += tex[at..].find('\n').unwrap_or(tex.len() - at);
            }
            '{' if last == '}' => words.close(),
            '{' | '}' => {}
            _ => words.take(c, start, at, peek(at)),
        }
        last = c;
    }
    words.close();
    words.done
}

fn accent(words: &mut Words, start: usize) {
    if !words.is_open() {
        words.accent.get_or_insert(start);
    }
}

/// The letter that a command prints.
fn letter(name: &str) -> Option<&'static str> {
    Some(match name {
        "i" => "i",
        "j" => "j",
        "l" | "L" => "l",
        "o" | "O" => "o",
        "ss" | "SS" => "ss",
        "ae" | "AE" => "ae",
        "oe" | "OE" => "oe",
        "aa" | "AA" => "a",
        "dj" | "DJ" => "d",
        _ => return None,
    })
}

fn spaces(text: &str) -> usize {
    text.bytes().take_while(|c| *c == b' ').count()
}

/// The brackets after a command and the end of the argument that follows them.
fn argument(tex: &str, from: usize) -> (std::ops::Range<usize>, usize) {
    /// No argument that is not printed is as long; an unfinished one ends here.
    const MOST: usize = 2000;
    let mut at = from + usize::from(tex[from..].starts_with('*'));
    let options = at;
    loop {
        at += spaces(&tex[at..]);
        if !tex[at..].starts_with('[') {
            break;
        }
        let Some(end) = tex.as_bytes()[at..].iter().take(MOST).position(|c| *c == b']') else {
            return (from..from, from);
        };
        at += end + 1;
    }
    let options = options..at;
    let mut depth = 0;
    for (length, c) in tex.bytes().skip(at).take(MOST).enumerate() {
        match c {
            b'{' => depth += 1,
            b'}' => depth -= 1,
            _ => {}
        }
        if depth <= 0 {
            // Without a brace there is no argument.
            return (options, if c == b'}' && length > 0 { at + length + 1 } else { at });
        }
    }
    (options, at)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The source with `[` and `]` around what is selected after a click on the word marked so in `printed`.
    fn found(source: &str, line: u32, printed: &str) -> String {
        let from = printed.find('⟦').unwrap();
        let to = printed.find('⟧').unwrap() - '⟦'.len_utf8();
        let text = printed.replace(['⟦', '⟧'], "");
        let units = |at: usize| text[..at].encode_utf16().count();
        let Some(range) = find(source, line, &Click { text: &text, from: units(from), to: units(to) }) else {
            return "nothing".into();
        };
        let at = |place| openidea_plugin::text::offset(source, place).unwrap();
        let (start, end) = (at(range.start), at(range.end));
        format!("{}⟦{}⟧{}", &source[..start], &source[start..end], &source[end..])
    }

    /// Checks one line of source against what is printed; both mark the word.
    #[track_caller]
    fn check(expected: &str, printed: &str) {
        assert_eq!(found(&expected.replace(['⟦', '⟧'], ""), 1, printed), expected);
    }

    #[test]
    fn a_word_is_selected() {
        check("One ⟦two⟧ three.", "One ⟦two⟧ three.");
        check("⟦One⟧ two", "⟦One⟧ two");
        check("one ⟦two⟧", "one ⟦two⟧");
    }

    #[test]
    fn its_neighbours_tell_equal_words_apart() {
        check("the cat and ⟦the⟧ dog and the bird", "the cat and ⟦the⟧ dog and the bird");
        check("the cat and the dog and ⟦the⟧ bird", "the cat and the dog and ⟦the⟧ bird");
        // Printed lines end elsewhere, and only a part of the page is sent.
        check("the cat and the dog and ⟦the⟧ bird", "dog\nand ⟦the⟧\nbird");
    }

    #[test]
    fn the_right_line_is_found_when_the_told_one_is_not_exact() {
        let source = "First of all.\nThe cat sat here.\n\nA new line\nand the cat slept there.";
        let expected = "First of all.\nThe cat sat here.\n\nA new line\nand the ⟦cat⟧ slept there.";
        for line in 1..=5 {
            assert_eq!(found(source, line, "A new line and the ⟦cat⟧ slept there."), expected, "{line}");
        }
    }

    #[test]
    fn a_line_that_moved_after_the_last_compile_is_found() {
        let source = format!("{}Some words that were moved down.", "New text here.\n".repeat(20));
        let expected = format!("{}Some words that were ⟦moved⟧ down.", "New text here.\n".repeat(20));
        assert_eq!(found(&source, 1, "Some words that were ⟦moved⟧ down."), expected);
    }

    #[test]
    fn the_nearest_of_equal_places_is_taken() {
        let source = "Same words.\n\nSame words.\n\nSame words.";
        assert_eq!(found(source, 3, "Same ⟦words⟧."), "Same words.\n\nSame ⟦words⟧.\n\nSame words.");
        assert_eq!(found(source, 5, "Same ⟦words⟧."), "Same words.\n\nSame words.\n\nSame ⟦words⟧.");
    }

    #[test]
    fn a_slightly_better_place_far_away_does_not_win() {
        let filler = "Nothing here.\n".repeat(20);
        // The author changed two words since the last compile.
        let source = format!("we now show that the old method works\n{filler}so we show that the new method works");
        let expected = source.replacen("that the", "that ⟦the⟧", 1);
        assert_eq!(found(&source, 1, "we show that ⟦the⟧ new method works"), expected);
    }

    #[test]
    fn a_word_that_is_not_in_the_source_is_not_guessed() {
        assert_eq!(found("As shown \\cite{knuth}.", 1, "As shown [⟦1⟧]."), "nothing");
        // It is only on another line, among other words.
        let source = "\\mymacro\n\nPrinted elsewhere, with other neighbours.";
        assert_eq!(found(source, 1, "What the macro ⟦printed⟧ is not here"), "nothing");
        assert_eq!(found("", 1, "⟦a⟧"), "nothing");
        assert_eq!(found("One line", 9, "⟦One⟧ line"), "nothing");
    }

    #[test]
    fn commands_are_not_text() {
        check("An \\emph{⟦emph⟧} here", "An ⟦emph⟧ here");
        check("\\section{⟦Results⟧}\\label{sec:results}", "3 ⟦Results⟧\nWe saw");
        check("\\label{sec:results}\\section{⟦Results⟧}", "3 ⟦Results⟧\nWe saw");
        check("\\begin{proof} The ⟦proof⟧", "Proof. The ⟦proof⟧");
        check("\\cite[see][p. 3]{cat} \\index{cat}⟦cat⟧", "[see 1, p. 3] ⟦cat⟧");
        check("\\href{http://cat.org}{our ⟦cat⟧}", "our ⟦cat⟧");
        check("a % the cat\n⟦cat⟧", "a ⟦cat⟧");
        check("5\\% ⟦cat⟧", "5% ⟦cat⟧");
        check("x\\\\⟦cat⟧", "x\n⟦cat⟧");
    }

    #[test]
    fn accents_are_found_however_they_are_written() {
        for printed in ["my ⟦résumé⟧ is", "my ⟦re\u{301}sume\u{301}⟧ is", "my r´e⟦sum⟧´e is", "my ⟦r⟧´esum´e is"]
        {
            check("my ⟦résumé⟧ is", printed);
            check("my ⟦re\u{301}sume\u{301}⟧ is", printed);
            check(r"my ⟦r\'esum\'e⟧ is", printed);
            check(r"my ⟦r\'{e}sum\'{e}⟧ is", printed);
            check(r"my ⟦r{\'e}sum{\'e}⟧ is", printed);
        }
        check(r"⟦\'Etude⟧ one", "⟦Étude⟧ one");
        check(r"⟦{\'E}tude⟧ one", "⟦Étude⟧ one");
        check(r#"⟦na\"{\i}ve⟧ one"#, "na¨ı⟦ve⟧ one");
        check(r"⟦Gau\ss⟧{} one", "⟦Gauß⟧ one");
        check(r"⟦Stra\ss{}e⟧ one", "⟦Straße⟧ one");
        check(r"⟦\O rsted⟧ one", "⟦Ørsted⟧ one");
        check(r"⟦Erd\H{o}s⟧", "⟦Erdős⟧");
        check("Trong ⟦luận⟧ văn", "Trong ⟦luận⟧ văn");
        check(r"⟦\v Skoda⟧", "⟦Škoda⟧");
    }

    #[test]
    fn letters_that_are_printed_as_one_or_in_capitals_are_found() {
        check("an ⟦efficient⟧ one", "an ⟦eﬃcient⟧ one");
        check("\\section{⟦Results⟧ here}", "⟦RESULTS⟧ HERE");
        check("$⟦x⟧ + y$", "⟦𝑥⟧ + 𝑦");
    }

    #[test]
    fn a_word_broken_at_the_end_of_a_line_is_whole() {
        check("a long ⟦example⟧ here", "a long ⟦exam⟧-\nple here");
        check("a long ⟦example⟧ here", "a long exam-\n⟦ple⟧ here");
        check("a re\\-mark\\-able ⟦ex\\-am\\-ple⟧ here", "a remarkable exam-\n⟦ple⟧ here");
        // Its hyphen can be its own.
        check("a well-⟦known⟧ one", "a well-\n⟦known⟧ one");
        check("a ⟦well⟧-known one", "a ⟦well⟧-\nknown one");
        check("a well-⟦known⟧ one", "a well-⟦known⟧ one");
    }

    #[test]
    fn a_word_of_several_pieces_is_whole() {
        check("⟦{un}believable⟧ one", "⟦un⟧\u{200b}believable one");
        // A footnote's number follows without a space.
        check("the ⟦word⟧\\footnote{A note} is", "the ⟦word⟧\u{200b}1 is");
        check("I ⟦don't⟧ know", "I ⟦don’t⟧ know");
        check("I ⟦don't⟧ know", "I don’⟦t⟧ know");
        check("``⟦quoted⟧'' text", "“⟦quoted⟧” text");
        check("it is ⟦3.14⟧ here", "it is ⟦3.14⟧ here");
    }

    #[test]
    fn chinese_selects_what_the_browser_did() {
        check("我们⟦喜欢⟧写文章", "我们⟦喜欢⟧写文章");
        check("我们\n⟦喜欢⟧写文章", "我们⟦喜欢⟧写文章");
    }

    #[test]
    fn a_strange_click_does_no_harm() {
        let click = |text, from, to| find("One two", 1, &Click { text, from, to });
        assert_eq!(click("One two", 90, 95), None);
        assert_eq!(click("One two", 5, 2), None);
        assert_eq!(click("One ... two", 4, 7), None);
        assert_eq!(click("", 0, 0), None);
        // In the middle of a pair.
        assert_eq!(click("𝑥𝑦", 1, 2), None);
        for source in ["\\", "\\cite{", "\\cite[", "\\'", "{", "}", "%", "\\v", "a\\", "\\begin", "{{{a", "a}}}"] {
            find(source, 1, &Click { text: "a", from: 0, to: 1 });
        }
    }

    // OpenIDEA stops a call after a while; some sources have a whole book in a line.
    #[test]
    fn very_long_lines_are_searched_in_time() {
        let source = "the cat and the dog and the bird ".repeat(30_000) + "or the fish";
        let start = std::time::Instant::now();
        assert!(found(&source, 1, "bird or ⟦the⟧ fish").ends_with("bird or ⟦the⟧ fish"));
        assert!(start.elapsed().as_millis() < 1000, "{:?}", start.elapsed());
    }
}
