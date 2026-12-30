//! arXiv's numbers in the forms people paste, and the reference that arXiv offers for a paper.

use crate::bib::{self, Entry};
use std::ops::Range;

/// The number in a link, a DOI or a number of a paper, with its version if it has one.
pub fn number(input: &str) -> Option<String> {
    let mut words = input.split_whitespace();
    let mut first = words.next()?;
    if first.eq_ignore_ascii_case("arxiv:") {
        first = words.next()?;
    }
    // As printed on the paper: `arXiv:1706.03762 [cs.CL]`.
    if words.next().is_some_and(|word| !word.starts_with('[')) {
        return None;
    }
    let address = without(first, &["https://", "http://"]).unwrap_or(first);
    let site = without(address, &["arxiv.org/", "www.arxiv.org/", "export.arxiv.org/"]);
    let id = if let Some(page) = site {
        let page = without(page, &["abs/", "pdf/", "html/"])?;
        let page = page.split(['?', '#']).next()?.trim_end_matches('/');
        page.strip_suffix(".pdf").unwrap_or(page)
    } else {
        let doi = without(address, &["doi.org/", "dx.doi.org/"]).unwrap_or(address);
        without(doi, &["10.48550/arxiv.", "arxiv:"]).unwrap_or(doi)
    };
    let (paper, version) = match id.rfind(['v', 'V']) {
        Some(at) if is_number(&id[at + 1..]) => (&id[..at], Some(&id[at + 1..])),
        _ => (id, None),
    };
    if !is_paper(paper) || version.is_some_and(|version| version.starts_with('0')) {
        return None;
    }
    Some(version.map_or(paper.to_owned(), |version| format!("{paper}v{version}")))
}

/// `text` after the first of `starts` that it has, in any letter case.
fn without<'a>(text: &'a str, starts: &[&str]) -> Option<&'a str> {
    let fits = |start: &&&str| text.get(..start.len()).is_some_and(|found| found.eq_ignore_ascii_case(start));
    starts.iter().find(fits).map(|start| &text[start.len()..])
}

fn is_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// `1706.03762`, or `math.GT/0309136` as until March 2007.
fn is_paper(text: &str) -> bool {
    let has_month = |text: &str| text.get(2..4).is_some_and(|month| ("01"..="12").contains(&month));
    if let Some((archive, number)) = text.split_once('/') {
        let archive = archive.split_once('.').map_or(archive, |(archive, _)| archive);
        let is_archive = !archive.is_empty() && archive.bytes().all(|byte| byte.is_ascii_alphabetic() || byte == b'-');
        let is_plain = text.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"./-".contains(&byte));
        return is_archive && is_plain && number.len() == 7 && is_number(number) && has_month(number);
    }
    let Some((month, count)) = text.split_once('.') else { return false };
    let digits = if month <= "1412" { 4 } else { 5 };
    month.len() == 4 && is_number(month) && has_month(month) && count.len() == digits && is_number(count)
}

/// The key of the entry in `text` that is the paper `number`, in any version.
pub fn find(text: &str, number: &str) -> Option<Range<usize>> {
    bib::entries(text).into_iter().filter(|entry| is(entry, text, number)).find_map(|entry| entry.key)
}

fn is(entry: &Entry, text: &str, number: &str) -> bool {
    let paper = number.rfind('v').filter(|at| is_number(&number[at + 1..])).map_or(number, |at| &number[..at]);
    let paper = paper.to_ascii_lowercase();
    // `math.GT/0309136` is the same paper as `math/0309136`.
    let (archive, digits) = paper.split_once('/').map_or(("", paper.as_str()), |(archive, digits)| {
        (archive.split_once('.').map_or(archive, |(archive, _)| archive), digits)
    });
    entry.fields.iter().any(|field| {
        let name = text[field.name.clone()].to_ascii_lowercase();
        let value = text[field.value.clone()].to_ascii_lowercase();
        ["eprint", "url", "doi", "journal", "note"].contains(&name.as_str())
            && value.match_indices(digits).any(|(at, _)| {
                let (before, after) = (&value[..at], &value[at + digits.len()..]);
                let is_whole =
                    !before.ends_with(|c: char| c.is_ascii_digit()) && !after.starts_with(|c: char| c.is_ascii_digit());
                is_whole && (archive.is_empty() || before.strip_suffix('/').is_some_and(|before| ends(before, archive)))
            })
    })
}

