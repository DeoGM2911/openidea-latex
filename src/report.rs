//! What a compile leaves behind besides TeX's errors: warnings that mean the PDF is wrong, the bibliography
//! programs' errors, and the folders latexmk wrote to.

use crate::latexmk::Problem;
use crate::target::{code, folder, join, same, with_extension};

const MOST: usize = 100;

/// Where latexmk said it wrote, as seen from the document's folder. `None`: it did not say.
#[derive(Default, PartialEq, Debug)]
pub struct Folders {
    pub pdf: Option<String>,
    pub log: Option<String>,
}

/// Reads latexmk's own account, because a `.latexmkrc` is a Perl program that can choose any folder.
pub fn output_folders(output: &str) -> Folders {
    // The console's code page can lack letters of a name; such a folder is not the real one.
    let place = |path: &str| (!path.contains('\u{fffd}')).then(|| folder(&path.replace('\\', "/")).to_owned());
    let quoted = |rest: &str| rest.strip_suffix('\'').and_then(place);
    let (mut log, mut told, mut moved, mut done) = (None, None, None, None);
    for line in output.lines().filter_map(|line| line.trim_end().strip_prefix("Latexmk: ")) {
        if let Some(rest) = line.strip_prefix("Getting log file '") {
            log = quoted(rest);
        } else if let Some(rest) = line.strip_prefix("Log file says output to '") {
            told = quoted(rest).filter(|_| rest.ends_with(".pdf'"));
        } else if let Some((_, rest)) = line.strip_prefix("Moving '").and_then(|rest| rest.split_once("' to '")) {
            moved = quoted(rest).filter(|_| rest.ends_with(".pdf'")).or(moved);
        } else if let Some(rest) = line.strip_prefix("All targets (") {
            done = rest.split_once(".pdf)").and_then(|(path, _)| place(path));
        }
    }
    // TeX names the folder it wrote to itself, from which latexmk may have moved the PDF.
    Folders { pdf: done.or(moved).or(told), log }
}

/// The `.tex` files a compile read, from its `.fls`; the document itself comes first.
pub fn sources(fls: &[u8], target: &str) -> Vec<String> {
    const MOST_FILES: usize = 200;
    let mut found = vec![target.to_owned()];
    for path in String::from_utf8_lossy(fls).lines().filter_map(|line| line.strip_prefix("INPUT ")) {
        let path = join(folder(target), path);
        if path.to_lowercase().ends_with(".tex") && !found.iter().any(|old| same(old, &path)) {
            found.push(path);
        }
        if found.len() == MOST_FILES {
            break;
        }
    }
    found
}

/// Undefined citations and references, and labels defined twice. `sources` gives the document's files and their
/// text: the log names a line at most, never the file.
pub fn parse_warnings(log: &[u8], sources: impl FnOnce() -> Vec<(String, String)>) -> Vec<Problem> {
    enum Place {
        /// Near the line TeX was at.
        Use(u32),
        /// Where the label is defined.
        Label,
    }
    let mut found: Vec<(String, String, Place)> = Vec::new();
    for line in String::from_utf8_lossy(log).lines() {
        let Some((_, text)) = line.split_once(" Warning: ") else { continue };
        let entry = if let Some((what, name, line)) = undefined(text) {
            (format!("Undefined {what}: {name}"), name.to_owned(), Place::Use(line))
        } else if let Some(name) =
            text.strip_prefix("Label `").and_then(|rest| rest.trim_end().strip_suffix("' multiply defined."))
        {
            (format!("Label defined more than once: {name}"), name.to_owned(), Place::Label)
        } else {
            continue;
        };
        found.push(entry);
        if found.len() == MOST {
            break;
        }
    }
    if found.is_empty() {
        return Vec::new();
    }
    let sources = sources();
    let mut problems: Vec<Problem> = Vec::new();
    for (message, name, place) in found {
        let place = match place {
            Place::Use(line) => sources
                .iter()
                .filter_map(|(path, text)| Some((path, line_naming(text, &name, line, 10)?)))
                .max_by_key(|(_, found)| *found),
            Place::Label => {
                let label = format!("\\label{{{name}}}");
                let last = |text: &str| text.lines().collect::<Vec<_>>().iter().rposition(|l| code(l).contains(&label));
                sources.iter().rev().find_map(|(path, text)| Some((path, last(text)? as u32 + 1)))
            }
        };
        let problem = Problem {
            file: place.map(|(path, _)| path.clone()),
            line: place.map(|(_, line)| line),
            message,
            warning: true,
        };
        if !problems.contains(&problem) {
            problems.push(problem);
        }
    }
    problems
}

