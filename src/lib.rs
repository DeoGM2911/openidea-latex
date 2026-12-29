//! LaTeX Live Preview: compiles with the installed `latexmk` and shows the PDF beside the source.

pub mod jobs;
pub mod latexmk;
pub mod pdf;
pub mod target;

use jobs::{Ask, Jobs};
use latexmk::{Engine, Problem};
use openidea_plugin::host::{self, Child, Command, Task};
use openidea_plugin::views::{View, ViewEvent, Viewport, Views};
use openidea_plugin::{
    Context, Diagnostic, Error, Event, EventKind, Invocation, LogLevel, Plugin, Position, ProgramState, Project, Range,
    Severity, register_plugin,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use target::{folder, normalize, pdf_path, relative, same, with_extension};

const VIEW: &str = "preview";
const PROGRAM: &str = "latexmk";
const POLL: &str = "poll";
const POLL_MS: u32 = 250;
/// How much of latexmk's output is kept, for failures that leave no error in the log.
const TAIL_BYTES: usize = 4096;
/// The largest file OpenIDEA lets a plugin read.
const MOST_PDF_BYTES: u64 = 16 << 20;

#[derive(Default)]
pub struct Main {
    jobs: Jobs<Run>,
    /// How each document's last compile ended.
    outcomes: BTreeMap<String, Outcome>,
    /// Page, scroll position and zoom by PDF: the IDE rebuilds a preview on every tab switch.
    views: BTreeMap<String, Value>,
    /// Numbers the saves, so that several previews reporting one save compile once.
    save: u64,
    saved_in: Option<String>,
    started: u64,
}

/// A running latexmk.
struct Run {
    child: Child,
    id: String,
    /// Shows the compile in the IDE and keeps an idle plugin, and so its process, alive.
    _task: Option<Task>,
    tail: String,
}

#[derive(Default)]
struct Outcome {
    failed: bool,
    problems: Vec<Problem>,
    message: Option<String>,
}

/// The document a preview or command is about.
struct Document {
    project: Project,
    root: String,
    target: String,
}

impl Document {
    fn of(ctx: &Invocation) -> Result<Self, Error> {
        let open = open_tex(ctx)?;
        let project = ctx.project().ok_or("Open a project first.")?;
        let root = project.root()?;
        let files = ProjectFiles::new(&project)?;
        let target = target::resolve(&open, chosen_main(&root)?.as_deref(), &root, &files);
        Ok(Self { root, target, project })
    }
}

fn open_tex(ctx: &Invocation) -> Result<String, Error> {
    let path = ctx.editor().map(|editor| editor.path()).unwrap_or_default();
    if has_extension(&path, &["tex"]) { Ok(path) } else { Err("Open a .tex file first.".into()) }
}

impl Plugin for Main {
    fn activate(&mut self, _ctx: &Context) -> Result<(), Error> {
        host::subscribe(EventKind::FileSaved)?;
        host::subscribe(EventKind::ProjectClosed)
    }

    fn run_command(&mut self, id: &str, ctx: &Invocation, _arg: Option<&str>) -> Result<Option<String>, Error> {
        match id {
            "compile" => self.compile(&Document::of(ctx)?, None),
            "stop" => {
                let target = Document::of(ctx)?.target;
                self.stop(&target);
            }
            "set-main" => {
                let path = open_tex(ctx)?;
                let root = ctx.project().ok_or("Open a project first.")?.root()?;
                host::storage::set(&main_key(&root), &normalize(&path))?;
                post(&json!({"op": "changed"}));
                let name = file_name(&path);
                return Ok(Some(format!("{name} is now this project's main LaTeX file.")));
            }
            "clear-main" => {
                let root = ctx.project().ok_or("Open a project first.")?.root()?;
                host::storage::delete(&main_key(&root))?;
                post(&json!({"op": "changed"}));
                return Ok(Some("Each LaTeX file compiles to its own PDF again.".into()));
            }
            "clean" => {
                let document = Document::of(ctx)?;
                if self.jobs.is_active(&document.target) {
                    return Err("Wait for the compile to end first.".into());
                }
                ready(&document.project, true)?;
                let _task = host::begin_task("Cleaning LaTeX helper files", false);
                let run = document.project.run_process(
                    PROGRAM,
                    &latexmk::clean_args(&relative(&normalize(&document.root), &document.target)),
                    None,
                )?;
                if run.status != Some(0) {
                    return Err(format!("latexmk could not clean up: {}", run.stderr.trim()).into());
                }
                return Ok(Some(format!("Removed the helper files of {}.", file_name(&document.target))));
            }
            _ => return Err(format!("unknown command {id}").into()),
        }
        Ok(None)
    }

    fn handle_events(&mut self, events: &[Event], _ctx: &Invocation) {
        for event in events {
            match event {
                Event::Timer(id) if id == POLL => self.poll(),
                Event::FileSaved(path) if has_extension(path, &["tex", "bib", "sty", "cls"]) => {
                    self.save += 1;
                    self.saved_in = host::project_of(path).and_then(|project| project.root().ok());
                    // Only pages on screen answer, so hidden documents are not compiled.
                    post(&json!({"op": "saved", "seq": self.save}));
                }
                Event::ProjectClosed(root) => {
                    let inside = format!("{}/", normalize(root).to_lowercase());
                    self.stop_where(|target, _| target.to_lowercase().starts_with(&inside));
                }
                Event::Other { kind, data } if kind == "task-cancelled" => {
                    let id: String = serde_json::from_str(data).unwrap_or_default();
                    self.stop_where(|_, run| run.id == id);
                }
                _ => {}
            }
        }
    }
}

impl Views for Main {
    // The editor is a web page; nothing is drawn from here.
    fn render(&mut self, _: &str, _: Option<Viewport>, _: &Invocation) -> Result<View, Error> {
        Ok(View::message("LaTeX Live Preview"))
    }

    fn handle(&mut self, view: &str, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        let ViewEvent::Message(message) = event else { return Ok(()) };
        if view != VIEW {
            return Ok(());
        }
        let request: Value = serde_json::from_str(&message).map_err(|e| e.to_string())?;
        let text = |key: &str| request[key].as_str().ok_or_else(|| format!("the preview sent no {key}"));
        match text("op")? {
            "goto" => {
                let line = request["line"].as_u64().unwrap_or(1).saturating_sub(1);
                return host::open_location(text("file")?, u32::try_from(line).unwrap_or(0), 0);
            }
            "view" => {
                self.views.insert(normalize(text("pdf")?), request["view"].clone());
                return Ok(());
            }
            "load" => return send_pdf(ctx, text("pdf")?, &request["from"]),
            "tab" => {
                let root = ctx.project().ok_or("Open a project first.")?.root()?;
                return host::open_editor(&native(&root, text("pdf")?), None);
            }
            _ => {}
        }
        let document = Document::of(ctx)?;
        match text("op")? {
            "open" => {}
            "compile" => self.compile(&document, None),
            "stop" => self.stop(&document.target),
            "saved" => {
                let here =
                    self.saved_in.as_ref().is_some_and(|root| same(&normalize(root), &normalize(&document.root)));
                if here && host::setting_bool("compileOnSave").unwrap_or(true) {
                    self.compile(&document, request["seq"].as_u64());
                }
            }
            op => return Err(format!("unknown message from the preview: {op}").into()),
        }
        // The page may now belong to another document, so it always gets its own answer.
        let mut state = self.state(&document.project, &document.target);
        state["to"] = request["from"].clone();
        post(&state);
        Ok(())
    }
}

register_plugin!(Main, views);

impl Main {
    /// Compiles now, or once more after the running compile. `save` is `None` when the user asked.
    fn compile(&mut self, document: &Document, save: Option<u64>) {
        if self.jobs.request(&document.target, save) == Ask::Start {
            self.start(&document.project, &document.target, save.is_none());
        }
    }

    fn start(&mut self, project: &Project, target: &str, asked: bool) {
        match self.launch(project, target, asked) {
            Ok(run) => self.jobs.started(target, run),
            Err(error) => {
                self.jobs.finished(target);
                let outcome = Outcome { failed: true, message: Some(plain(&error)), ..Outcome::default() };
                self.outcomes.insert(target.to_owned(), outcome);
            }
        }
        post(&self.state(project, target));
    }

    fn launch(&mut self, project: &Project, target: &str, asked: bool) -> Result<Run, Error> {
        ready(project, asked)?;
        let root = normalize(&project.root()?);
        let dir = folder(target);
        let rc = [".latexmkrc", "latexmkrc"]
            .iter()
            .map(|name| format!("{dir}/{name}"))
            .find(|rc| !same(dir, &root) && project.exists(rc).unwrap_or(false))
            .map(|rc| relative(&root, &rc));
        // latexmk starts in the project folder. Leaving that out of the path lets its name have any letters.
        let args = latexmk::compile_args(engine(), &relative(&root, target), rc.as_deref());
        let child = host::start(&Command::new(PROGRAM).args(args).env(latexmk::ENV.0, latexmk::ENV.1), Some(project))?;
        host::schedule(POLL, POLL_MS)?;
        self.started += 1;
        let id = format!("compile-{}", self.started);
        // The IDE shows at most four; a fifth compile runs without one.
        let task = host::begin_detached_task(&id, &format!("Compiling {}", file_name(target))).ok();
        Ok(Run { child, id, _task: task, tail: String::new() })
    }

    /// Reads what the running compiles printed, and finishes those that ended.
    fn poll(&mut self) {
        let mut ended = Vec::new();
        for (target, run) in self.jobs.running() {
            match run.child.poll(1 << 20) {
                Ok(chunk) => {
                    run.tail.push_str(&chunk.stdout);
                    run.tail.push_str(&chunk.stderr);
                    run.tail = last_bytes(&run.tail, TAIL_BYTES).to_owned();
                    if let Some(status) = chunk.status {
                        ended.push((target.to_owned(), status == 0, std::mem::take(&mut run.tail)));
                    }
                }
                Err(error) => ended.push((target.to_owned(), false, plain(&error))),
            }
        }
        for (target, ok, output) in ended {
            self.finish(&target, ok, &output);
        }
        if self.jobs.running().next().is_some()
            && let Err(error) = host::schedule(POLL, POLL_MS)
        {
            host::log(LogLevel::Error, &format!("could not watch the compile: {error}"));
        }
    }

    fn finish(&mut self, target: &str, ok: bool, output: &str) {
        let again = self.jobs.finished(target);
        let Some(project) = host::project_of(target) else { return };
        let problems = if ok {
            Vec::new()
        } else {
            let log = project.read_bytes(&with_extension(target, "log")).unwrap_or_default();
            latexmk::parse_log(&log, folder(target))
        };
        let message = (!ok && problems.is_empty()).then(|| latexmk::explain_output(output));
        publish(&project, target, &problems);
        self.outcomes.insert(target.to_owned(), Outcome { failed: !ok, problems, message });
        if again && self.jobs.request(target, None) == Ask::Start {
            // Nobody pressed Compile just now, so this must not open a prompt.
            self.start(&project, target, false);
        } else {
            post(&self.state(&project, target));
        }
    }

    fn stop(&mut self, target: &str) {
        self.stop_where(|running, _| running == target);
    }

    fn stop_where(&mut self, matches: impl Fn(&str, &Run) -> bool) {
        let targets: Vec<String> = self
            .jobs
            .running()
            .filter(|(target, run)| matches(target, run))
            .map(|(target, _)| target.to_owned())
            .collect();
        for target in targets {
            if let Some(run) = self.jobs.stop(&target)
                && let Err(error) = run.child.kill()
            {
                host::log(LogLevel::Warn, &format!("could not stop latexmk: {error}"));
            }
            if let Some(project) = host::project_of(&target) {
                post(&self.state(&project, &target));
            }
        }
    }

    /// What a preview of `target` shows.
    fn state(&self, project: &Project, target: &str) -> Value {
        let pdf = pdf_path(target);
        let outcome = self.outcomes.get(target);
        let status = match outcome {
            _ if self.jobs.is_active(target) => "running",
            Some(outcome) if outcome.failed => "failed",
            Some(_) => "done",
            None => "idle",
        };
        json!({
            "op": "state",
            "target": target,
            "pdf": pdf,
            "hasPdf": project.exists(&pdf).unwrap_or(false),
            "status": status,
            "problems": outcome.map_or(&[][..], |outcome| &outcome.problems),
            "message": outcome.and_then(|outcome| outcome.message.as_deref()),
            "view": self.views.get(&pdf),
        })
    }
}

/// Makes sure latexmk may run. Only `asked`, a click or command, may open the approval prompt.
fn ready(project: &Project, asked: bool) -> Result<(), Error> {
    let state = match host::program_state(PROGRAM, Some(project))? {
        ProgramState::NotApproved if asked => host::approve_program(PROGRAM).map_err(|error| match error {
            Error::NotFound(_) => {
                "latexmk was not found. Install TeX Live or MiKTeX, restart OpenIDEA, then press Compile.".into()
            }
            Error::Cancelled => "latexmk was not approved. Press Compile to be asked again.".into(),
            other => other,
        })?,
        state => state,
    };
    match state {
        ProgramState::Ready => Ok(()),
        ProgramState::NotApproved => Err("OpenIDEA needs your approval to run latexmk. Press Compile.".into()),
        ProgramState::Changed => {
            Err("latexmk changed since you approved it. Approve the new file in Settings › Plugins.".into())
        }
        ProgramState::NotGranted => Err("Allow this plugin to run latexmk in Settings › Plugins.".into()),
    }
}

fn engine() -> Engine {
    match host::setting_string("engine").as_deref() {
        Some("xelatex") => Engine::XeLatex,
        Some("lualatex") => Engine::LuaLatex,
        _ => Engine::PdfLatex,
    }
}

/// Shows `problems` in the editor and Problems view, and removes those of the document's last compile.
fn publish(project: &Project, target: &str, problems: &[Problem]) {
    let mut by_file: BTreeMap<&str, Vec<Diagnostic>> = BTreeMap::new();
    for problem in problems {
        if let (Some(file), Some(line)) = (&problem.file, problem.line) {
            let line = line.saturating_sub(1);
            let text = project.read_bytes(file).unwrap_or_default();
            let text = String::from_utf8_lossy(&text);
            let text = text.lines().nth(line as usize).unwrap_or_default();
            let width = |text: &str| text.encode_utf16().count() as u32;
            let start = width(text) - width(text.trim_start());
            let range = Range::new(Position::new(line, start), Position::new(line, width(text.trim_end()).max(start)));
            let mut diagnostic = Diagnostic::new(range, Severity::Error, problem.message.clone());
            diagnostic.source = Some("LaTeX".into());
            by_file.entry(file).or_default().push(diagnostic);
        }
    }
    // Kept in storage: the plugin may have been unloaded since the last compile.
    let key = format!("problems:{target}");
    let before = host::storage::get(&key).ok().flatten().unwrap_or_default();
    let files: BTreeSet<&str> = before.lines().chain(by_file.keys().copied()).collect();
    let root = project.root().unwrap_or_default();
    for file in files {
        // Files outside the project, such as installed packages, are refused; the preview lists their errors.
        let _ = host::publish_diagnostics(&native(&root, file), by_file.get(file).map_or(&[][..], Vec::as_slice));
    }
    let now: Vec<&str> = by_file.keys().copied().collect();
    let stored = if now.is_empty() { host::storage::delete(&key) } else { host::storage::set(&key, &now.join("\n")) };
    if let Err(error) = stored {
        host::log(LogLevel::Warn, &format!("could not remember which files have errors: {error}"));
    }
}

/// Sends `pdf` to the page `to`, or says why it can't.
fn send_pdf(ctx: &Invocation, pdf: &str, to: &Value) -> Result<(), Error> {
    let project = ctx.project().ok_or("Open a project first.")?;
    let refused = |message: String, too_large: bool| {
        post(&json!({"op": "unreadable", "to": to, "pdf": pdf, "message": message, "tooLarge": too_large}));
        Ok(())
    };
    if let Some(message) = project.stat(pdf).ok().and_then(|stat| too_large(file_name(pdf), stat.size)) {
        return refused(message, true);
    }
    let bytes = match project.read_bytes(pdf) {
        Ok(bytes) => bytes,
        Err(error) => return refused(format!("{} can't be read: {}", file_name(pdf), plain(&error)), false),
    };
    let parts = pdf::parts(&bytes);
    for (index, data) in parts.iter().enumerate() {
        let part = json!({"op": "part", "to": to, "pdf": pdf, "index": index, "count": parts.len(), "data": data});
        host::post_view_message(VIEW, &part.to_string())?;
    }
    if parts.is_empty() { refused(format!("{} is empty.", file_name(pdf)), false) } else { Ok(()) }
}

fn too_large(name: &str, size: u64) -> Option<String> {
    (size > MOST_PDF_BYTES).then(|| {
        format!(
            "{name} is {} MB. The side preview shows PDFs up to 16 MB; larger ones open in a tab.",
            size.div_ceil(1 << 20)
        )
    })
}

fn post(message: &Value) {
    if let Err(error) = host::post_view_message(VIEW, &message.to_string()) {
        host::log(LogLevel::Warn, &format!("could not reach the preview: {error}"));
    }
}

fn main_key(root: &str) -> String {
    format!("main:{}", normalize(root))
}

fn chosen_main(root: &str) -> Result<Option<String>, Error> {
    host::storage::get(&main_key(root))
}

/// `path` written the way the project's own paths are.
fn native(root: &str, path: &str) -> String {
    if root.contains('\\') { path.replace('/', "\\") } else { path.to_owned() }
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn has_extension(path: &str, extensions: &[&str]) -> bool {
    path.rsplit_once('.').is_some_and(|(_, found)| extensions.iter().any(|wanted| found.eq_ignore_ascii_case(wanted)))
}

fn last_bytes(text: &str, most: usize) -> &str {
    let mut start = text.len().saturating_sub(most);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    &text[start..]
}

/// The message without the SDK's error kind.
fn plain(error: &Error) -> String {
    match error {
        Error::Failed(text) | Error::Invalid(text) => text.clone(),
        other => other.to_string(),
    }
}

/// The open project's files, as [`target::resolve`] sees them.
pub struct ProjectFiles<'a> {
    project: &'a Project,
    /// Listed once: a chapter's document is looked for in every parent folder.
    tex: Vec<String>,
}

impl<'a> ProjectFiles<'a> {
    pub fn new(project: &'a Project) -> Result<Self, Error> {
        let tex = project.find_files("**/*.tex", 5000)?;
        Ok(Self { project, tex: tex.iter().map(|path| target::normalize(path)).collect() })
    }
}

impl target::Files for ProjectFiles<'_> {
    fn read(&self, path: &str) -> Option<String> {
        // Older documents are often not UTF-8; the commands looked for are plain ASCII.
        self.project.read_bytes(path).ok().map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
    }

    fn tex_files(&self, dir: &str) -> Vec<String> {
        self.tex.iter().filter(|path| target::same(target::folder(path), dir)).cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::mock::MockHost;
    use openidea_plugin::{Event, ProgramState};
    use serde_json::Value;

    const DOC: &str = "\\documentclass{article}\n\\begin{document}\nHi \\foo\n\\end{document}\n";

    /// An IDE with /project/abc.tex open and latexmk approved.
    fn ide() -> MockHost {
        let mock = MockHost::install();
        mock.set_program_state("latexmk", ProgramState::Ready);
        mock.add_file("/project/abc.tex", DOC);
        mock.add_file_bytes("/project/abc.tex", DOC.as_bytes());
        mock.open_editor("/project/abc.tex", "latex", DOC, &[]);
        mock
    }

    fn send(main: &mut Main, mock: &MockHost, message: Value) {
        main.handle(VIEW, ViewEvent::Message(message.to_string()), &mock.invocation()).unwrap();
    }

    fn messages(mock: &MockHost) -> Vec<Value> {
        mock.view_messages().iter().map(|(_, text)| serde_json::from_str(text).unwrap()).collect()
    }

    fn last_state(mock: &MockHost) -> Value {
        messages(mock).into_iter().rfind(|m| m["op"] == "state").expect("a state message")
    }

    fn save(main: &mut Main, mock: &MockHost, path: &str) {
        main.handle_events(&[Event::FileSaved(path.into())], &mock.invocation());
    }

    /// The preview answers the last `saved` message, as a live page does.
    fn answer_save(main: &mut Main, mock: &MockHost) {
        let seq = messages(mock).into_iter().rfind(|m| m["op"] == "saved").expect("a saved message")["seq"].clone();
        send(main, mock, json!({"op": "saved", "from": "p", "seq": seq}));
    }

    fn running(main: &mut Main) -> Vec<String> {
        main.jobs.running().map(|(target, _)| target.to_owned()).collect()
    }

    /// Lets the running compiles end with `status` and the plugin notice it.
    fn end(main: &mut Main, mock: &MockHost, status: i32) {
        for (_, run) in main.jobs.running() {
            if status == 0 { run.child.wait(1).map(drop).unwrap() } else { run.child.kill().unwrap() }
        }
        let event = mock.fire_timer("poll").expect("a poll timer");
        main.handle_events(&[event], &mock.invocation());
    }

    #[test]
    fn a_chapter_finds_its_document_in_the_project() {
        let mock = MockHost::install();
        mock.set_project_root(Some("/p"));
        mock.add_file("/p/ch/one.tex", "text");
        mock.add_file("/p/main.tex", ""); // listed; its bytes are below
        mock.add_file_bytes("/p/main.tex", b"% caf\xe9\n\\documentclass{book}\n\\include{ch/one}\n");
        let project = mock.invocation().project().unwrap();
        let files = ProjectFiles::new(&project).unwrap();
        assert_eq!(target::resolve("/p/ch/one.tex", None, "/p", &files), "/p/main.tex");
    }

    #[test]
    fn compile_runs_latexmk_on_the_open_file() {
        let (mock, mut main) = (ide(), Main::default());
        main.run_command("compile", &mock.invocation(), None).unwrap();
        assert_eq!(running(&mut main), ["/project/abc.tex"]);
        let state = last_state(&mock);
        assert_eq!((&state["status"], &state["pdf"]), (&json!("running"), &json!("/project/abc.pdf")));
        assert_eq!(mock.tasks().len(), 1);
    }

    #[test]
    fn compile_needs_a_tex_file() {
        let (mock, mut main) = (ide(), Main::default());
        mock.open_editor("/project/notes.md", "markdown", "", &[]);
        assert!(main.run_command("compile", &mock.invocation(), None).is_err());
    }

    #[test]
    fn success_says_done_and_ends_the_task() {
        let (mock, mut main) = (ide(), Main::default());
        send(&mut main, &mock, json!({"op": "compile", "from": "p"}));
        mock.add_file_bytes("/project/abc.pdf", b"%PDF");
        mock.add_file("/project/abc.pdf", "");
        end(&mut main, &mock, 0);
        let state = last_state(&mock);
        assert_eq!((&state["status"], &state["hasPdf"]), (&json!("done"), &json!(true)));
        assert!(mock.tasks()[0].ended);
        assert!(!mock.timers().contains_key("poll"));
    }

    #[test]
    fn failure_shows_errors_in_the_preview_and_the_editor() {
        let (mock, mut main) = (ide(), Main::default());
        send(&mut main, &mock, json!({"op": "compile", "from": "p"}));
        mock.add_file_bytes("/project/abc.log", b"./abc.tex:3: Undefined control sequence.\n");
        end(&mut main, &mock, 1);
        let state = last_state(&mock);
        assert_eq!(state["status"], "failed");
        assert_eq!(
            state["problems"],
            json!([{"file": "/project/abc.tex", "line": 3, "message": "Undefined control sequence."}])
        );
        let shown = &mock.diagnostics()["/project/abc.tex"];
        assert_eq!((shown[0].range.start.line, shown[0].range.end.character), (2, 7));
    }

    #[test]
    fn a_later_success_clears_the_errors_even_after_the_plugin_was_unloaded() {
        let (mock, mut main) = (ide(), Main::default());
        send(&mut main, &mock, json!({"op": "compile", "from": "p"}));
        mock.add_file_bytes("/project/abc.log", b"./abc.tex:3: Oops.\n");
        end(&mut main, &mock, 1);
        let mut main = Main::default();
        send(&mut main, &mock, json!({"op": "compile", "from": "p"}));
        end(&mut main, &mock, 0);
        assert!(mock.diagnostics().get("/project/abc.tex").is_none_or(Vec::is_empty));
        assert_eq!(last_state(&mock)["problems"], json!([]));
    }

    #[test]
    fn failure_without_a_log_shows_what_latexmk_said() {
        let (mock, mut main) = (ide(), Main::default());
        send(&mut main, &mock, json!({"op": "compile", "from": "p"}));
        end(&mut main, &mock, 1);
        assert!(last_state(&mock)["message"].as_str().unwrap().contains("started: latexmk"));
    }

    #[test]
    fn a_save_recompiles_once_for_all_previews() {
        let (mock, mut main) = (ide(), Main::default());
        save(&mut main, &mock, "/project/refs.bib");
        answer_save(&mut main, &mock);
        assert_eq!(running(&mut main), ["/project/abc.tex"]);
        answer_save(&mut main, &mock);
        end(&mut main, &mock, 0);
        assert!(running(&mut main).is_empty());
    }

    #[test]
    fn a_save_during_a_compile_leads_to_one_more() {
        let (mock, mut main) = (ide(), Main::default());
        send(&mut main, &mock, json!({"op": "compile", "from": "p"}));
        for _ in 0..3 {
            save(&mut main, &mock, "/project/abc.tex");
            answer_save(&mut main, &mock);
        }
        end(&mut main, &mock, 0);
        assert_eq!(running(&mut main), ["/project/abc.tex"]);
        end(&mut main, &mock, 0);
        assert!(running(&mut main).is_empty());
    }

    #[test]
    fn other_files_do_not_recompile() {
        let (mock, mut main) = (ide(), Main::default());
        save(&mut main, &mock, "/project/notes.md");
        assert!(messages(&mock).is_empty());
    }

    #[test]
    fn auto_compile_off_ignores_saves() {
        let (mock, mut main) = (ide(), Main::default());
        mock.set_setting("compileOnSave", "false");
        save(&mut main, &mock, "/project/abc.tex");
        answer_save(&mut main, &mock);
        assert!(running(&mut main).is_empty());
    }

    #[test]
    fn a_save_does_not_ask_for_approval() {
        let (mock, mut main) = (ide(), Main::default());
        mock.set_program_state("latexmk", ProgramState::NotApproved);
        save(&mut main, &mock, "/project/abc.tex");
        answer_save(&mut main, &mock);
        assert!(running(&mut main).is_empty());
        let state = last_state(&mock);
        assert_eq!(state["status"], "failed");
        assert!(state["message"].as_str().unwrap().contains("Press Compile"));
    }

    #[test]
    fn a_changed_program_points_to_settings() {
        let (mock, mut main) = (ide(), Main::default());
        mock.set_program_state("latexmk", ProgramState::Changed);
        send(&mut main, &mock, json!({"op": "compile", "from": "p"}));
        assert!(last_state(&mock)["message"].as_str().unwrap().contains("Settings › Plugins"));
        assert!(running(&mut main).is_empty());
    }

    #[test]
    fn stop_ends_the_compile_and_the_queued_one() {
        let (mock, mut main) = (ide(), Main::default());
        for _ in 0..2 {
            send(&mut main, &mock, json!({"op": "compile", "from": "p"}));
        }
        send(&mut main, &mock, json!({"op": "stop", "from": "p"}));
        assert!(running(&mut main).is_empty());
        assert_eq!(last_state(&mock)["status"], "idle");
    }

    #[test]
    fn cancelling_the_background_task_stops_the_compile() {
        let (mock, mut main) = (ide(), Main::default());
        send(&mut main, &mock, json!({"op": "compile", "from": "p"}));
        let id = main.jobs.running().next().unwrap().1.id.clone();
        let event = Event::Other { kind: "task-cancelled".into(), data: json!(id).to_string() };
        main.handle_events(&[event], &mock.invocation());
        assert!(running(&mut main).is_empty());
    }

    #[test]
    fn closing_the_project_stops_its_compiles() {
        let (mock, mut main) = (ide(), Main::default());
        send(&mut main, &mock, json!({"op": "compile", "from": "p"}));
        main.handle_events(&[Event::ProjectClosed("/project".into())], &mock.invocation());
        assert!(running(&mut main).is_empty());
    }

    #[test]
    fn the_main_file_is_remembered_until_cleared() {
        let (mock, mut main) = (ide(), Main::default());
        mock.add_file("/project/book.tex", DOC);
        mock.add_file_bytes("/project/book.tex", DOC.as_bytes());
        mock.open_editor("/project/book.tex", "latex", DOC, &[]);
        main.run_command("set-main", &mock.invocation(), None).unwrap();
        assert!(messages(&mock).iter().any(|m| m["op"] == "changed"));
        mock.open_editor("/project/abc.tex", "latex", DOC, &[]);
        let mut main = Main::default();
        send(&mut main, &mock, json!({"op": "open", "from": "p"}));
        let state = last_state(&mock);
        assert_eq!((&state["pdf"], &state["to"]), (&json!("/project/book.pdf"), &json!("p")));
        main.run_command("clear-main", &mock.invocation(), None).unwrap();
        send(&mut main, &mock, json!({"op": "open", "from": "p"}));
        assert_eq!(last_state(&mock)["pdf"], "/project/abc.pdf");
    }

    #[test]
    fn going_to_an_error_opens_its_line() {
        let (mock, mut main) = (ide(), Main::default());
        send(&mut main, &mock, json!({"op": "goto", "from": "p", "file": "/project/abc.tex", "line": 12}));
        assert_eq!(mock.opened_locations(), [("/project/abc.tex".into(), 11, 0)]);
    }

    #[test]
    fn the_position_in_a_pdf_is_remembered() {
        let (mock, mut main) = (ide(), Main::default());
        let view = json!({"page": 3, "top": 0.5, "zoom": 1.2});
        send(&mut main, &mock, json!({"op": "view", "from": "p", "pdf": "/project/abc.pdf", "view": view}));
        send(&mut main, &mock, json!({"op": "open", "from": "q"}));
        assert_eq!(last_state(&mock)["view"], view);
    }

    #[test]
    fn the_pdf_is_sent_in_parts_to_the_page_that_asked() {
        let (mock, mut main) = (ide(), Main::default());
        mock.add_file_bytes("/project/abc.pdf", &vec![1; 4 << 20]);
        send(&mut main, &mock, json!({"op": "load", "from": "p", "pdf": "/project/abc.pdf"}));
        let parts = messages(&mock);
        assert_eq!(parts.len(), 2);
        for (index, part) in parts.iter().enumerate() {
            assert_eq!((&part["op"], &part["to"], &part["count"]), (&json!("part"), &json!("p"), &json!(2)));
            assert_eq!((&part["index"], &part["pdf"]), (&json!(index), &json!("/project/abc.pdf")));
            assert!(part.to_string().len() < 8 << 20);
        }
    }

    #[test]
    fn a_pdf_that_is_too_large_or_missing_is_explained() {
        let (mock, mut main) = (ide(), Main::default());
        send(&mut main, &mock, json!({"op": "load", "from": "p", "pdf": "/project/abc.pdf"}));
        let reply = messages(&mock).pop().unwrap();
        assert_eq!((&reply["op"], &reply["to"]), (&json!("unreadable"), &json!("p")));
        assert_eq!(too_large("abc.pdf", MOST_PDF_BYTES), None);
        assert!(too_large("abc.pdf", MOST_PDF_BYTES + 1).unwrap().contains("16 MB"));
    }

    #[test]
    fn a_pdf_opens_in_its_own_tab() {
        let (mock, mut main) = (ide(), Main::default());
        mock.add_file("/project/abc.pdf", "");
        send(&mut main, &mock, json!({"op": "tab", "from": "p", "pdf": "/project/abc.pdf"}));
        assert_eq!(mock.invocation().editor().unwrap().path(), "/project/abc.pdf");
    }

    #[test]
    fn windows_paths_are_given_back_the_way_windows_writes_them() {
        assert_eq!(native("C:\\p", "C:/p/a b.tex"), "C:\\p\\a b.tex");
        assert_eq!(native("/p", "/p/a.tex"), "/p/a.tex");
    }
}
