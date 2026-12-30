//! Commands and hints for the open `.bib` file.

use crate::target::{self, normalize};
use crate::{ProjectFiles, arxiv, file_name, has_extension, native, plain};
use openidea_plugin::host::{self, TextEditor};
use openidea_plugin::text::position;
use openidea_plugin::{
    Error, HttpRequest, HttpResponse, Invocation, LogLevel, NotificationAction, NotificationLevel, ProgramState, Range,
    TextEdit,
};
use std::collections::BTreeMap;

const ALLOW: &str = "Allow the plugin to connect to arxiv.org and to edit the open file first.";
const NO_ANSWER_MS: u32 = 10_000;
/// The key of when each `.bib` file was last told about, and how long that counts. OpenIDEA unloads an idle plugin,
/// so memory would forget it too soon.
const TOLD: &str = "bib-told";
const TOLD_SECONDS: u64 = 12 * 60 * 60;

/// The command `add-arxiv`: asks for a paper and adds it to the open `.bib` file.
pub fn add(ctx: &Invocation) -> Result<Option<String>, Error> {
    let editor = ctx.editor().filter(|editor| has_extension(&editor.path(), &["bib"]));
    let editor = editor.ok_or("Open a .bib file first.")?;
    match ask(&editor) {
        // Said with a button, as the user can't tell which setting is meant.
        Err(Error::Denied(_)) => {
            let button = NotificationAction::new("Open Permissions", "permissions");
            host::notify_with_actions(NotificationLevel::Warning, "LaTeX Live Preview", ALLOW, &[button])?;
            Ok(None)
        }
        other => other,
    }
}

fn ask(editor: &TextEditor) -> Result<Option<String>, Error> {
    // Changes nothing, but tells now what is not allowed, not after the user looked for the number.
    let version = editor.document()?.version;
    if let Err(error @ Error::Denied(_)) = editor.apply_edits(version, &[]) {
        return Err(error);
    }
    let Some(input) = host::input("arXiv link or number, for example 1706.03762", None)? else { return Ok(None) };
    let number = arxiv::number(&input).ok_or("That is not an arXiv link or number. Example: 1706.03762")?;
    if let Some(message) = go_to(editor, &editor.document()?.text, &number)? {
        return Ok(Some(message));
    }
    let request = HttpRequest {
        timeout_ms: Some(NO_ANSWER_MS),
        ..HttpRequest::get(&format!("https://arxiv.org/bibtex/{number}"))
    };
    let response = {
        let _task = host::begin_task("Asking arXiv for the reference", false);
        host::fetch(&request)
    };
    match response {
        Ok(HttpResponse { status: 200, body, .. }) => put(editor, &number, &String::from_utf8_lossy(&body)),
        Ok(HttpResponse { status: 400 | 404, .. }) => Err(format!("arXiv has no paper {number}.").into()),
        Ok(_) => Err(nothing(&number)),
        Err(error @ Error::Denied(_)) => Err(error),
        Err(error) => {
            host::log(LogLevel::Warn, &format!("arXiv: {}", plain(&error)));
            Err("arXiv could not be reached. Try again later.".into())
        }
    }
}

fn nothing(number: &str) -> Error {
    format!("arXiv did not send a reference for {number}.").into()
}

/// Goes to the paper when `text` has it.
fn go_to(editor: &TextEditor, text: &str, number: &str) -> Result<Option<String>, Error> {
    let Some(key) = arxiv::find(text, number) else { return Ok(None) };
    select(editor, text, &key)?;
    Ok(Some(format!("This paper is already here as {}.", &text[key])))
}

fn select(editor: &TextEditor, text: &str, place: &std::ops::Range<usize>) -> Result<(), Error> {
    let range = Range::new(position(text, place.start), position(text, place.end));
    editor.set_selections(&[range])?;
    editor.reveal(range)
}

