//! Which file to compile: the open one, unless there really is a main document.

pub trait Files {
    fn read(&self, path: &str) -> Option<String>;
    /// `.tex` files directly in `dir`, absolute, with `/` separators.
    fn tex_files(&self, dir: &str) -> Vec<String>;
}

/// The file to compile when `open` is shown. `chosen` is the project's "Set as Main File".
pub fn resolve(open: &str, chosen: Option<&str>, project_root: &str, files: &impl Files) -> String {
    let open = normalize(open);
    let root = normalize(project_root);
    let text = files.read(&open).unwrap_or_default();
    if let Some(named) = root_comment(&text) {
        let path = with_tex(&join(folder(&open), named));
        if files.read(&path).is_some() {
            return path;
        }
    }
    if let Some(chosen) = chosen.map(normalize)
        && files.read(&chosen).is_some()
    {
        return chosen;
    }
    if is_document(&text) {
        return open;
    }
    let mut found = Vec::new();
    let mut dir = folder(&open);
    while same(dir, &root) || lower(dir).starts_with(&format!("{}/", lower(&root))) {
        for path in files.tex_files(dir) {
            if files.read(&path).is_some_and(|text| is_document(&text)) && includes(&path, &open, files) {
                found.push(path);
            }
        }
        if same(dir, &root) {
            break;
        }
        dir = folder(dir);
    }
    match found.as_slice() {
        [main] => main.clone(),
        _ => open,
    }
}

/// `tex` with its extension replaced.
pub fn with_extension(tex: &str, extension: &str) -> String {
    let stem = tex.rfind('.').filter(|dot| !tex[*dot..].contains('/')).map_or(tex, |dot| &tex[..dot]);
    format!("{stem}.{extension}")
}

/// `/` separators, without `.` and `..` parts.
pub fn normalize(path: &str) -> String {
    let path = path.replace('\\', "/");
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "." => {}
            ".." if parts.len() > 1 => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    let joined = parts.join("/");
    joined.strip_suffix('/').unwrap_or(&joined).to_owned()
}

/// The folder of a normalized path, without a trailing `/`.
pub fn folder(path: &str) -> &str {
    path.rfind('/').map_or("", |i| &path[..i])
}

/// `path` as seen from `dir`; absolute paths stay as they are.
pub fn join(dir: &str, path: &str) -> String {
    let path = path.replace('\\', "/");
    if path.starts_with('/') || path.get(1..2) == Some(":") {
        normalize(&path)
    } else {
        normalize(&format!("{dir}/{path}"))
    }
}

/// `path` as seen from `root`, or as it is when it lies elsewhere.
pub fn relative(root: &str, path: &str) -> String {
    match path.get(..root.len()).zip(path.get(root.len()..)) {
        Some((start, rest)) if same(start, root) && rest.starts_with('/') => {
            // latexmk refuses `./` in a folder whose name the Windows code page lacks, so it is
            // only there to keep a name from looking like an option.
            let rest = &rest[1..];
            if rest.starts_with('-') { format!("./{rest}") } else { rest.to_owned() }
        }
        _ => path.to_owned(),
    }
}

/// Whether two normalized paths name the same file. Case is ignored: Windows and macOS do too.
pub fn same(a: &str, b: &str) -> bool {
    lower(a) == lower(b)
}

fn lower(path: &str) -> String {
    path.to_lowercase()
}

pub fn with_tex(path: &str) -> String {
    if lower(path).ends_with(".tex") { path.to_owned() } else { format!("{path}.tex") }
}

/// The file named by `% !TeX root = …` in the first lines.
fn root_comment(text: &str) -> Option<&str> {
    text.lines().take(5).find_map(|line| {
        let rest = line.trim_start().strip_prefix('%')?.trim_start();
        let (key, value) = rest.split_once('=')?;
        let key: Vec<String> = key.split_whitespace().map(str::to_lowercase).collect();
        (key == ["!tex", "root"]).then(|| value.trim()).filter(|value| !value.is_empty())
    })
}

fn is_document(text: &str) -> bool {
    text.lines().any(|line| code(line).contains("\\documentclass"))
}

/// `line` up to its comment; `\%` is a percent sign, not a comment.
pub fn code(line: &str) -> &str {
    let mut escaped = false;
    for (i, c) in line.char_indices() {
        if c == '%' && !escaped {
            return &line[..i];
        }
        escaped = c == '\\' && !escaped;
    }
    line
}