/// Splits ``Citation `name' on page 1 undefined on input line 2.``
fn undefined(text: &str) -> Option<(&'static str, &str, u32)> {
    let (what, rest) = text.split_once([' ']).filter(|(what, _)| *what != "Hyper").or_else(|| {
        // hyperref's own words for a reference.
        text.strip_prefix("Hyper ")?.split_once(' ')
    })?;
    let what = match what {
        "Citation" => "citation",
        "Reference" | "reference" => "reference",
        _ => return None,
    };
    let rest = rest.strip_prefix(['`', '\''])?;
    let end = rest.find("' on page ").or_else(|| rest.find("' undefined"))?;
    let (_, line) = rest[end..].split_once("undefined on input line ")?;
    Some((what, &rest[..end], line.trim_end().trim_end_matches('.').parse().ok()?))
}

/// The last of `most` lines up to `line` (1-based) that has `name` in a command's braces.
fn line_naming(text: &str, name: &str, line: u32, most: usize) -> Option<u32> {
    let lines: Vec<&str> = text.lines().take(line as usize).collect();
    // TeX can't be past the end of the file it reads, so this is another one.
    if lines.len() < line as usize {
        return None;
    }
    let found = lines.iter().rev().take(most).position(|text| names(code(text), name))?;
    Some((lines.len() - found) as u32)
}

fn names(line: &str, name: &str) -> bool {
    let edge = |c: Option<char>| c.is_none_or(|c| c.is_whitespace() || "{},[]".contains(c));
    line.match_indices(name)
        .any(|(at, _)| edge(line[..at].chars().next_back()) && edge(line[at + name.len()..].chars().next()))
}

/// Points a missing file's error at the line that names it: TeX only stops some lines later.
pub fn point_at_missing_files(problems: &mut [Problem], read: impl Fn(&str) -> Option<String>) {
    for problem in problems {
        let (Some(file), Some(line)) = (&problem.file, problem.line) else { continue };
        let Some((name, _)) = problem.message.split_once("File `").and_then(|(_, rest)| rest.split_once("' not found"))
        else {
            continue;
        };
        let stem = with_extension(name, "");
        let stem = stem.trim_end_matches('.');
        let Some(text) = read(file) else { continue };
        let find = |name: &str| line_naming(&text, name, line, usize::MAX);
        problem.line = find(name).max(find(stem)).or(Some(line));
    }
}

/// The logs of the bibliography runs latexmk's `output` says failed; `dir` is the document's folder.
pub fn failed_bibliographies(output: &str, dir: &str) -> Vec<String> {
    let mut found = Vec::new();
    for line in output.lines().map(str::trim) {
        // The second is what it says until something changes.
        let run = line.split_once(": Bibtex errors").or_else(|| line.split_once(": Biber errors"));
        let Some((run, _)) = run.or_else(|| line.split_once(": gave an error in previous invocation")) else {
            continue;
        };
        let Some(base) = run.strip_prefix("bibtex ").or_else(|| run.strip_prefix("biber ")) else { continue };
        let path = join(dir, &format!("{base}.blg"));
        if !found.contains(&path) {
            found.push(path);
        }
    }
    found
}

