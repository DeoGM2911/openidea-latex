//! LaTeX Live Preview: compiles with the installed `latexmk` and shows the PDF beside the source.

pub mod jobs;
mod kept;
pub mod latexmk;
pub mod pdf;
pub mod target;

use jobs::{Ask, Jobs};
use latexmk::{Engine, Problem};
use openidea_plugin::host::{self, Child, Command, Task};
use openidea_plugin::views::{View, ViewEvent, Viewport, Views};
use openidea_plugin::{
    Context, Diagnostic, Error, Event, EventKind, Invocation, LogLevel, NotificationLevel, Plugin, Position,
    ProgramState, Project, Range, Severity, register_plugin,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use target::{folder, normalize, pdf_path, relative, same, with_extension};

const VIEW: &str = "preview";
const PROGRAM: &str = "latexmk";
const POLL_MS: u32 = 250;
/// How much of latexmk's output is kept, for failures that leave no error in the log.
const TAIL_BYTES: usize = 4096;
/// The largest file OpenIDEA lets a plugin read.
const MOST_PDF_BYTES: u64 = 16 << 20;

#[derive(Default)]
pub struct Main {
    jobs: Jobs<Run>,
    /// How each document's last compile ended. Failures are also stored: the IDE unloads an idle plugin.
    outcomes: BTreeMap<String, Outcome>,
    /// Counts the saves of LaTeX files.
    save: u64,
    /// The last save in each project, by [`project_key`].
    saves: BTreeMap<String, u64>,
    /// The last save each document's compile includes.
    compiled: BTreeMap<String, u64>,
    started: u64,
}

/// A running latexmk.
struct Run {
    child: Child,
    /// Names the timer that watches this run, and its task.
    id: String,
    /// Shows the compile in the IDE and keeps an idle plugin, and so its process, alive.
    _task: Option<Task>,
    tail: String,
    /// Started by the command, so there may be no preview to show why it failed.
    by_command: bool,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Outcome {
    end: End,
    problems: Vec<Problem>,
    message: Option<String>,
}

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
enum End {
    #[default]
    Done,
    Failed,
    Stopped,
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
        if !is_inside(&target, &root) {
            let name = file_name(&target);
            return Err(
                format!("{name} is outside the open project. Open its folder as a project to compile it.").into()
            );
        }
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
            "compile" => self.compile(&Document::of(ctx)?, true)?,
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
                Event::Timer(id) => self.poll(id),
                Event::FileSaved(path) if has_extension(path, &["tex", "bib", "sty", "cls"]) => {
                    self.save += 1;
                    if let Some(root) = host::project_of(path).and_then(|project| project.root().ok()) {
                        self.saves.insert(project_key(&root), self.save);
                    }
                    // Only pages on screen answer. The others catch up when they open again.
                    post(&json!({"op": "saved"}));
                }
                Event::ProjectClosed(root) => {
                    self.stop_where(|target, _| is_inside(target, root));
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
                // Stored, because the IDE rebuilds a preview on every tab switch and unloads an idle plugin.
                return host::storage::set(&view_key(text("pdf")?), &request["view"].to_string());
            }
            "load" => return send_pdf(ctx, text("pdf")?, &request["from"]),
            "tab" => {
                let root = ctx.project().ok_or("Open a project first.")?.root()?;
                return host::open_editor(&native(&root, text("pdf")?), None);
            }
            _ => {}
        }
        let document = match Document::of(ctx) {
            Ok(document) => document,
            Err(error) => {
                // An error returned from here would only reach the IDE's log.
                post(&json!({"op": "unreadable", "to": request["from"], "message": plain(&error), "tooLarge": false}));
                return Ok(());
            }
        };
        let Document { project, root, target } = &document;
        let outdated = self.is_stale(root, target) && host::setting_bool("compileOnSave").unwrap_or(true);
        let compile = match text("op")? {
            "open" => {
                outdated && (self.compiled.contains_key(target) || project.exists(&pdf_path(target)).unwrap_or(false))
            }
            "saved" => outdated,
            "compile" => true,
            "stop" => {
                self.stop(target);
                false
            }
            op => return Err(format!("unknown message from the preview: {op}").into()),
        };
        if compile {
            // The page shows why a compile could not start.
            let _ = self.compile(&document, false);
        }
        // The page may now belong to another document, so it always gets its own answer.
        let mut state = self.state(project, target);
        state["to"] = request["from"].clone();
        post(&state);
        Ok(())
    }
}

