//! Runs the installed latexmk: `cargo test --test real_latexmk -- --ignored`.

use openidea_latex::find::{Click, find};
use openidea_latex::latexmk::{ENV, Engine, clean_args, compile_args, parse_log};
use openidea_latex::report::{
    failed_bibliographies, output_folders, parse_blg, parse_warnings, point_at_missing_files,
};
use openidea_latex::synctex::{Area, area_of, names, source_at};
use openidea_latex::target::{Files, parts, relative};
use openidea_latex::words::{Count, count};
use openidea_plugin::{Position, Range};
use std::collections::BTreeMap;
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

/// The places TeX's own `synctex` answers, the best first.
fn synctex(dir: &Path, args: &[&str]) -> Vec<BTreeMap<String, String>> {
    let run = Command::new("synctex").args(args).current_dir(dir).output().unwrap();
    let mut found: Vec<BTreeMap<String, String>> = Vec::new();
    for line in String::from_utf8_lossy(&run.stdout).lines() {
        if line.starts_with("Output:") {
            found.push(BTreeMap::new());
        } else if let (Some(place), Some((key, value))) = (found.last_mut(), line.split_once(':')) {
            place.insert(key.into(), value.trim().into());
        }
    }
    found
}

fn number(place: &BTreeMap<String, String>, key: &str) -> f64 {
    place[key].parse().unwrap()
}

#[test]
#[ignore = "needs TeX"]
fn jumps_agree_with_synctex() {
    let main = "\\documentclass{article}\n\\begin{document}\nFirst words here.\n\n% nothing\n\\input{ch/one}\n\\newpage\nLast page.\n\\begin{equation}\nx=1\n\\end{equation}\nEnd words.\n\\end{document}\n";
    let chapter = "Chapter text\nover lines, long enough to break somewhere on the way to the right margin of this page, I hope,\nand on.\n\n\\section{Head}\n\n% comment\nMore words.\n";
    std::thread::scope(|scope| {
        for (engine, name) in
            [(Engine::PdfLatex, "pdflatex"), (Engine::XeLatex, "xelatex"), (Engine::LuaLatex, "lualatex")]
        {
            scope.spawn(move || {
                let dir = folder(&format!("jumps-{name}")).join("é 1");
                std::fs::create_dir_all(dir.join("ch")).unwrap();
                std::fs::write(dir.join("a.tex"), main).unwrap();
                std::fs::write(dir.join("ch/one.tex"), chapter).unwrap();
                std::fs::write(dir.join(".latexmkrc"), "$out_dir='build';").unwrap();
                assert!(latexmk(&dir, &compile_args(engine, "a.tex", None)), "{name}");
                let gz = std::fs::read(dir.join("build/a.synctex.gz")).unwrap();
                let mut compared = 0;
                for (file, text) in [("a.tex", main), ("ch/one.tex", chapter)] {
                    let real = slashes(&dir.join(file));
                    for line in 1..=text.lines().count() as u32 {
                        let told = synctex(&dir, &["view", "-i", &format!("{line}:1:{file}"), "-o", "build/a.pdf"]);
                        let ours = area_of(&gz, &slashes(&dir), &real, line).unwrap();
                        let tops: Vec<(f64, f64)> =
                            told.iter().map(|p| (number(p, "Page"), number(p, "v") - number(p, "H"))).collect();
                        // For a line that prints nothing it can choose the page number at the foot.
                        if tops.first().is_none_or(|(_, top)| *top > 680.0) {
                            assert!(ours.is_none_or(|area| area.y < 680.0), "{name} {file}:{line}: {ours:?}");
                            continue;
                        }
                        let Some(Area { page: our_page, x, y, width, height }) = ours else {
                            panic!("{name} {file}:{line}: nothing, synctex says {tops:?}");
                        };
                        let silent = |text: &str| text.trim().is_empty() || text.starts_with('%');
                        if silent(text.lines().nth(line as usize - 1).unwrap()) {
                            // There `synctex` takes the text above or below, now one and now the other.
                            let lines: Vec<&str> = text.lines().collect();
                            let above = (1..line).rev().find(|n| !silent(lines[*n as usize - 1]));
                            let below = (line..=lines.len() as u32).find(|n| !silent(lines[*n as usize - 1]));
                            let near = [above, below]
                                .into_iter()
                                .flatten()
                                .filter_map(|n| area_of(&gz, &slashes(&dir), &real, n).unwrap());
                            let tops: Vec<(u32, f64)> = near.map(|area| (area.page, area.y)).collect();
                            assert!(tops.contains(&(our_page, y)), "{name} {file}:{line}: {ours:?} {tops:?}");
                            continue;
                        }
                        assert!(
                            tops.iter().any(|(page, top)| our_page as f64 == *page && (y - top).abs() < 12.0),
                            "{name} {file}:{line}: {ours:?} {tops:?}"
                        );
                        let (x, y) = (x + width.min(20.0) / 2.0, y + height / 2.0);
                        let told = synctex(&dir, &["edit", "-o", &format!("{our_page}:{x}:{y}:build/a.pdf")]);
                        let spot = source_at(&gz, our_page, x, y).unwrap().expect("a source");
                        assert!(names(&spot.file, &spot.root, &real), "{name} {file}:{line}: {spot:?}");
                        if text.lines().nth(line as usize - 1).unwrap().starts_with(|c: char| c.is_alphabetic()) {
                            assert!(spot.line.abs_diff(line) <= 1, "{name} {file}:{line}: {spot:?}");
                        }
                        // For LuaLaTeX it can name article.cls or the file around this one.
                        if told[0]["Input"].ends_with(file) {
                            let theirs = number(&told[0], "Line");
                            assert!(
                                (theirs - spot.line as f64).abs() <= 1.0,
                                "{name} {file}:{line}: {spot:?} {told:?}"
                            );
                        }
                        compared += 1;
                    }
                }
                assert!(compared >= 10, "{name}: only {compared}");
            });
        }
    });
}