/// The errors in a BibTeX or Biber log.
pub fn parse_blg(blg: &[u8], dir: &str) -> Vec<Problem> {
    let blg = String::from_utf8_lossy(blg);
    let mut found: Vec<Problem> = Vec::new();
    let mut add = |file: Option<&str>, line: Option<u32>, message: &str| {
        // A place in a helper file helps nobody.
        let file = file.filter(|file| line.is_some() && file.to_lowercase().ends_with(".bib"));
        let line = line.filter(|_| file.is_some());
        let problem = Problem {
            file: file.map(|file| join(dir, file)),
            line,
            message: message.trim().to_owned(),
            warning: false,
        };
        if found.len() < MOST && !found.contains(&problem) {
            found.push(problem);
        }
    };
    // Biber reads a temporary copy; this is the file it was made from.
    let mut source = None;
    let mut before = "";
    for line in blg.lines() {
        if let Some((_, rest)) = line.split_once("Looking for bibtex file '") {
            source = rest.split('\'').next();
        } else if let Some((_, message)) = line.split_once("> ERROR - ") {
            let place = message.strip_prefix("BibTeX subsystem: ").and_then(|rest| {
                let (_, rest) = rest.split_once(", line ")?;
                let (number, message) = rest.split_once(", ")?;
                Some((number.parse().ok()?, message.split(" (skipping to next").next()?))
            });
            match place {
                Some((number, message)) => add(source, Some(number), message),
                None => add(None, None, message),
            }
        } else if let Some((message, place)) = line.split_once("---line ") {
            let (number, file) = place.split_once(" of file ").unwrap_or((place, ""));
            // A long message leaves its place to the next line.
            let message = if message.is_empty() { before } else { message };
            add(Some(file), number.parse().ok(), message);
        } else if let Some((message, _)) = line.split_once("---while reading file ") {
            add(None, None, message);
        }
        before = line;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(file: &str, line: u32, message: &str) -> Problem {
        Problem { file: Some(file.into()), line: Some(line), message: message.into(), warning: false }
    }

    fn warned(place: Option<(&str, u32)>, message: &str) -> Problem {
        Problem {
            file: place.map(|(file, _)| file.into()),
            line: place.map(|(_, line)| line),
            message: message.into(),
            warning: true,
        }
    }

    fn texts(files: &[(&str, &str)]) -> Vec<(String, String)> {
        files.iter().map(|(path, text)| (path.to_string(), text.to_string())).collect()
    }

    #[test]
    fn undefined_names_are_found_in_the_file_that_uses_them() {
        let log = "LaTeX Warning: Citation `nobody' on page 1 undefined on input line 2.\n\n)\n\
                   LaTeX Warning: Reference `fig:gone' on page 1 undefined on input line 4.\n\
                   LaTeX Warning: There were undefined references.\n";
        let files = || {
            texts(&[
                ("/p/a.tex", "\\documentclass{article}\n\\begin{document}\n\\input{one}\nMain \\ref{fig:gone}\n"),
                ("/p/one.tex", "One (open\n\\cite{knuth,nobody}\n"),
            ])
        };
        assert_eq!(
            parse_warnings(log.as_bytes(), files),
            [
                warned(Some(("/p/one.tex", 2)), "Undefined citation: nobody"),
                warned(Some(("/p/a.tex", 4)), "Undefined reference: fig:gone"),
            ]
        );
    }

    #[test]
    fn natbib_and_biblatex_say_it_their_own_way() {
        let log = "Package natbib Warning: Citation `x' on page 1 undefined on input line 1.\n\
                   LaTeX Warning: Citation 'it's' on page 1 undefined on input line 1.\n\
                   Package natbib Warning: There were undefined citations.\n";
        let messages: Vec<String> =
            parse_warnings(log.as_bytes(), Vec::new).into_iter().map(|problem| problem.message).collect();
        assert_eq!(messages, ["Undefined citation: x", "Undefined citation: it's"]);
    }

    #[test]
    fn a_name_inside_another_name_is_not_a_match() {
        let log = "LaTeX Warning: Reference `a' on page 1 undefined on input line 2.\n";
        let files = || texts(&[("/p/a.tex", "\n\\ref{sec:a} \\ref{ab}\n"), ("/p/b.tex", "\n% \\ref{a}\n")]);
        assert_eq!(parse_warnings(log.as_bytes(), files), [warned(None, "Undefined reference: a")]);
    }

    #[test]
    fn a_citation_over_several_lines_is_found_above_the_line_tex_names() {
        let log = "LaTeX Warning: Citation `b' on page 1 undefined on input line 3.\n";
        let files = || texts(&[("/p/a.tex", "\\cite{a,\n  b,\n  c}\n")]);
        assert_eq!(parse_warnings(log.as_bytes(), files), [warned(Some(("/p/a.tex", 2)), "Undefined citation: b")]);
    }

    #[test]
    fn a_label_defined_twice_points_at_its_last_definition() {
        let log = "LaTeX Warning: Label `x' multiply defined.\n\nLaTeX Warning: There were multiply-defined labels.\n";
        let files = || texts(&[("/p/a.tex", "\\label{x}\n"), ("/p/b.tex", "\\ref{x}\n\\label{x}\n% \\label{x}\n")]);
        assert_eq!(
            parse_warnings(log.as_bytes(), files),
            [warned(Some(("/p/b.tex", 2)), "Label defined more than once: x")]
        );
    }

    #[test]
    fn files_are_only_read_when_there_is_a_warning() {
        let log = b"Overfull \\hbox (92.7pt too wide) detected at line 1\nLaTeX Font Info: okay on input line 2.\n";
        assert!(parse_warnings(log, || panic!("nothing to look up")).is_empty());
    }

    #[test]
    fn the_sources_are_the_tex_files_the_compile_read() {
        let fls = "PWD C:/p\nINPUT c:/tl/article.cls\nINPUT a.tex\nINPUT ./a.aux\nINPUT ./ch/one.tex\nINPUT ch/one.tex\n\
                   OUTPUT a.log\n";
        assert_eq!(sources(fls.as_bytes(), "C:/p/a.tex"), ["C:/p/a.tex", "C:/p/ch/one.tex"]);
    }

    #[test]
    fn a_missing_package_points_at_the_line_that_loads_it() {
        let text = "\\documentclass{article}\n\\usepackage{notapackage}\n% notapackage\n\\begin{document}\n";
        let missing = "LaTeX Error: File `notapackage.sty' not found.";
        let mut problems = [at("/p/a.tex", 4, missing), at("/p/a.tex", 4, "Undefined control sequence.")];
        point_at_missing_files(&mut problems, |_| Some(text.into()));
        assert_eq!(problems, [at("/p/a.tex", 2, missing), at("/p/a.tex", 4, "Undefined control sequence.")]);
    }

    #[test]
    fn a_missing_file_that_is_not_named_keeps_its_line() {
        let mut problems = [at("/p/a.tex", 2, "LaTeX Error: File `x.sty' not found.")];
        point_at_missing_files(&mut problems, |_| Some("\\usepackage{\\name}\n\n\\usepackage{x}".into()));
        assert_eq!(problems[0].line, Some(2));
    }

    #[test]
    fn failed_bibliography_runs_are_named_by_latexmk() {
        let output = "Collected error summary (may duplicate other messages):\n  \
                      bibtex build/aux/my a: Bibtex errors: See file 'build/aux/my a.blg'\n  \
                      biber b: gave an error in previous invocation of latexmk.\n  \
                      pdflatex: Command for 'pdflatex' gave return code 1\n";
        assert_eq!(failed_bibliographies(output, "/p"), ["/p/build/aux/my a.blg", "/p/b.blg"]);
        assert!(failed_bibliographies("Latexmk: applying rule 'bibtex a'...\n", "/p").is_empty());
    }

    #[test]
    fn bibtex_errors_have_their_place_in_the_bib_file() {
        let blg = "Database file #1: r.bib\nI was expecting a `,' or a `}'---line 2 of file r.bib\n :  publisher={P}\n\
                   I'm skipping whatever remains of this entry\nRepeated entry---line 3 of file r.bib\n\
                   Warning--empty year in k\n(There were 2 error messages)\n";
        assert_eq!(
            parse_blg(blg.as_bytes(), "/p"),
            [at("/p/r.bib", 2, "I was expecting a `,' or a `}'"), at("/p/r.bib", 3, "Repeated entry")]
        );
    }

    #[test]
    fn a_missing_style_is_told_without_a_place_in_a_helper_file() {
        let blg = "I couldn't open style file nostyle.bst\n---line 3 of file a.aux\n : \\bibstyle{nostyle\n\
                   I found no style file---while reading file a.aux\n";
        let told = |message: &str| Problem { file: None, line: None, message: message.into(), warning: false };
        assert_eq!(
            parse_blg(blg.as_bytes(), "/p"),
            [told("I couldn't open style file nostyle.bst"), told("I found no style file")]
        );
    }

    #[test]
    fn biber_errors_name_the_real_file_not_its_temporary_copy() {
        let blg = "[455] bibtex.pm:1519> INFO - Found BibTeX data source 'ok.bib'\n\
                   [471] Biber.pm:4654> INFO - Looking for bibtex file 'sub/r.bib' for section 0\n\
                   [620] Utils.pm:410> ERROR - BibTeX subsystem: C:\\Users\\A~1\\Temp\\biber_y4\\3b_996.utf8, line 5, \
                   syntax error: found \"year\", expected end of entry (\"}\" or \")\") (skipping to next \"@\")\n\
                   [621] Biber.pm:131> WARN - Duplicate entry key: 'k'\n[622] Biber.pm:136> INFO - ERRORS: 1\n";
        assert_eq!(
            parse_blg(blg.as_bytes(), "/p"),
            [at("/p/sub/r.bib", 5, "syntax error: found \"year\", expected end of entry (\"}\" or \")\")")]
        );
    }

    #[test]
    fn other_biber_errors_are_told_as_they_are() {
        let problems = parse_blg(b"[9] Utils.pm:410> ERROR - Cannot find 'gone.bib'!\n", "/p");
        assert_eq!((problems[0].message.as_str(), problems[0].line), ("Cannot find 'gone.bib'!", None));
    }

    #[test]
    fn latexmk_says_where_it_wrote() {
        let one = "Latexmk: Getting log file 'build/a.log'\nLatexmk: Log file says output to 'build/a.pdf'\n";
        let two = "Latexmk: Getting log file 'build/aux/a.log'\nLatexmk: Log file says output to 'build/aux/a.pdf'\n\
                   Latexmk: All targets (build/pdf/a.pdf) are up-to-date\n";
        let moved = "Latexmk: Moving 'build/aux/a.pdf' to 'build/pdf/a.pdf'\nLatexmk: Getting log file \
                     'build/aux/a.log'\nLatexmk: Log file says output to 'build/aux/a.pdf'\n";
        let folders = |pdf: &str, log: &str| Folders { pdf: Some(pdf.into()), log: Some(log.into()) };
        assert_eq!(output_folders(one), folders("build", "build"));
        assert_eq!(output_folders(two), folders("build/pdf", "build/aux"));
        assert_eq!(output_folders(moved), folders("build/pdf", "build/aux"));
        assert_eq!(output_folders("Latexmk: Getting log file 'a.log'\n"), Folders { pdf: None, log: Some("".into()) });
        let again =
            output_folders("Latexmk: Nothing to do for 'a.tex'.\nLatexmk: All targets (a.pdf) are up-to-date\n");
        assert_eq!(again, Folders { pdf: Some("".into()), log: None });
    }

    #[test]
    fn a_folder_name_the_console_could_not_print_is_not_trusted() {
        assert_eq!(output_folders("Latexmk: Getting log file 'b\u{fffd}/a.log'\n"), Folders::default());
    }
}