register_plugin!(Main, views);

impl Main {
    /// Compiles now, or once more after the running compile. An error says why it could not start.
    fn compile(&mut self, document: &Document, by_command: bool) -> Result<(), Error> {
        match self.jobs.request(&document.target) {
            Ask::Start => self.start(&document.project, &document.target, by_command),
            Ask::Queued => Ok(()),
        }
    }

    /// Something in the project was saved after the document's last compile began.
    fn is_stale(&self, root: &str, target: &str) -> bool {
        self.saves.get(&project_key(root)).is_some_and(|save| *save > self.compiled.get(target).copied().unwrap_or(0))
    }

    fn start(&mut self, project: &Project, target: &str, by_command: bool) -> Result<(), Error> {
        self.compiled.insert(target.to_owned(), self.save);
        let started = self.launch(project, target, by_command).map(|run| self.jobs.started(target, run));
        if let Err(error) = &started {
            self.jobs.finished(target);
            self.ended(
                project,
                target,
                Outcome { end: End::Failed, message: Some(plain(error)), problems: Vec::new() },
            );
        }
        post(&self.state(project, target));
        started
    }

    /// Remembers how a compile ended, and shows its errors in the editor instead of the last compile's.
    fn ended(&mut self, project: &Project, target: &str, outcome: Outcome) {
        let before = self.outcome(target).unwrap_or_default();
        publish(project, &before.problems, &outcome.problems);
        let stored = if outcome.end == End::Failed {
            let text = serde_json::to_string(&outcome).unwrap_or_default();
            host::storage::set(&failed_key(target), &text)
        } else {
            host::storage::delete(&failed_key(target))
        };
        if let Err(error) = stored {
            host::log(LogLevel::Warn, &format!("could not remember how the compile ended: {error}"));
        }
        self.outcomes.insert(target.to_owned(), outcome);
    }

    fn outcome(&self, target: &str) -> Option<Outcome> {
        self.outcomes.get(target).cloned().or_else(|| {
            let text = host::storage::get(&failed_key(target)).ok().flatten()?;
            serde_json::from_str(&text).ok()
        })
    }

    fn launch(&mut self, project: &Project, target: &str, by_command: bool) -> Result<Run, Error> {
        ready(project, by_command)?;
        let root = normalize(&project.root()?);
        let dir = folder(target);
        let rc = [".latexmkrc", "latexmkrc"]
            .iter()
            .map(|name| format!("{dir}/{name}"))
            .find(|rc| !same(dir, &root) && project.exists(rc).unwrap_or(false))
            .map(|rc| relative(&root, &rc));
        // latexmk starts in the project folder. Leaving that out of the path lets its name have any letters.
        let args = latexmk::compile_args(engine(), &relative(&root, target), rc.as_deref());
        if let Err(error) = kept::keep(project, &pdf_path(target)) {
            host::log(LogLevel::Warn, &format!("could not keep a copy of the PDF: {error}"));
        }
        let child = host::start(&Command::new(PROGRAM).args(args).env(latexmk::ENV.0, latexmk::ENV.1), Some(project))?;
        self.started += 1;
        let id = format!("compile-{}", self.started);
        // A timer belongs to one window, and so do the messages sent when it fires: each run needs its own.
        host::schedule(&id, POLL_MS)?;
        // The IDE shows at most four; a fifth compile runs without one.
        let task = host::begin_detached_task(&id, &format!("Compiling {}", file_name(target))).ok();
        Ok(Run { child, id, _task: task, tail: String::new(), by_command })
    }

    /// Reads what the compile `id` printed, and finishes it when it ended.
    fn poll(&mut self, id: &str) {
        let Some((target, run)) = self.jobs.running().find(|(_, run)| run.id == id) else { return };
        let by_command = run.by_command;
        let (ok, output) = match run.child.poll(1 << 20) {
            Ok(chunk) => {
                run.tail.push_str(&chunk.stdout);
                run.tail.push_str(&chunk.stderr);
                run.tail = last_bytes(&run.tail, TAIL_BYTES).to_owned();
                let Some(status) = chunk.status else {
                    if let Err(error) = host::schedule(id, POLL_MS) {
                        host::log(LogLevel::Error, &format!("could not watch the compile: {error}"));
                    }
                    return;
                };
                (status == 0, std::mem::take(&mut run.tail))
            }
            Err(error) => (false, plain(&error)),
        };
        let target = target.to_owned();
        self.finish(&target, ok, &output, by_command);
    }

