//! Reads `.bib` files: entries with their keys and fields, and what the editor draws from them. Works on unfinished
//! files too, as it runs while the user types. All places are byte offsets.

use openidea_plugin::syntax::{Fold, FoldKind, Highlight, Symbol, SymbolKind, Token};
use std::ops::Range;

pub struct Field {
    pub name: Range<usize>,
    /// With its braces or quotes; empty when there is none yet.
    pub value: Range<usize>,
}

pub struct Entry {
    /// `article` in `@article{`.
    pub kind: Range<usize>,
    pub key: Option<Range<usize>>,
    pub fields: Vec<Field>,
    pub range: Range<usize>,
    /// Whether its last brace is there.
    pub closed: bool,
}

pub fn entries(text: &str) -> Vec<Entry> {
    parse(text).0
}

pub fn highlights(text: &str) -> Vec<Token> {
    parse(text).1
}

pub fn folding(text: &str) -> Vec<Fold> {
    let (mut line, mut counted) = (0, 0);
    let mut line_of = |at: usize| {
        line += text.as_bytes()[counted..at].iter().filter(|byte| **byte == b'\n').count() as u32;
        counted = at;
        line
    };
    let lines = entries(text).into_iter().map(|entry| (line_of(entry.range.start), line_of(entry.range.end)));
    lines
        .filter(|(start, end)| start < end)
        .map(|(start_line, end_line)| Fold { start_line, end_line, kind: FoldKind::Region })
        .collect()
}

/// The keys with their titles, and the names of `@string`s.
pub fn outline(text: &str) -> Vec<Symbol> {
    const LONGEST: usize = 80;
    let symbol = |entry: Entry| {
        let is_string = text[entry.kind.clone()].eq_ignore_ascii_case("string");
        let name_range = if is_string { entry.fields.first()?.name.clone() } else { entry.key? };
        let title = entry.fields.iter().find(|field| text[field.name.clone()].eq_ignore_ascii_case("title"));
        let title = title.map(|field| text[field.value.clone()].trim_matches('"').replace(['{', '}'], ""));
        let title = title.map(|title| title.split_whitespace().collect::<Vec<_>>().join(" "));
        Some(Symbol {
            name: text[name_range.clone()].to_owned(),
            detail: title.filter(|title| !title.is_empty()).map(|title| title.chars().take(LONGEST).collect()),
            kind: if is_string { SymbolKind::Constant } else { SymbolKind::Key },
            range: entry.range,
            name_range,
            parent: None,
        })
    };
    entries(text).into_iter().filter_map(symbol).collect()
}

/// Where an entry begins: `@word{` or `@word(`.
struct Start {
    at: usize,
    kind: Range<usize>,
    /// After the opening brace.
    body: usize,
    /// Only spaces are before it on its line. Such an entry ends an unfinished one above it.
    first_on_line: bool,
}

fn starts(text: &str) -> Vec<Start> {
    let bytes = text.as_bytes();
    let start = |(at, _): (usize, &str)| {
        let end_of_kind = skip(bytes, at + 1, |byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_');
        let open = skip(bytes, end_of_kind, |byte| byte.is_ascii_whitespace());
        let is_start = end_of_kind > at + 1 && matches!(bytes.get(open), Some(b'{' | b'('));
        let before = bytes[..at].iter().rev().find(|byte| !matches!(byte, b' ' | b'\t'));
        let first_on_line = matches!(before, None | Some(b'\n'));
        is_start.then_some(Start { at, kind: at + 1..end_of_kind, body: open + 1, first_on_line })
    };
    text.match_indices('@').filter_map(start).collect()
}

/// The first place from `at` where `wanted` ends.
fn skip(bytes: &[u8], at: usize, wanted: impl Fn(u8) -> bool) -> usize {
    bytes[at..].iter().position(|byte| !wanted(*byte)).map_or(bytes.len(), |length| at + length)
}

fn parse(text: &str) -> (Vec<Entry>, Vec<Token>) {
    let starts = starts(text);
    // The end of the text for each start: where the next one on its own line begins.
    let mut limits = vec![text.len(); starts.len()];
    for index in (1..starts.len()).rev() {
        limits[index - 1] = if starts[index].first_on_line { starts[index].at } else { limits[index] };
    }
    let mut parser = Parser { text, bytes: text.as_bytes(), at: 0, limit: 0, tokens: Vec::new() };
    let mut entries: Vec<Entry> = Vec::new();
    let mut may_hold_entries = true;
    for (start, limit) in starts.into_iter().zip(limits) {
        let outside = entries.last().map_or(0, |entry| entry.range.end);
        if start.at < outside {
            continue;
        }
        parser.comment(outside..start.at);
        parser.at = start.body;
        parser.limit = limit;
        let entry = if text[start.kind.clone()].eq_ignore_ascii_case("comment") {
            let open = start.body - 1;
            // It can hold whole entries that were commented out. A comment that never ends is looked for only once.
            let whole = if may_hold_entries { parser.group(open, text.len()) } else { None };
            may_hold_entries &= whole.is_some();
            let end = whole.or_else(|| parser.group(open, limit));
            let range = start.at..end.unwrap_or_else(|| parser.trimmed(limit));
            parser.token(range.clone(), Highlight::Comment);
            Entry { kind: start.kind, key: None, fields: Vec::new(), range, closed: end.is_some() }
        } else {
            parser.token(start.at..start.kind.end, Highlight::Keyword);
            parser.entry(start)
        };
        entries.push(entry);
    }
    parser.comment(entries.last().map_or(0, |entry| entry.range.end)..text.len());
    (entries, parser.tokens)
}

struct Parser<'a> {
    text: &'a str,
    bytes: &'a [u8],
    at: usize,
    /// Where the entry ends at the latest.
    limit: usize,
    tokens: Vec<Token>,
}