#[test]
#[ignore = "needs TeX"]
fn a_long_document_is_read_in_time() {
    let dir = folder("long");
    let mut text = String::from("\\documentclass{article}\n\\begin{document}\n");
    for n in 0..3000 {
        text += &format!(
            "Paragraph {n} with some text and math $a_{{{n}}}^2+b^2=c^2$ and more words to fill the line so that it breaks at least once or twice here.\n\n"
        );
    }
    std::fs::write(dir.join("a.tex"), text + "\\end{document}\n").unwrap();
    assert!(compile(&dir).0);
    let gz = std::fs::read(dir.join("a.synctex.gz")).unwrap();
    let mut fastest = f64::MAX;
    // The best of three: another program can slow down any one of them.
    for _ in 0..3 {
        let start = std::time::Instant::now();
        let area = area_of(&gz, &slashes(&dir), &slashes(&dir.join("a.tex")), 6001).unwrap().unwrap();
        let there = start.elapsed().as_secs_f64();
        let spot = source_at(&gz, area.page, area.x + 5.0, area.y + 5.0).unwrap().unwrap();
        let back = start.elapsed().as_secs_f64() - there;
        assert!((6000..=6002).contains(&spot.line) && area.page > 100, "{spot:?} {area:?}");
        println!("page {}: {there:.2} s there, {back:.2} s back", area.page);
        fastest = fastest.min(there.max(back));
    }
    // The plugin is optimized; OpenIDEA stops a call after five seconds.
    let limit = if cfg!(debug_assertions) { 4.0 } else { 1.0 };
    assert!(fastest < limit, "{fastest} s");
}

struct Disk;

impl Files for Disk {
    fn read(&self, path: &str) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }
    fn tex_files(&self, _: &str) -> Vec<String> {
        Vec::new()
    }
}

