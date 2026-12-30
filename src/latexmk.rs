//! The `latexmk` command line and the errors in TeX's log.

use crate::target::join;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Engine {
    PdfLatex,
    XeLatex,
    LuaLatex,
}

/// An error TeX reported; `line` is 1-based.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Problem {
    pub file: Option<String>,
    pub line: Option<u32>,
    pub message: String,
    /// LaTeX still wrote the PDF, but something in it is missing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub warning: bool,
}

/// Keeps TeX from wrapping log lines at 79 characters, which breaks long paths.
pub const ENV: (&str, &str) = ("max_print_line", "1000");

/// `rc` is the document folder's own latexmk configuration: with `-cd`, latexmk
/// only looks for one in the folder it was started in.
pub fn compile_args(engine: Engine, tex: &str, rc: Option<&str>) -> Vec<String> {
    let mode = match engine {
        Engine::PdfLatex => "-pdf",
        Engine::XeLatex => "-pdfxe",
        Engine::LuaLatex => "-pdflua",
    };
    let mut args: Vec<&str> = Vec::new();
    if let Some(rc) = rc {
        args.extend(["-r", rc]);
    }
    args.extend(["-cd", mode, "-synctex=1", "-interaction=nonstopmode", "-file-line-error", tex]);
    args.into_iter().map(str::to_owned).collect()
}

/// `rc` as for [`compile_args`]: it can name the folder the helper files are in.
pub fn clean_args(tex: &str, rc: Option<&str>) -> Vec<String> {
    let rc = rc.map(|rc| ["-r", rc]);
    rc.iter().flatten().copied().chain(["-cd", "-c", tex]).map(str::to_owned).collect()
}

/// The errors in a `.log`; relative paths are relative to `dir`, the document's folder.
pub fn parse_log(log: &[u8], dir: &str) -> Vec<Problem> {
    const MOST: usize = 100;
    let mut found: Vec<Problem> = Vec::new();
    for line in String::from_utf8_lossy(log).lines() {
        let problem = if let Some(message) = line.strip_prefix("! ") {
            Problem { file: None, line: None, message: message.trim().to_owned(), warning: false }
        } else if let Some((file, number, message)) = place(line) {
            Problem {
                file: Some(join(dir, file)),
                line: Some(number),
                message: message.trim().to_owned(),
                warning: false,
            }
        } else {
            continue;
        };
        // These only repeat that the errors above ended the run.
        let stop = problem.message == "Emergency stop.";
        if let Some(last) = found.last_mut()
            && (stop || problem.message.starts_with("==>"))
        {
            // LaTeX gives a missing file no place, but the stop it leads to has one.
            if stop && last.file.is_none() {
                (last.file, last.line) = (problem.file, problem.line);
            }
            continue;
        }
        if !found.contains(&problem) {
            found.push(problem);
        }
        if found.len() == MOST {
            break;
        }
    }
    found
}

/// What to tell the user when latexmk failed without an error in the log.
pub fn explain_output(output: &str) -> String {
    // Windows gives latexmk names in the system's code page, with `?` for letters that lacks.
    if ["Wildcards in file names didn't match", "Error in changing directory"].iter().any(|sign| output.contains(sign))
    {
        return "latexmk can't open this file: on Windows it can't use some letters, such as “ậ”, in file and folder \
                names. Rename the file or its folders with plain letters."
            .to_owned();
    }
    format!("latexmk failed.\n{}", output.trim())
}