    fn finish(&mut self, target: &str, ok: bool, output: &str, by_command: bool) {
        let again = self.jobs.finished(target);
        let Some(project) = host::project_of(target) else { return };
        let problems = if ok {
            Vec::new()
        } else {
            let log = project.read_bytes(&with_extension(target, "log")).unwrap_or_default();
            latexmk::parse_log(&log, folder(target))
        };
        let message = (!ok && problems.is_empty()).then(|| latexmk::explain_output(output));
        if let (Some(message), true) = (&message, by_command) {
            // The editor marks errors that have a place; nothing outside the preview shows this one.
            let mut lines = message.lines();
            let first = lines.next().unwrap_or_default();
            let more = if lines.next().is_some() { " Show the PDF preview to read what it said." } else { "" };
            let title = format!("{} was not compiled", file_name(target));
            host::notify(NotificationLevel::Error, &title, &format!("{first}{more}"));
        }
        let end = if ok { End::Done } else { End::Failed };
        self.ended(&project, target, Outcome { end, problems, message });
        // Said before the next compile starts, so that steady editing still shows each finished PDF.
        post(&self.state(&project, target));
        if again && self.jobs.request(target) == Ask::Start {
            // The page shows why a compile could not start.
            let _ = self.start(&project, target, false);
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
            // The errors stay: they are still the last ones known.
            let last = self.outcome(&target).unwrap_or_default();
            self.outcomes.insert(target.clone(), Outcome { end: End::Stopped, message: None, ..last });
            if let Some(project) = host::project_of(&target) {
                post(&self.state(&project, &target));
            }
        }
    }

    /// What a preview of `target` shows.
    fn state(&self, project: &Project, target: &str) -> Value {
        let pdf = pdf_path(target);
        let outcome = self.outcome(target);
        let status = match outcome.as_ref().map(|outcome| outcome.end) {
            _ if self.jobs.is_active(target) => "running",
            Some(End::Failed) => "failed",
            Some(End::Stopped) => "stopped",
            Some(End::Done) if self.is_stale(&project.root().unwrap_or_default(), target) => "stale",
            Some(End::Done) => "done",
            None => "idle",
        };
        // After a good compile a missing PDF was removed on purpose; otherwise LaTeX did it.
        let has_pdf =
            project.exists(&pdf).unwrap_or(false) || (!matches!(status, "stale" | "done" | "idle") && kept::has(&pdf));
        let view = host::storage::get(&view_key(&pdf)).ok().flatten();
        let view = view.and_then(|text| serde_json::from_str::<Value>(&text).ok());
        json!({
            "op": "state",
            "target": target,
            "pdf": pdf,
            "hasPdf": has_pdf,
            "status": status,
            "problems": outcome.as_ref().map_or(&[][..], |outcome| &outcome.problems),
            "message": outcome.as_ref().and_then(|outcome| outcome.message.as_deref()),
            "view": view,
        })
    }
}