/// Text in ordinary proportions, with every construct the counter knows. `texcount` counts the
/// page in `\cite[p.~3]{…}` and the address in `\url{…}`, and reads `na\"\i ve` as two words; we do not.
fn long_text() -> String {
    let mut tex = String::from(
        "\\documentclass{article}\n\\usepackage{amsmath,graphicx,hyperref,xcolor}\n\\newcommand{\\term}[1]{\\emph{#1}}\n\\title{A Long Test}\n\\begin{document}\n\\maketitle\n",
    );
    for n in 1..=12 {
        let bakery = if n == 1 { r#"na\"\i ve bakery"# } else { "bakery" };
        tex += &format!(
            r#"\section{{Results of part {n}}}\label{{sec:{n}}}
The quick brown fox, which was well-known in 1984, jumps over the lazy dog --- and it's
\textbf{{never}} tired of it~\cite[p.~3]{{knuth}}. A caf\'e near the {bakery} sells about 50\% of its
bread before noon % not counted at all
because people wake up early, e.g.\ on Mondays. Luận văn này viết bằng tiếng Việt.

As Section~\ref{{sec:{n}}} says, let $x + y = z$ be true for every \term{{prime number}} and
\[ \int_0^1 f(x)\,dx = 1 \]
so that nothing else is needed.\footnote{{This was shown a long time ago by others.}}
\begin{{align}}
  a &= b + c \\ \text{{if so}}
\end{{align}}
\begin{{itemize}}
  \item The first item has a few words in it.
  \item The second one links to \href{{https://example.org/a}}{{another page}} and \url{{https://example.org}}.
\end{{itemize}}
\subsection*{{A smaller heading}}
\begin{{figure}}[ht]
  \centering
  \includegraphics[width=0.5\textwidth]{{picture}}
  \caption{{A picture of the fox and the dog}}
\end{{figure}}
\begin{{tabular}}{{ll}}
  one & two \\
\end{{tabular}}
\begin{{verbatim}}
let code = 1;
\end{{verbatim}}
The \verb|code| above is {{\bf not}} counted, but \textcolor{{red}}{{this sentence}} is, up to its very last word.

Most of a document is plain text like this paragraph, which has no commands at all. It is here so that the
places where the two counters disagree on purpose are about as rare as they are in a real document, where
several sentences pass before the next command comes along.

"#
        );
    }
    tex + "\\begin{thebibliography}{9}\\bibitem{knuth} Knuth, The Book.\\end{thebibliography}\n\\end{document}\n"
}

#[test]
#[ignore = "needs TeX"]
fn words_are_close_to_texcount() {
    let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples");
    let long = folder("words").join("long.tex");
    std::fs::write(&long, long_text()).unwrap();
    for tex in [samples.join("single/abc.tex"), samples.join("thesis/main.tex"), long] {
        let output = Command::new("texcount")
            .args(["-brief", "-utf8", "-total", "-inc"])
            .arg(tex.file_name().unwrap())
            .current_dir(tex.parent().unwrap())
            .output()
            .unwrap();
        // `21+3+0 (1/0/0/0) Total`: text, headings, notes.
        let output = String::from_utf8_lossy(&output.stdout).into_owned();
        let line = output.lines().find(|line| line.ends_with("Total")).unwrap();
        let theirs: Vec<u32> = line.split(' ').next().unwrap().split('+').map(|n| n.parse().unwrap()).collect();
        let mut ours = Count::default();
        for part in parts(&slashes(&tex), &Disk) {
            ours += count(&std::fs::read_to_string(part).unwrap());
        }
        println!("{}: texcount {theirs:?}, we {ours:?}", tex.display());
        let total: u32 = theirs.iter().sum();
        let allowed = if total < 50 { 1 } else { total / 50 };
        assert!(ours.total().abs_diff(total) <= allowed, "{}: {theirs:?} {ours:?}", tex.display());
    }
}

/// A document in which every word writes down its source line and where it is printed.
struct Printed {
    tex: String,
    /// The source lines with words, and what they are part of.
    lines: Vec<(u32, &'static str)>,
    random: u32,
}

impl Printed {
    fn new() -> Self {
        let tex = r"\documentclass{article}
\usepackage{geometry}
\newwrite\pos\immediate\openout\pos=\jobname.pos
\makeatletter
\@ifundefined{pdfsavepos}{\let\pdfsavepos\savepos\let\pdflastxpos\lastxpos\let\pdflastypos\lastypos}{}
\protected\def\M#1{\leavevmode\pdfsavepos\write\pos{#1 \number\count0 \space\number\pdflastxpos \space\number\pdflastypos}}
\makeatother
\begin{document}
\immediate\write\pos{\number\dimexpr\paperheight}
";
        Self { tex: tex.into(), lines: Vec::new(), random: 7 }
    }

    fn pick(&mut self, from: u32, to: u32) -> u32 {
        self.random = self.random.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        from + (self.random >> 16) % (to - from + 1)
    }

    fn raw(&mut self, line: &str) {
        self.tex += line;
        self.tex += "\n";
    }

    /// One source line of `count` words between `before` and `after`.
    fn words(&mut self, kind: &'static str, before: &str, count: u32, after: &str) {
        let line = self.tex.lines().count() as u32 + 1;
        self.lines.push((line, kind));
        let words: Vec<String> = (0..count)
            .map(|_| {
                let letters = "etaoinshrdlucmfw".as_bytes();
                let length = self.pick(2, 9);
                let word: String = (0..length).map(|_| letters[self.pick(0, 15) as usize] as char).collect();
                format!("\\M{{{line}}}{word}")
            })
            .collect();
        self.raw(&format!("{before}{}{after}", words.join(" ")));
    }

    fn paragraph(&mut self) {
        for _ in 0..self.pick(1, 8) {
            let count = self.pick(4, 22);
            self.words("text", "", count, "");
        }
    }

    fn items(&mut self) {
        for _ in 0..self.pick(2, 5) {
            let count = self.pick(3, 40);
            self.words("item", r"\item ", count, "");
            if self.pick(0, 3) == 0 {
                self.words("text", "", 9, "");
            }
        }
    }

    fn ordinary() -> Self {
        let mut doc = Self::new();
        for part in 0..14 {
            let count = doc.pick(2, 5);
            doc.words("heading", r"\section{", count, "}");
            if part % 3 == 0 {
                doc.raw("");
            }
            doc.paragraph();
            doc.raw("");
            doc.paragraph();
            // Without an empty line the heading ends the paragraph.
            doc.words("heading", r"\subsection{", 3, "}");
            doc.paragraph();
            doc.raw(r"\begin{itemize}");
            doc.items();
            if part % 2 == 0 {
                doc.raw(r"\begin{enumerate}");
                doc.items();
                doc.raw(r"\end{enumerate}");
            }
            doc.raw(r"\end{itemize}");
            doc.paragraph();
            doc.raw("");
            doc.raw(r"\begin{table}[ht]");
            doc.raw(r"\centering");
            if part % 2 == 0 {
                doc.words("caption", r"\caption{", 4, "}");
            }
            doc.raw(r"\begin{tabular}{ll}");
            doc.words("row", "", 2, r" & x\\");
            doc.words("row", "", 2, r" & y\\");
            doc.raw(r"\end{tabular}");
            if part % 2 == 1 {
                let count = doc.pick(3, 30);
                doc.words("caption", r"\caption{", count, "}");
            }
            doc.raw(r"\end{table}");
            doc.paragraph();
            doc.raw("");
        }
        doc.raw(r"\end{document}");
        doc
    }
}

#[test]
#[ignore = "needs TeX"]
fn jumps_land_on_the_printed_words() {
    let doc = &Printed::ordinary();
    std::thread::scope(|scope| {
        for (engine, name) in
            [(Engine::PdfLatex, "pdflatex"), (Engine::XeLatex, "xelatex"), (Engine::LuaLatex, "lualatex")]
        {
            scope.spawn(move || {
                let dir = folder(&format!("printed-{name}"));
                std::fs::write(dir.join("a.tex"), &doc.tex).unwrap();
                assert!(latexmk(&dir, &compile_args(engine, "a.tex", None)), "{name}");
                let gz = std::fs::read(dir.join("a.synctex.gz")).unwrap();
                let real = slashes(&dir.join("a.tex"));
                let points = |units: f64| units / 65536.0 / 72.27 * 72.0;
                let told = std::fs::read_to_string(dir.join("a.pos")).unwrap();
                let height = points(told.lines().next().unwrap().parse().unwrap());
                // Source line, page, and the baseline's start from the top left.
                let words: Vec<(u32, u32, f64, f64)> = told
                    .lines()
                    .skip(1)
                    .map(|line| line.split(' ').map(|n| n.parse::<f64>().unwrap()).collect::<Vec<_>>())
                    .map(|n| (n[0] as u32, n[1] as u32, points(n[2]), height - points(n[3])))
                    .collect();
                let mut wrong = Vec::new();
                for (line, kind) in &doc.lines {
                    let printed: Vec<_> = words.iter().filter(|word| word.0 == *line).collect();
                    let (_, page, _, y) = *printed[0];
                    let area = area_of(&gz, &slashes(&dir), &real, *line).unwrap().unwrap();
                    let below = area.y + area.height - y;
                    let right = match *kind {
                        // One word at the end of the printed line above can go unseen. The rest of the source line is
                        // then marked, one line below or on the next page.
                        "text" => (area.page == page && (-1.0..16.0).contains(&below)) || area.page == page + 1,
                        // XeLaTeX has the end of a row belong to the next one.
                        "row" => area.page == page && (-23.0..5.0).contains(&below),
                        _ => area.page == page && y > area.y - 1.0 && below > -1.0,
                    };
                    if !right {
                        wrong.push(format!("{kind} {line} is on page {page} at {y:.0}, marked: {area:.0?}"));
                    }
                    // The first word of each printed line, and the last one.
                    let ends = printed.windows(2).filter(|two| two[0].3 != two[1].3).flat_map(|two| [two[0], two[1]]);
                    for (_, page, x, y) in [printed[0]].into_iter().chain(ends) {
                        let spot = source_at(&gz, *page, x + 3.0, y - 2.0).unwrap();
                        if spot.as_ref().is_none_or(|spot| spot.line.abs_diff(*line) > 1) {
                            wrong.push(format!("{kind} {line}, clicked on page {page} at {x:.0}, {y:.0}: {spot:?}"));
                        }
                    }
                }
                assert!(wrong.is_empty(), "{name}: {} wrong\n{}", wrong.len(), wrong.join("\n"));
            });
        }
    });
}

/// A document of few different words, so that each is printed many times, and where each word is in the source: its
/// letters, line, and first and last column.
fn repeated(engine: Engine) -> (String, Vec<(&'static str, Range)>) {
    const WORDS: [(&str, &str); 40] = [
        ("the", "the"),
        ("the", "the"),
        ("the", "the"),
        ("of", "of"),
        ("of", "of"),
        ("and", "and"),
        ("a", "a"),
        ("to", "to"),
        ("in", "in"),
        ("is", "is"),
        ("that", "that"),
        ("for", "for"),
        ("it", "it"),
        ("with", "with"),
        ("as", "as"),
        ("on", "on"),
        ("be", "be"),
        ("this", "this"),
        ("are", "are"),
        ("we", "we"),
        ("model", "model"),
        ("results", "results"),
        ("significant", "significant"),
        ("method", "method"),
        ("distribution", "distribution"),
        ("efficient", "efficient"),
        ("approximation", "approximation"),
        ("resume", r"r\'esum\'e"),
        ("resume", "résumé"),
        ("naive", r#"na\"{\i}ve"#),
        ("Godel", r#"G\"odel"#),
        ("experimental", "experimental"),
        ("international", "international"),
        ("table", "table"),
        ("show", "show"),
        ("from", "from"),
        ("which", "which"),
        ("probability", "probability"),
        ("function", "function"),
        ("characteristic", "characteristic"),
    ];
    let mut tex = String::from("\\documentclass[twocolumn]{article}\n");
    tex += if engine == Engine::PdfLatex { "\\usepackage[utf8]{inputenc}\n" } else { "\\usepackage{fontspec}\n" };
    tex += "\\pagestyle{empty}\n\\begin{document}\n";
    let mut places = Vec::new();
    let mut printed = Printed::new();
    let mut line_of = |tex: &mut String, before: &str, count: u32, after: &str| {
        let line = tex.lines().count() as u32;
        let mut text = String::from(before);
        for index in 0..count {
            let (letters, word) = WORDS[printed.pick(0, 39) as usize];
            text += if index > 0 { " " } else { "" };
            let (open, close) = if printed.pick(0, 11) == 0 { (r"\emph{", "}") } else { ("", "") };
            text += open;
            let start = text.encode_utf16().count() as u32;
            text += word;
            let end = text.encode_utf16().count() as u32;
            places.push((letters, Range::new(Position::new(line, start), Position::new(line, end))));
            text += close;
            text += if printed.pick(0, 14) == 0 { "," } else { "" };
        }
        *tex += &format!("{text}{after}\n");
        printed.pick(0, 9)
    };
    for part in 0..24 {
        line_of(&mut tex, r"\section*{", 3, "}\\label{sec:the}");
        // The source has short lines, or a whole paragraph in one.
        for _ in 0..if part % 2 == 0 { 9 } else { 1 } {
            line_of(&mut tex, "", if part % 2 == 0 { 11 } else { 120 }, "");
        }
        tex += "\n\\begin{itemize}\n";
        for _ in 0..3 {
            line_of(&mut tex, r"\item ", 9, ".");
        }
        tex += "\\end{itemize}\n";
        line_of(&mut tex, "", 25, " % the model of the function");
        tex += "\n";
    }
    (tex + "\\end{document}\n", places)
}

#[test]
#[ignore = "needs TeX and Node"]
fn double_clicks_select_the_printed_word() {
    let web = Path::new(env!("CARGO_MANIFEST_DIR")).join("web-src");
    std::thread::scope(|scope| {
        for (engine, name) in
            [(Engine::PdfLatex, "pdflatex"), (Engine::XeLatex, "xelatex"), (Engine::LuaLatex, "lualatex")]
        {
            let web = &web;
            scope.spawn(move || {
                let (tex, places) = repeated(engine);
                let dir = folder(&format!("repeated-{name}"));
                std::fs::write(dir.join("a.tex"), &tex).unwrap();
                assert!(latexmk(&dir, &compile_args(engine, "a.tex", None)), "{name}");
                let gz = std::fs::read(dir.join("a.synctex.gz")).unwrap();
                let node = Command::new("node").arg(web.join("printed.mjs")).arg(dir.join("a.pdf")).output().unwrap();
                assert!(node.status.success(), "{}", String::from_utf8_lossy(&node.stderr));
                let clicks: Vec<serde_json::Value> = serde_json::from_slice(&node.stdout).unwrap();
                // Printed words come in the order of the source; one that is broken at a line's end comes in two parts.
                let (mut at, mut rest) = (0, places[0].0.to_lowercase());
                let (mut wrong, mut lost) = (Vec::new(), 0);
                for click in &clicks {
                    let number = |key: &str| click[key].as_f64().unwrap();
                    let letters = click["letters"].as_str().unwrap();
                    if rest.is_empty() {
                        at += 1;
                        rest = places[at].0.to_lowercase();
                    }
                    rest = rest.strip_prefix(letters).unwrap_or_else(|| panic!("{name}: {rest}, {click}")).to_owned();
                    let spot = source_at(&gz, number("page") as u32, number("x"), number("y")).unwrap();
                    let place = Click {
                        text: click["text"].as_str().unwrap(),
                        from: number("start") as usize,
                        to: number("end") as usize,
                    };
                    let found = spot.and_then(|spot| find(&tex, spot.line, &place));
                    lost += usize::from(found.is_none());
                    if found != Some(places[at].1) {
                        wrong.push(format!("{letters} at {:?}: {found:?}", places[at].1));
                    }
                }
                println!("{name}: {} clicks, {} wrong, {lost} of them not found", clicks.len(), wrong.len());
                println!("{}", wrong.iter().take(12).cloned().collect::<Vec<_>>().join("\n"));
                assert_eq!(at + 1, places.len());
                assert!(wrong.len() * 200 < clicks.len(), "{name}: {} of {} wrong", wrong.len(), clicks.len());
            });
        }
    });
}

/// What [`Main`](openidea_latex::Main) keeps copies for.
#[test]
#[ignore = "needs TeX"]
fn a_fatal_error_removes_the_link_data() {
    std::thread::scope(|scope| {
        for (engine, name) in
            [(Engine::PdfLatex, "pdflatex"), (Engine::XeLatex, "xelatex"), (Engine::LuaLatex, "lualatex")]
        {
            scope.spawn(move || {
                let dir = folder(&format!("fatal-{name}"));
                let write = |body: &str| {
                    let text =
                        format!("\\documentclass{{article}}\n\\begin{{document}}\nHi\n{body}\n\\end{{document}}\n");
                    std::fs::write(dir.join("a.tex"), text).unwrap();
                };
                write("");
                assert!(latexmk(&dir, &compile_args(engine, "a.tex", None)));
                assert!(dir.join("a.synctex.gz").exists());
                let before = std::fs::read(dir.join("a.pdf")).unwrap();
                write("\\input{gone}");
                assert!(!latexmk(&dir, &compile_args(engine, "a.tex", None)));
                // The PDF is gone or still the one before, whose link data is the kept one.
                assert!(std::fs::read(dir.join("a.pdf")).is_ok_and(|now| now == before) || !dir.join("a.pdf").exists());
                assert!(!dir.join("a.synctex.gz").exists(), "{name}");
            });
        }
    });
}