/// Splits `file.tex:12: message`.
fn place(line: &str) -> Option<(&str, u32, &str)> {
    line.match_indices(": ").find_map(|(end, _)| {
        let (file, number) = line[..end].rsplit_once(':')?;
        let (_, extension) = file.rsplit_once('.')?;
        let is_file = (1..=8).contains(&extension.len())
            && extension.chars().all(|c| c.is_ascii_alphanumeric())
            && !file.contains("://");
        is_file.then_some(())?;
        Some((file, number.parse().ok()?, &line[end + 2..]))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problem(file: &str, line: u32, message: &str) -> Problem {
        Problem { file: Some(file.into()), line: Some(line), message: message.into(), warning: false }
    }

    #[test]
    fn compiles_with_pdflatex() {
        let args = compile_args(Engine::PdfLatex, "C:/p/my abc.tex", None);
        assert_eq!(
            args,
            ["-cd", "-pdf", "-synctex=1", "-interaction=nonstopmode", "-file-line-error", "C:/p/my abc.tex"]
        );
    }

    #[test]
    fn other_engines() {
        assert_eq!(compile_args(Engine::XeLatex, "a.tex", None)[1], "-pdfxe");
        assert_eq!(compile_args(Engine::LuaLatex, "a.tex", None)[1], "-pdflua");
    }

    #[test]
    fn a_config_file_comes_first() {
        let args = compile_args(Engine::PdfLatex, "C:/p/ch/a.tex", Some("C:/p/ch/.latexmkrc"));
        assert_eq!(args[..3], ["-r", "C:/p/ch/.latexmkrc", "-cd"]);
    }

    #[test]
    fn never_allows_shell_escape() {
        for engine in [Engine::PdfLatex, Engine::XeLatex, Engine::LuaLatex] {
            assert!(!compile_args(engine, "a.tex", None).iter().any(|a| a.contains("shell")));
        }
    }

    #[test]
    fn cleans_helper_files() {
        assert_eq!(clean_args("C:/p/abc.tex", None), ["-cd", "-c", "C:/p/abc.tex"]);
        assert_eq!(clean_args("ch/a.tex", Some("ch/.latexmkrc")), ["-r", "ch/.latexmkrc", "-cd", "-c", "ch/a.tex"]);
    }

    #[test]
    fn finds_errors_with_their_file_and_line() {
        let log = "(./bad.tex\n./bad.tex:2: Undefined control sequence.\nl.2 Hi \\foo\n./ch/Luận văn.tex:7: Missing $ inserted.\n";
        assert_eq!(
            parse_log(log.as_bytes(), "C:/p"),
            [
                problem("C:/p/bad.tex", 2, "Undefined control sequence."),
                problem("C:/p/ch/Luận văn.tex", 7, "Missing $ inserted.")
            ]
        );
    }

    #[test]
    fn keeps_absolute_paths() {
        let log = b"C:/x/my.sty:10: LaTeX Error: Boom.\nC:\\x\\b.sty:3: Bad.\n";
        assert_eq!(
            parse_log(log, "C:/p"),
            [problem("C:/x/my.sty", 10, "LaTeX Error: Boom."), problem("C:/x/b.sty", 3, "Bad.")]
        );
    }

    #[test]
    fn errors_without_a_place() {
        let expected = Problem { file: None, line: None, message: "Emergency stop.".into(), warning: false };
        assert_eq!(parse_log(b"! Emergency stop.\n", "C:/p"), [expected]);
    }

    #[test]
    fn a_repeated_stop_after_an_error_is_not_news() {
        let log = b"./a.tex:3: Emergency stop.\n! ==> Fatal error occurred, no output PDF file produced!\n";
        assert_eq!(parse_log(log, "C:/p"), [problem("C:/p/a.tex", 3, "Emergency stop.")]);
    }

    #[test]
    fn a_stop_adds_nothing_to_the_error_that_caused_it() {
        // The last lines of real logs: a missing file, and a brace left open.
        let log = b"! LaTeX Error: File `x.tex' not found.\n./a.tex:3: Emergency stop.\n./a.tex:3:  ==> Fatal error occurred, no output PDF file produced!\n";
        assert_eq!(parse_log(log, "C:/p"), [problem("C:/p/a.tex", 3, "LaTeX Error: File `x.tex' not found.")]);
        let log = b"! File ended while scanning use of \\textbf .\n! Emergency stop.\n!  ==> Fatal error occurred, no output PDF file produced!\n";
        assert_eq!(parse_log(log, "C:/p").len(), 1);
    }

    #[test]
    fn ordinary_lines_are_not_errors() {
        let log =
            b"Package foo Info: at 10:30: ok\nhttp://x.org:80: hello\nLaTeX Font Info:    12: x\n<a.png, id=1>:3: y\n";
        assert_eq!(parse_log(log, "C:/p"), []);
    }

    #[test]
    fn bytes_that_are_not_utf8_do_not_hide_errors() {
        let log = b"caf\xe9 \xff\n./a.tex:1: Oops.\n";
        assert_eq!(parse_log(log, "C:/p"), [problem("C:/p/a.tex", 1, "Oops.")]);
    }

    #[test]
    fn the_same_error_is_listed_once() {
        assert_eq!(parse_log(b"./a.tex:1: Oops.\n./a.tex:1: Oops.\n", "C:/p").len(), 1);
    }

    #[test]
    fn a_name_windows_cannot_pass_on_is_explained() {
        let told = explain_output("Latexmk: Wildcards in file names didn't match any files\nUse\n   latexmk -help\n");
        assert!(told.contains("Rename") && !told.contains("Wildcards"), "{told}");
        let told = explain_output(
            "latexmk: Can't change directory to '.'\nLatexmk: Error in changing directory to '.'.  I must stop\n",
        );
        assert!(told.contains("Rename"), "{told}");
        assert_eq!(explain_output(" Oops\n"), "latexmk failed.\nOops");
    }

    #[test]
    fn at_most_a_hundred() {
        let log: String = (1..=150).map(|n| format!("./a.tex:{n}: Oops.\n")).collect();
        let found = parse_log(log.as_bytes(), "C:/p");
        assert_eq!((found.len(), found[99].line), (100, Some(100)));
    }
}
