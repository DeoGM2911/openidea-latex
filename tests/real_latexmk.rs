//! Runs the installed latexmk: `cargo test --test real_latexmk -- --ignored`.

use openidea_latex::latexmk::{ENV, Engine, clean_args, compile_args, parse_log};
use openidea_latex::report::{
    failed_bibliographies, output_folders, parse_blg, parse_warnings, point_at_missing_files,
};
use openidea_latex::target::relative;
use std::path::{Path, PathBuf};
use std::process::Command;

fn folder(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Starts in `root`, as OpenIDEA does. Returns whether latexmk succeeded.
fn latexmk(root: &Path, args: &[String]) -> bool {
    Command::new("latexmk").args(args).env(ENV.0, ENV.1).current_dir(root).output().unwrap().status.success()
}

fn slashes(path: &Path) -> String {
    path.to_str().unwrap().replace('\\', "/")
}

#[test]
#[ignore = "needs TeX"]
fn a_folder_with_spaces_and_accents_reports_the_right_line() {
    // Letters that both Western and Vietnamese Windows can pass on; "ậ" fails there in latexmk itself.
    let dir = folder("accents").join("été 1");
    std::fs::create_dir(&dir).unwrap();
    let tex = dir.join("é abc.tex");
    std::fs::write(&tex, "\\documentclass{article}\n\\begin{document}\nHi \\foo\n\\end{document}\n").unwrap();
    assert!(!latexmk(&dir, &compile_args(Engine::PdfLatex, &relative(&slashes(&dir), &slashes(&tex)), None)));
    let problems = parse_log(&std::fs::read(tex.with_extension("log")).unwrap(), &slashes(&dir));
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!((problems[0].file.as_deref(), problems[0].line), (Some(slashes(&tex).as_str()), Some(3)));
    assert!(tex.with_extension("pdf").exists());
}

#[test]
#[ignore = "needs TeX"]
fn a_thesis_compiles_with_its_bibliography_and_cleans_up() {
    let root = folder("thesis");
    let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/thesis");
    std::fs::create_dir(root.join("chapters")).unwrap();
    for file in ["main.tex", "refs.bib", "chapters/one.tex"] {
        std::fs::copy(samples.join(file), root.join(file)).unwrap();
    }
    let main = relative(&slashes(&root), &slashes(&root.join("main.tex")));
    assert!(latexmk(&root, &compile_args(Engine::PdfLatex, &main, None)));
    assert!(std::fs::read_to_string(root.join("main.bbl")).unwrap().contains("Knuth"));
    assert!(latexmk(&root, &clean_args(&main, None)));
    assert!(root.join("main.pdf").exists() && !root.join("main.log").exists());
}

#[test]
#[ignore = "needs TeX"]
fn the_document_folders_own_configuration_is_used() {
    let root = folder("config");
    let dir = root.join("doc");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("a.tex"), "\\documentclass{article}\\begin{document}Hi\\end{document}").unwrap();
    std::fs::write(dir.join(".latexmkrc"), "open(F, '>', 'seen.txt'); close(F);\n").unwrap();
    assert!(latexmk(&root, &compile_args(Engine::PdfLatex, "./doc/a.tex", Some("./doc/.latexmkrc"))));
    assert!(root.join("seen.txt").exists() || dir.join("seen.txt").exists());
}

/// Compiles `a.tex` in `dir` and returns whether it succeeded, and what latexmk printed.
fn compile(dir: &Path) -> (bool, String) {
    let args = compile_args(Engine::PdfLatex, "a.tex", None);
    let run = Command::new("latexmk").args(args).env(ENV.0, ENV.1).current_dir(dir).output().unwrap();
    (run.status.success(), String::from_utf8_lossy(&run.stdout).into_owned() + &String::from_utf8_lossy(&run.stderr))
}

fn texts(dir: &Path, names: &[&str]) -> Vec<(String, String)> {
    names.iter().map(|name| (slashes(&dir.join(name)), std::fs::read_to_string(dir.join(name)).unwrap())).collect()
}

