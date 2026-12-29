//! Runs the installed latexmk: `cargo test --test real_latexmk -- --ignored`.

use openidea_latex::latexmk::{ENV, Engine, clean_args, compile_args, parse_log};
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
    assert!(latexmk(&root, &clean_args(&main)));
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