/// Whether `before` ends with `archive`, which can have a subject: `math.gt`.
fn ends(before: &str, archive: &str) -> bool {
    let word = before.rsplit(|c: char| !(c.is_ascii_alphabetic() || c == '-' || c == '.')).next().unwrap_or_default();
    let word = word.strip_prefix("arxiv.").unwrap_or(word);
    word.split_once('.').map_or(word, |(word, _)| word) == archive
}

/// The entry to add to `text`, from arXiv's `answer` for the paper `number`. It stays as arXiv wrote it, except for a
/// key that `text` uses already, and a DOI written as a link, which styles would make a link once more.
pub fn entry(answer: &str, number: &str, text: &str) -> Option<String> {
    let answer = answer.trim();
    let found = bib::entries(answer);
    let [entry] = found.as_slice() else { return None };
    if !entry.closed || entry.range != (0..answer.len()) || !is(entry, answer, number) {
        return None;
    }
    let key = entry.key.clone()?;
    let mut added = answer.to_owned();
    for field in entry.fields.iter().rev().filter(|field| answer[field.name.clone()].eq_ignore_ascii_case("doi")) {
        let start = field.value.start + 1;
        let value = answer.get(start..field.value.end).unwrap_or_default();
        let links = ["https://doi.org/", "http://doi.org/", "https://dx.doi.org/", "http://dx.doi.org/"];
        if let Some(doi) = without(value, &links) {
            added.replace_range(start..start + value.len() - doi.len(), "");
        }
    }
    added.insert_str(key.end, &letter(&answer[key], text)?);
    Some(added)
}