/// The document and the files it includes, each once. TeX looks files up from the document's folder, wherever
/// the `\input` stands.
pub fn parts(main: &str, files: &impl Files) -> Vec<String> {
    linked(main, files).into_iter().filter(|(_, exists)| *exists).map(|(path, _)| path).collect()
}

/// Whether `main` pulls in `wanted`, directly or through other files.
fn includes(main: &str, wanted: &str, files: &impl Files) -> bool {
    linked(main, files).iter().skip(1).any(|(path, _)| same(path, wanted))
}

/// `main` and every file it names, directly or through other files, each once, and whether it exists.
fn linked(main: &str, files: &impl Files) -> Vec<(String, bool)> {
    const MOST_FILES: usize = 200;
    let dir = folder(main);
    let mut found = vec![(main.to_owned(), false)];
    let mut next = 0;
    while next < found.len() {
        if let Some(text) = files.read(&found[next].0) {
            found[next].1 = true;
            for name in text.lines().flat_map(|line| included(code(line))) {
                let path = with_tex(&join(dir, &name));
                if found.len() < MOST_FILES && !found.iter().any(|(old, _)| same(old, &path)) {
                    found.push((path, false));
                }
            }
        }
        next += 1;
    }
    found
}

/// The documents among the project's files `tex` that use the bibliography `bib`.
pub fn users(bib: &str, tex: &[String], files: &impl Files) -> Vec<String> {
    let uses = |main: &&String| {
        let names = |part: String| {
            let text = files.read(&part).unwrap_or_default();
            text.lines().any(|line| bibliographies(code(line)).any(|name| same(&join(folder(main), &name), bib)))
        };
        files.read(main).is_some_and(|text| is_document(&text)) && parts(main, files).into_iter().any(names)
    };
    tex.iter().filter(uses).cloned().collect()
}

/// The `.bib` files that one line of code names.
fn bibliographies(line: &str) -> impl Iterator<Item = String> {
    ["\\bibliography", "\\nobibliography", "\\addbibresource"].into_iter().flat_map(move |command| {
        line.match_indices(command).flat_map(move |(at, _)| {
            let rest = line[at + command.len()..].trim_start();
            let options = rest.strip_prefix('[').and_then(|rest| rest.split_once(']'));
            let group = options.map_or(rest, |(_, rest)| rest.trim_start()).strip_prefix('{');
            let names = group.and_then(|group| group.split('}').next()).unwrap_or_default();
            names
                .split(',')
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(|name| if lower(name).ends_with(".bib") { name.to_owned() } else { format!("{name}.bib") })
        })
    })
}