#[test]
#[ignore = "needs TeX"]
fn a_good_compile_tells_what_is_undefined() {
    let dir = folder("undefined");
    let main = "\\documentclass{article}\n\\usepackage{natbib}\n\\begin{document}\n\\input{one}\nHi \\ref{gone}\n\\end{document}\n";
    std::fs::write(dir.join("a.tex"), main).unwrap();
    std::fs::write(dir.join("one.tex"), "One (open\n\\citep{nobody}\n\\label{x}\\label{x}\n").unwrap();
    assert!(compile(&dir).0);
    let found = parse_warnings(&std::fs::read(dir.join("a.log")).unwrap(), || texts(&dir, &["a.tex", "one.tex"]));
    let found: Vec<_> = found
        .iter()
        .map(|p| (p.file.as_deref().unwrap().rsplit('/').next().unwrap(), p.line.unwrap(), p.message.as_str()))
        .collect();
    let expected = [
        ("one.tex", 3, "Label defined more than once: x"),
        ("one.tex", 2, "Undefined citation: nobody"),
        ("a.tex", 5, "Undefined reference: gone"),
    ];
    assert_eq!(found.len(), 3, "{found:?}");
    assert!(expected.iter().all(|wanted| found.contains(wanted)), "{found:?}");
}

#[test]
#[ignore = "needs TeX"]
fn a_missing_package_has_one_error_at_its_line() {
    let dir = folder("package");
    std::fs::write(
        dir.join("a.tex"),
        "\\documentclass{article}\n\\usepackage{nopkg}\n\\begin{document}\nHi\\end{document}\n",
    )
    .unwrap();
    assert!(!compile(&dir).0);
    let mut problems = parse_log(&std::fs::read(dir.join("a.log")).unwrap(), &slashes(&dir));
    point_at_missing_files(&mut problems, |path| std::fs::read_to_string(path).ok());
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!((problems[0].file.clone(), problems[0].line), (Some(slashes(&dir.join("a.tex"))), Some(2)));
}

/// The first error of a broken entry on line 2 of `name`, after a first and after an unchanged second compile.
fn broken_bibliography(dir: &Path, name: &str) {
    for _ in 0..2 {
        let (ok, output) = compile(dir);
        assert!(!ok);
        let logs = failed_bibliographies(&output, &slashes(dir));
        assert_eq!(logs.len(), 1, "{output}");
        let problems = parse_blg(&std::fs::read(&logs[0]).unwrap(), &slashes(dir));
        assert_eq!(
            (problems[0].file.clone(), problems[0].line),
            (Some(slashes(&dir.join(name))), Some(2)),
            "{problems:?}"
        );
    }
}

const BROKEN: &str = "@book{k, title={K}, author={B},\n publisher={P} year=2001}\n";

#[test]
#[ignore = "needs TeX"]
fn a_broken_entry_is_found_with_bibtex_in_other_folders() {
    let dir = folder("bibtex");
    std::fs::write(
        dir.join("a.tex"),
        "\\documentclass{article}\\begin{document}\\cite{k}\\bibliographystyle{plain}\\bibliography{r}\\end{document}",
    )
    .unwrap();
    std::fs::write(dir.join("r.bib"), BROKEN).unwrap();
    std::fs::write(dir.join(".latexmkrc"), "$out_dir='build/pdf'; $aux_dir='build/aux';").unwrap();
    broken_bibliography(&dir, "r.bib");
}

#[test]
#[ignore = "needs TeX"]
fn a_broken_entry_is_found_with_biber_in_the_first_of_two_files() {
    let dir = folder("biber");
    std::fs::write(dir.join("a.tex"), "\\documentclass{article}\\usepackage[backend=biber]{biblatex}\\addbibresource{r.bib}\\addbibresource{ok.bib}\n\\begin{document}\\cite{k,z}\\printbibliography\\end{document}").unwrap();
    std::fs::write(dir.join("r.bib"), BROKEN).unwrap();
    std::fs::write(dir.join("ok.bib"), "@book{z, title={Z}, author={Z}, year=1999}\n").unwrap();
    broken_bibliography(&dir, "r.bib");
}

#[test]
#[ignore = "needs TeX"]
fn latexmk_names_the_configured_folders() {
    let dir = folder("folders");
    std::fs::write(dir.join("a.tex"), "\\documentclass{article}\\begin{document}Hi\\end{document}").unwrap();
    std::fs::write(dir.join(".latexmkrc"), "$out_dir='build/pdf'; $aux_dir='build/aux';").unwrap();
    let (ok, output) = compile(&dir);
    let places = output_folders(&output);
    assert!(ok);
    assert_eq!((places.pdf.as_deref(), places.log.as_deref()), (Some("build/pdf"), Some("build/aux")));
    assert!(dir.join("build/pdf/a.pdf").exists() && dir.join("build/aux/a.log").exists());
    // Nothing changed: the log is not named again.
    let places = output_folders(&compile(&dir).1);
    assert_eq!((places.pdf.as_deref(), places.log), (Some("build/pdf"), None));
}