/// Makes sure latexmk may run. OpenIDEA opens its approval prompt only for a command: neither a save nor a button
/// in the preview's page counts as the user's action, so those say where to go instead.
fn ready(project: &Project, may_ask: bool) -> Result<(), Error> {
    let state = match host::program_state(PROGRAM, Some(project))? {
        ProgramState::NotApproved if may_ask => host::approve_program(PROGRAM).map_err(|error| match error {
            Error::NotFound(_) => {
                "latexmk was not found. Install TeX Live or MiKTeX, restart OpenIDEA, then press ▶ above the editor."
                    .into()
            }
            Error::Cancelled => "latexmk was not approved. Press ▶ above the editor to be asked again.".into(),
            other => other,
        })?,
        state => state,
    };
    match state {
        ProgramState::Ready => Ok(()),
        ProgramState::NotApproved => {
            Err("OpenIDEA needs your approval to run latexmk. Press ▶ above the editor, or Ctrl+Alt+X.".into())
        }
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

/// Shows `problems` in the editor and Problems view, and removes those of `before`, the document's last compile.
fn publish(project: &Project, before: &[Problem], problems: &[Problem]) {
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
    let files: BTreeSet<&str> = before.iter().chain(problems).filter_map(|problem| problem.file.as_deref()).collect();
    let root = project.root().unwrap_or_default();
    for file in files {
        // Files outside the project, such as installed packages, are refused; the preview lists their errors.
        let _ = host::publish_diagnostics(&native(&root, file), by_file.get(file).map_or(&[][..], Vec::as_slice));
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
    let mut read = project.read_bytes(pdf);
    if !read.as_ref().is_ok_and(|bytes| pdf::is_whole(bytes))
        && let Some(bytes) = kept::read(pdf)
    {
        read = Ok(bytes);
    }
    let bytes = match read {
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

fn failed_key(target: &str) -> String {
    format!("failed:{target}")
}

fn view_key(pdf: &str) -> String {
    format!("view:{}", normalize(pdf))
}

fn chosen_main(root: &str) -> Result<Option<String>, Error> {
    host::storage::get(&main_key(root))
}

/// `root` as a key: the same folder can be written with other slashes and letter case.
fn project_key(root: &str) -> String {
    normalize(root).trim_end_matches('/').to_lowercase()
}

fn is_inside(path: &str, root: &str) -> bool {
    normalize(path).to_lowercase().strip_prefix(&project_key(root)).is_some_and(|rest| rest.starts_with('/'))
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

    /// The preview answers a `saved` message, as a live page does.
    fn answer_save(main: &mut Main, mock: &MockHost) {
        assert!(messages(mock).iter().any(|m| m["op"] == "saved"));
        send(main, mock, json!({"op": "saved", "from": "p"}));
    }

    fn running(main: &mut Main) -> Vec<String> {
        main.jobs.running().map(|(target, _)| target.to_owned()).collect()
    }

    /// Lets the running compiles end with `status` and the plugin notice it.
    fn end(main: &mut Main, mock: &MockHost, status: i32) {
        for (_, run) in main.jobs.running() {
            if status == 0 { run.child.wait(1).map(drop).unwrap() } else { run.child.kill().unwrap() }
        }
        for id in mock.timers().keys() {
            fire(main, mock, id);
        }
    }

    fn fire(main: &mut Main, mock: &MockHost, timer: &str) {
        let event = mock.fire_timer(timer).expect("a pending timer");
        main.handle_events(&[event], &mock.invocation());
    }

    fn open_document(mock: &MockHost, path: &str) {
        mock.add_file(path, DOC);
        mock.add_file_bytes(path, DOC.as_bytes());
        mock.open_editor(path, "latex", DOC, &[]);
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
        assert!(mock.timers().is_empty());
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
        assert!(state["message"].as_str().unwrap().contains("above the editor"));
    }

    // OpenIDEA only asks for approval on a command: a web page's button does not count as a user action.
    #[test]
    fn the_previews_button_says_where_to_approve() {
        let (mock, mut main) = (ide(), Main::default());
        mock.set_program_state("latexmk", ProgramState::NotApproved);
        send(&mut main, &mock, json!({"op": "compile", "from": "p"}));
        assert!(last_state(&mock)["message"].as_str().unwrap().contains("above the editor"));
    }

    #[test]
    fn the_command_says_when_latexmk_is_missing_even_without_a_preview() {
        let (mock, mut main) = (ide(), Main::default());
        mock.set_program_state("latexmk", ProgramState::NotApproved);
        // OpenIDEA shows a command's error as a notification.
        let error = main.run_command("compile", &mock.invocation(), None).unwrap_err();
        assert!(plain(&error).contains("was not found"));
        assert!(last_state(&mock)["message"].as_str().unwrap().contains("was not found"));
    }

    #[test]
    fn a_failure_with_no_place_in_the_text_is_notified_to_who_ran_the_command() {
        let (mock, mut main) = (ide(), Main::default());
        send(&mut main, &mock, json!({"op": "compile", "from": "p"}));
        end(&mut main, &mock, 1);
        assert!(mock.notifications().is_empty(), "the preview was asked, and it shows the message");
        main.run_command("compile", &mock.invocation(), None).unwrap();
        end(&mut main, &mock, 1);
        assert_eq!(mock.notifications().len(), 1);
        mock.add_file_bytes("/project/abc.log", b"./abc.tex:3: Oops.\n");
        main.run_command("compile", &mock.invocation(), None).unwrap();
        end(&mut main, &mock, 1);
        assert_eq!(mock.notifications().len(), 1, "the editor marks this one");
    }

    const PDF: &[u8] = b"%PDF-1.5 pages\n%%EOF\n";

    /// The closest the mock gets to removing a file: it does not `exist`, and reading it gives nothing.
    fn lose(mock: &MockHost, path: &str) {
        mock.add_file_bytes(path, b"");
    }

    /// What a page gets when it asks for the PDF.
    fn loaded(main: &mut Main, mock: &MockHost) -> Value {
        send(main, mock, json!({"op": "load", "from": "p", "pdf": "/project/abc.pdf"}));
        messages(mock).pop().unwrap()
    }

    #[test]
    fn a_fatal_error_that_removes_the_pdf_leaves_the_last_pages() {
        let (mock, mut main) = (ide(), Main::default());
        mock.add_file_bytes("/project/abc.pdf", PDF);
        send(&mut main, &mock, json!({"op": "compile", "from": "p"}));
        lose(&mock, "/project/abc.pdf");
        end(&mut main, &mock, 1);
        // Also in a new page, after the plugin was unloaded.
        let mut main = Main::default();
        send(&mut main, &mock, json!({"op": "open", "from": "q"}));
        let state = last_state(&mock);
        assert_eq!((&state["status"], &state["hasPdf"]), (&json!("failed"), &json!(true)));
        assert_eq!(loaded(&mut main, &mock)["data"], pdf::parts(PDF)[0]);
    }

    #[test]
    fn a_half_written_pdf_does_not_replace_the_last_pages() {
        let (mock, mut main) = (ide(), Main::default());
        mock.add_file_bytes("/project/abc.pdf", PDF);
        for _ in 0..2 {
            send(&mut main, &mock, json!({"op": "compile", "from": "p"}));
            mock.add_file_bytes("/project/abc.pdf", b"%PDF-1.5 pa");
            send(&mut main, &mock, json!({"op": "stop", "from": "p"}));
        }
        assert_eq!(loaded(&mut main, &mock)["data"], pdf::parts(PDF)[0]);
    }

    #[test]
    fn a_pdf_the_user_deleted_stays_gone() {
        let (mock, mut main) = (ide(), Main::default());
        mock.add_file_bytes("/project/abc.pdf", PDF);
        send(&mut main, &mock, json!({"op": "compile", "from": "p"}));
        end(&mut main, &mock, 0);
        lose(&mock, "/project/abc.pdf");
        send(&mut main, &mock, json!({"op": "open", "from": "q"}));
        assert_eq!(last_state(&mock)["hasPdf"], false);
    }

    #[test]
    fn each_document_keeps_its_own_last_pages() {
        let (mock, mut main) = (ide(), Main::default());
        let page = |n: usize| format!("%PDF-1.5 {n}\n%%EOF\n").into_bytes();
        for n in 0..12 {
            open_document(&mock, &format!("/project/d{n}.tex"));
            mock.add_file_bytes(&format!("/project/d{n}.pdf"), &page(n));
            send(&mut main, &mock, json!({"op": "compile", "from": "p"}));
            lose(&mock, &format!("/project/d{n}.pdf"));
            end(&mut main, &mock, 1);
        }
        for n in 0..12 {
            send(&mut main, &mock, json!({"op": "load", "from": "p", "pdf": format!("/project/d{n}.pdf")}));
            let reply = messages(&mock).pop().unwrap();
            // Only the most recent documents are kept, and never another one's pages.
            assert_eq!(reply["op"], if n < 4 { "unreadable" } else { "part" }, "{n}");
            if n >= 4 {
                assert_eq!(reply["data"], pdf::parts(&page(n))[0]);
            }
        }
    }

    #[test]
    fn errors_and_place_survive_the_plugin_being_unloaded() {
        let (mock, mut main) = (ide(), Main::default());
        send(&mut main, &mock, json!({"op": "compile", "from": "p"}));
        mock.add_file_bytes("/project/abc.log", b"./abc.tex:3: Oops.\n");
        end(&mut main, &mock, 1);
        let view = json!({"page": 3, "top": 0.5, "zoom": 1.2});
        send(&mut main, &mock, json!({"op": "view", "from": "p", "pdf": "/project/abc.pdf", "view": view}));
        let mut main = Main::default();
        send(&mut main, &mock, json!({"op": "open", "from": "q"}));
        let state = last_state(&mock);
        assert_eq!((&state["status"], &state["view"]), (&json!("failed"), &view));
        assert_eq!(state["problems"][0]["line"], 3);
    }

    #[test]
    fn stopping_is_not_called_up_to_date() {
        let (mock, mut main) = (ide(), Main::default());
        send(&mut main, &mock, json!({"op": "compile", "from": "p"}));
        end(&mut main, &mock, 0);
        send(&mut main, &mock, json!({"op": "compile", "from": "p"}));
        send(&mut main, &mock, json!({"op": "stop", "from": "p"}));
        assert_eq!(last_state(&mock)["status"], "stopped");
    }

    #[test]
    fn each_finished_pdf_is_shown_even_when_another_compile_follows() {
        let (mock, mut main) = (ide(), Main::default());
        send(&mut main, &mock, json!({"op": "compile", "from": "p"}));
        save(&mut main, &mock, "/project/abc.tex");
        answer_save(&mut main, &mock);
        let before = messages(&mock).len();
        end(&mut main, &mock, 0);
        let after = messages(&mock).split_off(before);
        assert_eq!(after.iter().map(|m| m["status"].clone()).collect::<Vec<_>>(), ["stale", "running"]);
    }

    #[test]
    fn a_save_while_the_preview_was_hidden_compiles_when_it_returns() {
        let (mock, mut main) = (ide(), Main::default());
        send(&mut main, &mock, json!({"op": "compile", "from": "p"}));
        end(&mut main, &mock, 0);
        send(&mut main, &mock, json!({"op": "open", "from": "q"}));
        assert!(running(&mut main).is_empty(), "nothing was saved");
        save(&mut main, &mock, "/project/refs.bib");
        send(&mut main, &mock, json!({"op": "open", "from": "r"}));
        assert_eq!(running(&mut main), ["/project/abc.tex"]);
    }

    #[test]
    fn opening_a_document_that_was_never_compiled_does_not_compile_it() {
        let (mock, mut main) = (ide(), Main::default());
        save(&mut main, &mock, "/project/refs.bib");
        send(&mut main, &mock, json!({"op": "open", "from": "p"}));
        assert!(running(&mut main).is_empty());
    }

    #[test]
    fn with_auto_compile_off_an_old_pdf_is_not_called_up_to_date() {
        let (mock, mut main) = (ide(), Main::default());
        mock.set_setting("compileOnSave", "false");
        send(&mut main, &mock, json!({"op": "compile", "from": "p"}));
        end(&mut main, &mock, 0);
        assert_eq!(last_state(&mock)["status"], "done");
        save(&mut main, &mock, "/project/abc.tex");
        answer_save(&mut main, &mock);
        assert_eq!(last_state(&mock)["status"], "stale");
    }

    #[test]
    fn saves_in_two_projects_at_once_reach_both() {
        let (mock, mut main) = (ide(), Main::default());
        mock.add_project("/other");
        let saved = ["/project/abc.tex", "/other/x.tex"].map(|path| Event::FileSaved(path.into()));
        main.handle_events(&saved, &mock.invocation());
        answer_save(&mut main, &mock);
        assert_eq!(running(&mut main), ["/project/abc.tex"]);
    }

    #[test]
    fn a_file_outside_the_project_is_refused_with_the_reason() {
        let (mock, mut main) = (ide(), Main::default());
        open_document(&mock, "/elsewhere/x.tex");
        send(&mut main, &mock, json!({"op": "compile", "from": "p"}));
        assert!(running(&mut main).is_empty());
        let reply = messages(&mock).pop().expect("an answer");
        assert_eq!((&reply["op"], &reply["to"]), (&json!("unreadable"), &json!("p")));
        assert!(reply["message"].as_str().unwrap().contains("x.tex is outside the open project"));
        assert!(main.run_command("compile", &mock.invocation(), None).is_err());
    }

    // OpenIDEA ties a timer to the window that set it, and keeps one timer for each name.
    #[test]
    fn each_compile_is_watched_by_its_own_timer() {
        let (mock, mut main) = (ide(), Main::default());
        send(&mut main, &mock, json!({"op": "compile", "from": "p"}));
        open_document(&mock, "/project/b.tex");
        send(&mut main, &mock, json!({"op": "compile", "from": "q"}));
        for (_, run) in main.jobs.running() {
            run.child.wait(1).map(drop).unwrap();
        }
        let timers: Vec<String> = mock.timers().into_keys().collect();
        assert_eq!(timers.len(), 2);
        fire(&mut main, &mock, &timers[0]);
        assert_eq!(running(&mut main), ["/project/b.tex"]);
        fire(&mut main, &mock, &timers[1]);
        assert!(running(&mut main).is_empty());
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
        assert_eq!(last_state(&mock)["status"], "stopped");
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