/// The files one line of code includes.
fn included(line: &str) -> Vec<String> {
    let mut names = Vec::new();
    for command in ["\\input", "\\include", "\\subfile"] {
        for (at, _) in line.match_indices(command) {
            let rest = &line[at + command.len()..];
            if rest.starts_with(|c: char| c.is_ascii_alphabetic()) {
                continue; // \inputenc, \includegraphics, …
            }
            let rest = rest.trim_start();
            let name = match rest.strip_prefix('{') {
                Some(group) => group.split('}').next(),
                None => rest.split_whitespace().next(),
            };
            names.extend(name.map(|name| name.trim().trim_matches('"').to_owned()).filter(|name| !name.is_empty()));
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    const DOC: &str = "\\documentclass{article}\n\\begin{document}Hi\\end{document}\n";

    struct Fake(BTreeMap<String, String>);

    impl Files for Fake {
        fn read(&self, path: &str) -> Option<String> {
            self.0.get(path).cloned()
        }
        fn tex_files(&self, dir: &str) -> Vec<String> {
            let inside =
                |p: &&String| p.strip_prefix(dir).and_then(|p| p.strip_prefix('/')).is_some_and(|p| !p.contains('/'));
            self.0.keys().filter(|p| p.ends_with(".tex")).filter(inside).cloned().collect()
        }
    }

    fn files(list: &[(&str, &str)]) -> Fake {
        Fake(list.iter().map(|(p, t)| (format!("C:/p/{p}"), (*t).to_owned())).collect())
    }

    fn check(list: &[(&str, &str)], open: &str, chosen: Option<&str>, expected: &str) {
        assert_eq!(resolve(open, chosen, "C:/p", &files(list)), expected);
    }

    fn main_with(body: &str) -> String {
        format!("\\documentclass{{book}}\n\\begin{{document}}\n{body}\n\\end{{document}}\n")
    }

    #[test]
    fn parts_lists_each_file_once() {
        let main = main_with("\\input{ch/one}\\input{ch/one}\n% \\input{no}\n\\include{two}\\input{gone}");
        let list = [
            ("a.tex", main.as_str()),
            ("ch/one.tex", "\\input{a}\\input{three.tex}"),
            ("two.tex", ""),
            ("three.tex", ""),
        ];
        let found = parts("C:/p/a.tex", &files(&list));
        assert_eq!(found, ["C:/p/a.tex", "C:/p/ch/one.tex", "C:/p/two.tex", "C:/p/three.tex"]);
    }

    #[test]
    fn finds_the_document_of_a_bibliography() {
        let users_of = |text: &str| {
            let main = main_with(text);
            let list = [("doc/main.tex", main.as_str()), ("doc/ch.tex", "\\bibliography{../refs}"), ("other.tex", DOC)];
            let files = files(&list);
            let tex: Vec<String> = files.0.keys().cloned().collect();
            users("C:/p/refs.bib", &tex, &files)
        };
        for text in [
            "\\bibliography{../refs}",
            "\\bibliography{a, ../refs.bib}",
            "\\nobibliography{../Refs}",
            "\\addbibresource{../refs.bib}",
            "\\addbibresource[location=local]{../refs.bib}",
            "x \\input{ch}",
        ] {
            assert_eq!(users_of(text), ["C:/p/doc/main.tex"], "{text}");
        }
        for text in [
            "",
            "\\bibliography{refs}",
            "% \\bibliography{../refs}",
            "\\bibliography{../refs2}",
            "\\bibliographystyle{../refs}",
            "\\bibliography",
        ] {
            assert!(users_of(text).is_empty(), "{text}");
        }
    }

    #[test]
    fn no_main_compiles_itself() {
        check(&[("abc.tex", DOC), ("main.tex", DOC)], "C:/p/abc.tex", None, "C:/p/abc.tex");
    }

    #[test]
    fn a_document_is_itself_even_when_included() {
        check(&[("abc.tex", DOC), ("main.tex", &main_with("\\input{abc}"))], "C:/p/abc.tex", None, "C:/p/abc.tex");
    }

    #[test]
    fn no_documentclass_is_still_itself_next_to_an_unrelated_main() {
        check(&[("abc.tex", "text"), ("main.tex", DOC)], "C:/p/abc.tex", None, "C:/p/abc.tex");
    }

    #[test]
    fn root_comment_wins_over_the_chosen_file() {
        let list = [("ch/one.tex", "% !TeX root = ../main.tex\ntext"), ("main.tex", DOC), ("other.tex", DOC)];
        check(&list, "C:/p/ch/one.tex", Some("C:/p/other.tex"), "C:/p/main.tex");
        let lower = [("ch/one.tex", "\n%!TEX ROOT=../main\ntext"), ("main.tex", DOC)];
        check(&lower, "C:/p/ch/one.tex", None, "C:/p/main.tex");
    }

    #[test]
    fn root_comment_counts_only_at_the_top() {
        let late = "1\n2\n3\n4\n5\n% !TeX root = main.tex\n";
        check(&[("abc.tex", late), ("main.tex", DOC)], "C:/p/abc.tex", None, "C:/p/abc.tex");
    }

    #[test]
    fn root_comment_to_a_missing_file_falls_through() {
        let list = [("one.tex", "% !TeX root = gone.tex\n"), ("main.tex", DOC)];
        check(&list, "C:/p/one.tex", Some("C:/p/main.tex"), "C:/p/main.tex");
        check(&list, "C:/p/one.tex", None, "C:/p/one.tex");
    }

    #[test]
    fn chosen_wins_over_documentclass() {
        check(&[("abc.tex", DOC), ("main.tex", DOC)], "C:/p/abc.tex", Some("C:/p/main.tex"), "C:/p/main.tex");
    }

    #[test]
    fn a_chosen_file_that_was_deleted_is_ignored() {
        check(&[("abc.tex", DOC)], "C:/p/abc.tex", Some("C:/p/gone.tex"), "C:/p/abc.tex");
    }

    #[test]
    fn a_chapter_compiles_the_document_that_includes_it() {
        for include in
            ["\\include{ch/one}", "\\input{ch/one.tex}", "\\input ch/one\n", "\\subfile{ ch/one }", "\\input{./ch/one}"]
        {
            check(
                &[("ch/one.tex", "text"), ("main.tex", &main_with(include))],
                "C:/p/ch/one.tex",
                None,
                "C:/p/main.tex",
            );
        }
    }

    #[test]
    fn a_chapter_included_through_another_file() {
        let list =
            [("ch/one.tex", "text"), ("parts.tex", "\\input{ch/one}"), ("main.tex", &main_with("\\input{parts}"))];
        check(&list, "C:/p/ch/one.tex", None, "C:/p/main.tex");
    }

    #[test]
    fn two_documents_including_it_is_ambiguous() {
        let main = main_with("\\input{one}");
        check(&[("one.tex", "text"), ("a.tex", &main), ("b.tex", &main)], "C:/p/one.tex", None, "C:/p/one.tex");
    }

    #[test]
    fn comments_do_not_count() {
        check(&[("abc.tex", "x"), ("main.tex", &main_with("% \\input{abc}"))], "C:/p/abc.tex", None, "C:/p/abc.tex");
        check(
            &[("abc.tex", "x"), ("main.tex", &main_with("50\\%\\input{abc}"))],
            "C:/p/abc.tex",
            None,
            "C:/p/main.tex",
        );
        check(
            &[("abc.tex", "% \\documentclass{x}"), ("main.tex", &main_with("\\input{abc}"))],
            "C:/p/abc.tex",
            None,
            "C:/p/main.tex",
        );
    }

    #[test]
    fn similar_commands_do_not_count() {
        check(&[("abc.tex", "x"), ("main.tex", &main_with("\\inputenc{abc}"))], "C:/p/abc.tex", None, "C:/p/abc.tex");
    }

    #[test]
    fn an_include_loop_ends() {
        let list = [
            ("one.tex", "x"),
            ("a.tex", "\\input{b}"),
            ("b.tex", "\\input{a}"),
            ("main.tex", &main_with("\\input{a}")),
        ];
        check(&list, "C:/p/one.tex", None, "C:/p/one.tex");
    }

    #[test]
    fn stops_at_the_project_root() {
        let mut f = files(&[("sub/one.tex", "x")]);
        f.0.insert("C:/main.tex".into(), main_with("\\input{p/sub/one}"));
        assert_eq!(resolve("C:/p/sub/one.tex", None, "C:/p", &f), "C:/p/sub/one.tex");
    }

    #[test]
    fn windows_paths_with_spaces_and_accents() {
        let f = files(&[("Luận văn/abc.tex", "x"), ("Luận văn/main.tex", &main_with("\\input{abc}"))]);
        assert_eq!(resolve("C:\\p\\Luận văn\\abc.tex", None, "C:\\p", &f), "C:/p/Luận văn/main.tex");
        assert_eq!(resolve("C:\\p\\Luận văn\\new.tex", None, "C:\\p", &f), "C:/p/Luận văn/new.tex");
    }

    #[test]
    fn letter_case_does_not_matter() {
        check(
            &[("ch/one.tex", "x"), ("main.tex", &main_with("\\input{Ch/One}"))],
            "C:/p/ch/one.tex",
            None,
            "C:/p/main.tex",
        );
    }

    #[test]
    fn relative_paths_leave_out_the_project_folder() {
        assert_eq!(relative("C:/Luận văn", "C:/Luận văn/ch/a b.tex"), "ch/a b.tex");
        assert_eq!(relative("C:/p", "c:/P/-a.tex"), "./-a.tex");
        assert_eq!(relative("C:/p", "C:/pq/a.tex"), "C:/pq/a.tex");
        assert_eq!(relative("C:/p", "D:/a.tex"), "D:/a.tex");
    }

    #[test]
    fn pdf_has_the_same_name() {
        assert_eq!(with_extension("C:/p/my abc.v2.tex", "pdf"), "C:/p/my abc.v2.pdf");
        assert_eq!(with_extension("C:/p/ABC.TEX", "pdf"), "C:/p/ABC.pdf");
    }
}