/// Adds the reference in arXiv's `answer` at the end of the file as it is now.
fn put(editor: &TextEditor, number: &str, answer: &str) -> Result<Option<String>, Error> {
    const TRIES: usize = 3;
    for _ in 0..TRIES {
        let document = editor.document()?;
        let text = document.text;
        if let Some(message) = go_to(editor, &text, number)? {
            return Ok(Some(message));
        }
        let mut entry = arxiv::entry(answer, number, &text).ok_or_else(|| nothing(number))?;
        let line_end = if text.contains("\r\n") { "\r\n" } else { "\n" };
        if line_end != "\n" {
            entry = entry.lines().collect::<Vec<_>>().join(line_end);
        }
        let end = text.trim_end().len();
        let gap = if end == 0 { String::new() } else { line_end.repeat(2) };
        let added = format!("{gap}{entry}{line_end}");
        let range = Range::new(position(&text, end), position(&text, text.len()));
        match editor.apply_edits(document.version, &[TextEdit { range, text: added.clone() }]) {
            // The user typed in between.
            Err(Error::Stale) => continue,
            result => result?,
        };
        let now = format!("{}{added}", &text[..end]);
        if let Some(key) = arxiv::find(&now, number) {
            select(editor, &now, &key)?;
        }
        return Ok(None);
    }
    Err("The file changed while the reference was added. Try again.".into())
}

/// Says that the `.bib` file `path` is open without its document, as TexLab then knows no citations. `now` is in
/// seconds.
pub fn notice(path: &str, now: u64) {
    let Some(project) = host::project_of(path) else { return };
    // Without this permission it can't be known.
    let Ok(open) = host::open_editors() else { return };
    let without_texlab =
        !matches!(host::program_state("texlab", Some(&project)), Ok(state) if state != ProgramState::NotGranted);
    if without_texlab || open.iter().any(|editor| has_extension(&editor.path, &["tex", "ltx"])) || !may_tell(path, now)
    {
        return;
    }
    let path = normalize(path);
    let documents = ProjectFiles::new(&project).map(|files| target::users(&path, &files.tex, &files));
    let button = match documents.unwrap_or_default().as_slice() {
        [document] => {
            let open = NotificationAction::new(format!("Open {}", file_name(document)), "open-document");
            Some(open.argument(native(&project.root().unwrap_or_default(), document)))
        }
        _ => None,
    };
    let text = format!(
        "Open the document that uses {} too. Until then its entries look unused, and renaming a key does not change \
         your citations.",
        file_name(&path)
    );
    let buttons: Vec<_> = button.into_iter().collect();
    if let Err(error) = host::notify_with_actions(NotificationLevel::Info, "LaTeX Live Preview", &text, &buttons) {
        host::log(LogLevel::Warn, &format!("could not show a notice: {error}"));
    }
}