impl Parser<'_> {
    fn entry(&mut self, start: Start) -> Entry {
        let close = if self.bytes[start.body - 1] == b'(' { b')' } else { b'}' };
        let kind = self.text[start.kind.clone()].to_ascii_lowercase();
        let mut key = None;
        if kind == "preamble" {
            self.value();
        } else if kind != "string" {
            key = self.key(close);
        }
        let mut fields = Vec::new();
        let closed = loop {
            self.skip_while(|byte| byte.is_ascii_whitespace() || byte == b',');
            match self.peek() {
                None => break false,
                Some(byte) if byte == close => {
                    self.at += 1;
                    break true;
                }
                // Nothing belongs here; its closing brace must not end the entry.
                Some(b'{') => self.at = self.group(self.at, self.limit).unwrap_or(self.limit),
                Some(_) => {
                    let name = self.word();
                    if name.is_empty() {
                        self.at += self.text[self.at..].chars().next().map_or(1, char::len_utf8);
                        continue;
                    }
                    let colour = if kind == "string" { Highlight::Constant } else { Highlight::Property };
                    self.token(name.clone(), colour);
                    self.spaces();
                    let value = if self.peek() == Some(b'=') {
                        self.at += 1;
                        self.value()
                    } else {
                        name.end..name.end
                    };
                    fields.push(Field { name, value });
                }
            }
        };
        let end = if closed { self.at } else { self.trimmed(self.limit) };
        Entry { kind: start.kind, key, fields, range: start.at..end, closed }
    }

    /// The key, unless the first word is already a field.
    fn key(&mut self, close: u8) -> Option<Range<usize>> {
        self.spaces();
        let start = self.at;
        let ends = |byte: u8| byte == b',' || byte == b'=' || byte == close || byte.is_ascii_whitespace();
        let end = skip(self.bytes, start, |byte| !ends(byte)).min(self.limit);
        self.at = end;
        self.spaces();
        if start == end || self.peek() == Some(b'=') {
            self.at = start;
            return None;
        }
        self.token(start..end, Highlight::Label);
        Some(start..end)
    }

    /// Strings, numbers and names joined with `#`.
    fn value(&mut self) -> Range<usize> {
        self.spaces();
        let start = self.at;
        let mut end = start;
        loop {
            self.spaces();
            let part = self.at;
            match self.peek() {
                Some(b'{') => {
                    self.at = self.group(part, self.limit).unwrap_or_else(|| self.trimmed(self.limit));
                    self.token(part..self.at, Highlight::String);
                }
                Some(b'"') => {
                    self.at = self.quoted(part).unwrap_or_else(|| self.trimmed(self.limit));
                    self.token(part..self.at, Highlight::String);
                }
                _ => {
                    let word = self.word();
                    let is_number = self.text[word.clone()].bytes().all(|byte| byte.is_ascii_digit());
                    self.token(word, if is_number { Highlight::Number } else { Highlight::Constant });
                }
            }
            if self.at > part {
                end = self.at;
            }
            self.spaces();
            if self.peek() != Some(b'#') {
                return start..end;
            }
            self.token(self.at..self.at + 1, Highlight::Operator);
            self.at += 1;
            end = self.at;
        }
    }

    fn word(&mut self) -> Range<usize> {
        let start = self.at;
        let ends = |byte: u8| byte.is_ascii_whitespace() || b"=,{}()\"#%@'".contains(&byte);
        self.at = skip(self.bytes, start, |byte| !ends(byte)).min(self.limit);
        start..self.at
    }

    fn spaces(&mut self) {
        self.skip_while(|byte| byte.is_ascii_whitespace());
    }

    fn skip_while(&mut self, wanted: impl Fn(u8) -> bool) {
        self.at = skip(self.bytes, self.at, wanted).min(self.limit);
    }

    fn peek(&self) -> Option<u8> {
        self.bytes[..self.limit].get(self.at).copied()
    }

    /// The place after the group that opens at `open`. BibTeX counts braces after a backslash too.
    fn group(&self, open: usize, limit: usize) -> Option<usize> {
        let (opening, closing) = if self.bytes[open] == b'(' { (b'(', b')') } else { (b'{', b'}') };
        let mut depth = 0;
        for (at, byte) in self.bytes[..limit].iter().enumerate().skip(open) {
            if *byte == opening {
                depth += 1;
            } else if *byte == closing {
                depth -= 1;
                if depth == 0 {
                    return Some(at + 1);
                }
            }
        }
        None
    }

    /// The place after the quoted text that opens at `open`. A quote in braces does not end it.
    fn quoted(&self, open: usize) -> Option<usize> {
        let mut depth = 0;
        for (at, byte) in self.bytes[..self.limit].iter().enumerate().skip(open + 1) {
            match byte {
                b'{' => depth += 1,
                b'}' => depth -= 1,
                b'"' if depth <= 0 => return Some(at + 1),
                _ => {}
            }
        }
        None
    }

    /// `end` without the spaces before it.
    fn trimmed(&self, end: usize) -> usize {
        self.text[..end].trim_end().len()
    }

    fn token(&mut self, range: Range<usize>, kind: Highlight) {
        if !range.is_empty() {
            self.tokens.push(Token { range, kind });
        }
    }

    /// BibTeX ignores everything outside entries.
    fn comment(&mut self, range: Range<usize>) {
        let text = &self.text[range.clone()];
        let start = range.end - text.trim_start().len();
        self.token(start..start + text.trim().len(), Highlight::Comment);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::syntax::Highlight;

    const SAMPLE: &str = r#"Free text, me@uni.edu
@string{aw = "Addison-Wesley"}
@Book{knuth,
  author = {Donald E. Knuth},
  title = "The {\"T}eX book",
  publisher = aw # { Press},
  year = 1984
}
@preamble{"\newcommand{\x}{y}"}
@comment{jabref-meta: @article{no, title={x}}}
@article(lùn:2020/a, title = {Luận (văn)}, month = jan)
"#;

    type Shown = (String, String, Vec<(String, String)>, bool);

    /// The kind, key and fields of each entry, and whether it is closed.
    fn shown(text: &str) -> Vec<Shown> {
        let part = |range: &Range<usize>| text[range.clone()].to_owned();
        entries(text)
            .iter()
            .map(|entry| {
                let fields = entry.fields.iter().map(|field| (part(&field.name), part(&field.value))).collect();
                (part(&entry.kind), entry.key.as_ref().map(part).unwrap_or_default(), fields, entry.closed)
            })
            .collect()
    }

    fn keys(text: &str) -> Vec<String> {
        shown(text).into_iter().map(|(_, key, ..)| key).collect()
    }

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect()
    }

    fn coloured(text: &str, kind: Highlight) -> Vec<&str> {
        highlights(text).into_iter().filter(|token| token.kind == kind).map(|token| &text[token.range]).collect()
    }

    #[test]
    fn reads_keys_and_fields() {
        let found = shown(SAMPLE);
        let kinds: Vec<&str> = found.iter().map(|entry| entry.0.as_str()).collect();
        assert_eq!(kinds, ["string", "Book", "preamble", "comment", "article"]);
        assert!(found.iter().all(|entry| entry.3));
        assert_eq!(found[0].2, pairs(&[("aw", "\"Addison-Wesley\"")]));
        assert_eq!(found[1].1, "knuth");
        let fields = [
            ("author", "{Donald E. Knuth}"),
            ("title", "\"The {\\\"T}eX book\""),
            ("publisher", "aw # { Press}"),
            ("year", "1984"),
        ];
        assert_eq!(found[1].2, pairs(&fields));
        assert_eq!(
            (found[4].1.as_str(), &found[4].2),
            ("lùn:2020/a", &pairs(&[("title", "{Luận (văn)}"), ("month", "jan")]))
        );
    }

    #[test]
    fn mistakes_inside_an_entry_keep_the_rest() {
        // A comma is missing, a key is missing, and a value has no name.
        let found = shown("@misc{a, publisher={P} year=2001, {stray}, note}\n@misc{title={T}}\n@misc{b}");
        assert_eq!(found[0].2, pairs(&[("publisher", "{P}"), ("year", "2001"), ("note", "")]));
        assert_eq!((found[1].1.as_str(), &found[1].2), ("", &pairs(&[("title", "{T}")])));
        assert_eq!((found[2].1.as_str(), found[2].3), ("b", true));
        // A value that is still to be typed.
        let found = shown("@misc{a, title = , year = 2001}");
        assert_eq!(found[0].2, pairs(&[("title", ""), ("year", "2001")]));
    }

    #[test]
    fn an_unfinished_entry_ends_at_the_next() {
        for start in
            ["@misc{a, title = {Open", "@misc{a, title = \"Open", "@misc{a, ti", "@misc{a", "@misc{", "@comment{a"]
        {
            let text = format!("{start}\n\n  @misc{{b, year = 2001}}\n@misc{{c}}");
            assert_eq!(keys(&text)[1..], ["b", "c"], "{start}");
            let first = &entries(&text)[0];
            assert!(!first.closed && first.range.end == start.len(), "{start}");
        }
        assert_eq!(keys("@misc{a, note = {see x @misc{b} there}}\n@misc{c}"), ["a", "c"]);
        assert_eq!(keys("@misc{a, note = {mail\n@home}}\n@misc{c}"), ["a", "c"]);
    }

    #[test]
    fn comments_are_what_is_outside() {
        let text = "% one\ntext two\n\n@misc{a, note = {% not}}\n three \n@comment{four {x}}";
        assert_eq!(coloured(text, Highlight::Comment), ["% one\ntext two", "three", "@comment{four {x}}"]);
        // Whole entries that were commented out.
        let text = "@comment{\n@misc{a, title={x}}\n}\n@misc{b}";
        assert_eq!(keys(text), ["", "b"]);
    }

    #[test]
    fn colours_of_an_entry() {
        assert_eq!(coloured(SAMPLE, Highlight::Keyword), ["@string", "@Book", "@preamble", "@article"]);
        assert_eq!(coloured(SAMPLE, Highlight::Label), ["knuth", "lùn:2020/a"]);
        assert_eq!(coloured(SAMPLE, Highlight::Constant), ["aw", "aw", "jan"]);
        assert_eq!(coloured(SAMPLE, Highlight::Number), ["1984"]);
        assert_eq!(coloured(SAMPLE, Highlight::Operator), ["#"]);
        assert_eq!(coloured(SAMPLE, Highlight::Property), ["author", "title", "publisher", "year", "title", "month"]);
        assert_eq!(coloured(SAMPLE, Highlight::String).len(), 6);
    }

    #[test]
    fn colours_do_not_overlap() {
        for (end, _) in SAMPLE.char_indices() {
            let text = &SAMPLE[..end];
            let mut last = 0;
            for Token { range, .. } in highlights(text) {
                assert!(last <= range.start && range.start < range.end, "{range:?} in {text:?}");
                assert!(text.get(range.clone()).is_some());
                last = range.end;
            }
        }
    }

    #[test]
    fn folds_whole_entries() {
        let lines: Vec<(u32, u32)> = folding(SAMPLE).iter().map(|fold| (fold.start_line, fold.end_line)).collect();
        assert_eq!(lines, [(2, 7)]);
        let open: Vec<_> =
            folding("@misc{a,\n x = 1\n\n\n@misc{b,\n}\n").iter().map(|f| (f.start_line, f.end_line)).collect();
        assert_eq!(open, [(0, 1), (4, 5)]);
    }

    #[test]
    fn outline_lists_keys_with_titles() {
        let found: Vec<_> = outline(SAMPLE).into_iter().map(|symbol| (symbol.name, symbol.detail)).collect();
        let title = |text: &str| Some(text.to_owned());
        assert_eq!(
            found,
            [
                ("aw".to_owned(), None),
                ("knuth".to_owned(), title("The \\\"TeX book")),
                ("lùn:2020/a".to_owned(), title("Luận (văn)"))
            ]
        );
    }

    #[test]
    fn a_megabyte_is_fast() {
        let entry = &SAMPLE[SAMPLE.find("@Book").unwrap()..];
        let whole = entry.repeat((1 << 20) / entry.len());
        // Entries and comments that never end must not each read the rest of the file.
        let open = "@comment{a {\n@misc{b, title = {c\n".repeat(30_000);
        for text in [whole, open] {
            let start = std::time::Instant::now();
            let tokens = highlights(&text);
            let time = start.elapsed();
            assert!(tokens.len() > 10_000);
            // Generous, as other tests run at the same time.
            println!("{} bytes in {time:?}", text.len());
            assert!(time.as_millis() < 100, "{time:?}");
        }
    }
}