/// What to add to `key` so that no entry of `text` has it. BibTeX does not tell capitals apart.
fn letter(key: &str, text: &str) -> Option<String> {
    let used: Vec<String> =
        bib::entries(text).into_iter().filter_map(|entry| Some(text[entry.key?].to_lowercase())).collect();
    let letters = std::iter::once(String::new()).chain(('a'..='z').map(String::from));
    letters.into_iter().find(|letter| !used.contains(&format!("{key}{letter}").to_lowercase()))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// As arXiv sent them on 2026-12-29.
    pub const ATTENTION: &str = "@misc{vaswani2023attentionneed,\n      title={Attention Is All You Need}, \n      author={Ashish Vaswani and Noam Shazeer},\n      year={2023},\n      eprint={1706.03762},\n      archivePrefix={arXiv},\n      primaryClass={cs.CL},\n      url={https://arxiv.org/abs/1706.03762}, \n}\n";
    const LARGE_N: &str = "@misc{maldacena1998largenlimitsuperconformal,\n      title={The Large N Limit of Superconformal Field Theories and Supergravity}, \n      author={Juan M. Maldacena},\n      year={1998},\n      eprint={hep-th/9711200},\n      archivePrefix={arXiv},\n      primaryClass={hep-th},\n      doi={https://doi.org/10.1023/A:1026654312961},\n      url={https://arxiv.org/abs/hep-th/9711200}, \n}";

    #[test]
    fn reads_every_form() {
        for (input, wanted) in [
            ("1706.03762", "1706.03762"),
            (" 1706.03762v5\n", "1706.03762v5"),
            ("0704.0001", "0704.0001"),
            ("hep-th/9711200", "hep-th/9711200"),
            ("math.GT/0309136v2", "math.GT/0309136v2"),
            ("arXiv:1706.03762", "1706.03762"),
            ("ARXIV: 1706.03762V2", "1706.03762v2"),
            ("arXiv:1706.03762 [cs.CL]", "1706.03762"),
            ("https://arxiv.org/abs/1706.03762", "1706.03762"),
            ("https://arxiv.org/abs/1706.03762v5/", "1706.03762v5"),
            ("http://www.arxiv.org/pdf/1706.03762v1.pdf", "1706.03762v1"),
            ("arxiv.org/pdf/hep-th/9711200", "hep-th/9711200"),
            ("https://arxiv.org/html/1706.03762v7#S3", "1706.03762v7"),
            ("https://export.arxiv.org/abs/1706.03762?context=cs", "1706.03762"),
            ("10.48550/arXiv.1706.03762", "1706.03762"),
            ("https://doi.org/10.48550/arXiv.1706.03762", "1706.03762"),
        ] {
            assert_eq!(number(input).as_deref(), Some(wanted), "{input}");
        }
    }

    #[test]
    fn refuses_the_rest() {
        for input in [
            "",
            "hello",
            "170.03762",
            "1706.0376",
            "1412.12345",
            "1713.03762",
            "1700.03762",
            "1706.037621",
            "1706.03762v",
            "1706.03762v0",
            "hep-th/971120",
            "../1706.03762",
            "a b/9711200",
            "see 1706.03762 there",
            "https://example.org/abs/1706.03762",
            "https://arxiv.org/list/cs.CL/recent",
            "https://arxiv.org.example.org/abs/1706.03762",
            "10.1023/A:1026654312961",
        ] {
            assert_eq!(number(input), None, "{input}");
        }
    }

    #[test]
    fn finds_a_paper_in_other_forms() {
        let key = |field: &str, number: &str| {
            let text = format!("@misc{{other, title={{x}}}}\n@article{{it,\n  {field}\n}}");
            find(&text, number).map(|key| text[key].to_owned())
        };
        for field in [
            "eprint={1706.03762}",
            "eprint = \"1706.03762v3\"",
            "Eprint={arXiv:1706.03762}",
            "url={https://arxiv.org/pdf/1706.03762v1.pdf}",
            "doi={10.48550/arXiv.1706.03762}",
            "journal={arXiv preprint arXiv:1706.03762}",
            "note={{arXiv}:1706.03762 [cs]}",
        ] {
            assert_eq!(key(field, "1706.03762v5").as_deref(), Some("it"), "{field}");
        }
        for field in
            ["title={About 1706.03762}", "doi={10.1/11706.03762}", "url={x/1706.037621}", "eprint=1706", "note={}"]
        {
            assert_eq!(key(field, "1706.03762"), None, "{field}");
        }
        assert!(key("eprint={math/0309136}", "math.GT/0309136").is_some());
        assert!(key("eprint={math.GT/0309136v1}", "math/0309136").is_some());
        assert!(key("eprint={cs/0309136}", "math/0309136").is_none());
        // An entry whose key is still to be typed does not hide another one.
        let text = "@misc{, eprint={1706.03762}}\n@misc{b, eprint={1706.03762}}";
        assert_eq!(find(text, "1706.03762").map(|key| &text[key]), Some("b"));
    }

    #[test]
    fn keeps_arxivs_entry() {
        assert_eq!(entry(ATTENTION, "1706.03762v5", "").as_deref(), Some(ATTENTION.trim()));
        let wanted = LARGE_N.replace("https://doi.org/", "");
        assert_eq!(entry(LARGE_N, "hep-th/9711200", "").as_deref(), Some(wanted.as_str()));
    }

    #[test]
    fn a_used_key_gets_a_letter() {
        let key = |text: &str| {
            let added = entry(ATTENTION, "1706.03762", text).unwrap();
            added[6..added.find(',').unwrap()].to_owned()
        };
        let used = "@book{Vaswani2023Attentionneed, title={Other}}";
        assert_eq!(key("@misc{vaswani2023}"), "vaswani2023attentionneed");
        assert_eq!(key(used), "vaswani2023attentionneeda");
        assert_eq!(key(&format!("{used}\n@misc{{vaswani2023attentionneeda}}")), "vaswani2023attentionneedb");
    }

    #[test]
    fn refuses_other_answers() {
        for answer in [
            "",
            "{'reason': 'bad_id'}",
            "<html>@misc{x}</html>",
            "@misc{, eprint={1706.03762}}",
            "@misc{a, eprint={1706.03762}",
            "@misc{a, eprint={1706.99999}}",
            &format!("{ATTENTION}{ATTENTION}"),
        ] {
            assert_eq!(entry(answer, "1706.03762", ""), None, "{answer}");
        }
    }
}