/// Whether `path` was not told about recently. From now on it was.
fn may_tell(path: &str, now: u64) -> bool {
    let stored = host::storage::get(TOLD).ok().flatten();
    let mut told: BTreeMap<String, u64> = stored.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
    told.retain(|_, time| now.saturating_sub(*time) < TOLD_SECONDS);
    let is_new = told.insert(normalize(path).to_lowercase(), now).is_none();
    if is_new {
        let _ = host::storage::set(TOLD, &serde_json::to_string(&told).unwrap_or_default());
    }
    is_new
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arxiv::tests::ATTENTION;
    use openidea_plugin::Position;
    use openidea_plugin::mock::MockHost;

    const BIB: &str = "/project/refs.bib";
    const ALL: [&str; 7] =
        ["project.read", "events", "storage", "process:texlab", "net:arxiv.org", "editor.read", "editor.write"];

    fn ide(text: &str, status: u16, answer: &str) -> MockHost {
        let mock = MockHost::install().with_capabilities(&ALL);
        mock.open_editor(BIB, "bibtex", text, &[]);
        let body = answer.as_bytes().to_vec();
        mock.on_fetch(move |_| Ok(HttpResponse { status, body: body.clone(), ..HttpResponse::default() }));
        mock
    }

    fn add_to(mock: &MockHost, input: &str) -> Result<Option<String>, String> {
        mock.answer_next_prompt(Some(&[input]));
        add(&mock.invocation()).map_err(|error| plain(&error))
    }

    fn selected(mock: &MockHost) -> String {
        let text = mock.editor_text();
        let at = |place: Position| openidea_plugin::text::offset(&text, place).unwrap();
        let range = mock.invocation().editor().unwrap().selections().unwrap()[0];
        text[at(range.start)..at(range.end)].to_owned()
    }

    #[test]
    fn adds_after_an_empty_line() {
        let entry = ATTENTION.trim();
        for (before, start) in [
            ("", ""),
            ("\n\n", ""),
            ("@misc{a}", "@misc{a}\n\n"),
            ("@misc{a}\n", "@misc{a}\n\n"),
            ("@misc{a}\n\n\n", "@misc{a}\n\n"),
            ("@misc{a, title={é}}\n% end", "@misc{a, title={é}}\n% end\n\n"),
        ] {
            let mock = ide(before, 200, ATTENTION);
            assert_eq!(add_to(&mock, "1706.03762"), Ok(None));
            assert_eq!(mock.editor_text(), format!("{start}{entry}\n"));
            assert_eq!(selected(&mock), "vaswani2023attentionneed");
            assert_eq!((mock.editor_version(), mock.revealed_ranges().len()), (2, 1));
        }
        let mock = ide("@misc{a}\r\n", 200, ATTENTION);
        add_to(&mock, "1706.03762").unwrap();
        assert_eq!(mock.editor_text(), format!("@misc{{a}}\r\n\r\n{}\r\n", entry.replace('\n', "\r\n")));
    }

    #[test]
    fn asks_only_for_the_number() {
        let mock = ide("", 200, ATTENTION);
        add_to(&mock, "https://arxiv.org/pdf/1706.03762v5.pdf?x=1").unwrap();
        let requests = mock.requests();
        assert_eq!((requests.len(), requests[0].url.as_str()), (1, "https://arxiv.org/bibtex/1706.03762v5"));
        assert_eq!((requests[0].method.as_str(), requests[0].timeout_ms), ("GET", Some(10_000)));
        assert!(requests[0].headers.is_empty() && requests[0].body.is_none());
    }

    #[test]
    fn goes_to_a_paper_that_is_there() {
        let text = "@misc{x}\n@article{mine, eprint = {1706.03762v1}}\n";
        let mock = ide(text, 200, ATTENTION);
        assert_eq!(add_to(&mock, "1706.03762v5"), Ok(Some("This paper is already here as mine.".into())));
        assert_eq!((selected(&mock).as_str(), mock.editor_text().as_str()), ("mine", text));
        assert!(mock.requests().is_empty() && mock.revealed_ranges().len() == 1);
    }

    #[test]
    fn typing_meanwhile_is_kept() {
        let mock = ide("@misc{a}\n", 200, ATTENTION);
        let ctx = mock.invocation();
        let editor = ctx.editor().unwrap();
        mock.type_in_editor("@misc{typed}\n");
        put(&editor, "1706.03762", ATTENTION).unwrap();
        assert!(mock.editor_text().starts_with("@misc{a}\n@misc{typed}\n\n@misc{vaswani"));
        // The same paper, added by hand while arXiv answered.
        let message = put(&editor, "1706.03762", ATTENTION).unwrap().unwrap();
        assert!(message.starts_with("This paper is already here"));
    }

    #[test]
    fn each_failure_has_its_message() {
        let nothing = "arXiv did not send a reference for 1706.03762.";
        for (status, answer, input, wanted) in [
            (200, ATTENTION, "hello", "That is not an arXiv link or number. Example: 1706.03762"),
            (400, "{'reason': 'bad_id'}", "9912.99999", "arXiv has no paper 9912.99999."),
            (404, "", "1706.03762", "arXiv has no paper 1706.03762."),
            (500, "", "1706.03762", nothing),
            (200, "<html></html>", "1706.03762", nothing),
        ] {
            let mock = ide("@misc{a}", status, answer);
            assert_eq!(add_to(&mock, input), Err(wanted.into()));
            assert_eq!(mock.editor_text(), "@misc{a}");
        }
        let mock = ide("", 200, "");
        mock.on_fetch(|_| Err(Error::Failed("timed out".into())));
        assert_eq!(add_to(&mock, "1706.03762"), Err("arXiv could not be reached. Try again later.".into()));
    }

    #[test]
    fn a_refused_permission_offers_the_settings() {
        for refused in ["net:arxiv.org", "editor.read", "editor.write"] {
            let granted: Vec<&str> = ALL.into_iter().filter(|capability| *capability != refused).collect();
            let mock = ide("@misc{a}", 200, ATTENTION).with_capabilities(&granted);
            assert_eq!(add_to(&mock, "1706.03762"), Ok(None));
            let told = mock.notifications_with_actions();
            assert_eq!(told.len(), 1, "{refused}");
            let body = "Allow the plugin to connect to arxiv.org and to edit the open file first.";
            assert_eq!(
                (told[0].notification.body.as_str(), told[0].actions[0].command.as_str()),
                (body, "permissions")
            );
            assert!(mock.requests().is_empty());
            assert_eq!(mock.editor_text(), "@misc{a}");
        }
    }

    #[test]
    fn cancelling_does_nothing() {
        let mock = ide("@misc{a}", 200, ATTENTION);
        mock.answer_next_prompt(None);
        assert!(add(&mock.invocation()).unwrap().is_none());
        assert_eq!((mock.editor_version(), mock.requests().len(), mock.notifications().len()), (1, 0, 0));
        mock.open_editor("/project/a.tex", "latex", "", &[]);
        assert_eq!(add_to(&mock, "1706.03762"), Err("Open a .bib file first.".into()));
    }

    const DOC: &str = "\\documentclass{article}\n\\bibliography{refs}\n";

    /// `refs.bib` is open, and the project has these documents that use it.
    fn alone(documents: &[&str]) -> MockHost {
        let mock = ide("", 200, "");
        for path in documents {
            mock.add_file(path, DOC);
            mock.add_file_bytes(path, DOC.as_bytes());
        }
        mock
    }

    #[test]
    fn says_to_open_the_document() {
        let mock = alone(&["/project/main.tex"]);
        notice(BIB, 0);
        let told = mock.notifications_with_actions();
        assert_eq!(
            told[0].notification.body,
            "Open the document that uses refs.bib too. Until then its entries look unused, and renaming a key does \
             not change your citations."
        );
        let button = NotificationAction::new("Open main.tex", "open-document").argument("/project/main.tex");
        assert_eq!(told[0].actions, [button]);
    }

    #[test]
    fn no_button_for_two_documents() {
        for documents in [&["/project/a.tex", "/project/b.tex"][..], &[]] {
            let mock = alone(documents);
            notice(BIB, 0);
            assert_eq!(mock.notifications().len(), 1);
            assert!(mock.notifications_with_actions().iter().all(|told| told.actions.is_empty()));
        }
    }

    #[test]
    fn quiet_when_it_does_not_apply() {
        let mock = alone(&[]);
        mock.open_editor("/project/main.tex", "latex", DOC, &[]);
        notice(BIB, 0);
        let refused = |capability: &str| {
            let granted: Vec<&str> = ALL.into_iter().filter(|one| *one != capability).collect();
            alone(&[]).with_capabilities(&granted)
        };
        assert!(mock.notifications().is_empty());
        for capability in ["process:texlab", "editor.read"] {
            let mock = refused(capability);
            notice(BIB, 0);
            assert!(mock.notifications().is_empty(), "{capability}");
        }
    }

    #[test]
    fn told_once() {
        let mock = alone(&[]);
        let hour = 60 * 60;
        for (path, now, count) in
            [(BIB, 0, 1), (BIB, hour, 1), ("/project/b.bib", hour, 2), (BIB, 11 * hour, 2), (BIB, 13 * hour, 3)]
        {
            notice(path, now);
            assert_eq!(mock.notifications().len(), count);
        }
    }
}
