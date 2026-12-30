//! LaTeX Live Preview: compiles with the installed `latexmk` and shows the PDF beside the source.

pub mod arxiv;
pub mod bib;
pub mod commands;
pub mod find;
pub mod jobs;
mod kept;
pub mod latexmk;
mod library;
pub mod math;
pub mod pdf;
pub mod report;
pub mod synctex;
pub mod target;
pub mod words;

use commands::Commands;
use jobs::{Ask, Jobs};
use latexmk::{Engine, Problem};
use openidea_plugin::host::{self, Child, Command, Task};
use openidea_plugin::hover::{self, Hover, HoverProvider};
use openidea_plugin::syntax::{Fold, Symbol, SyntaxProvider, Token};
use openidea_plugin::views::{View, ViewEvent, Viewport, Views};
use openidea_plugin::{
    Context, Diagnostic, Error, Event, EventKind, Invocation, LogLevel, NotificationLevel, Plugin, Position,
    ProgramState, Project, Range, Severity, register_plugin, text,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use target::{Files, folder, join, normalize, relative, same, with_extension};
use words::Count;

const VIEW: &str = "preview";
/// The editor of `.pdf` files.
const TAB: &str = "pdf";
const PROGRAM: &str = "latexmk";
const POLL_MS: u32 = 250;
/// How much of latexmk's output is kept, for failures that leave no error in the log.
const TAIL_BYTES: usize = 16 << 10;
/// How much of that is shown.
const SHOWN_BYTES: usize = 4096;
/// The largest file OpenIDEA lets a plugin read.
const MOST_PDF_BYTES: u64 = 16 << 20;
/// How long a preview has to answer before it counts as hidden.
const ANSWER_MS: u32 = 1000;
/// Starts the name of the timer that waits for that answer.
const REVEAL: &str = "reveal-";
/// Packed sync files above this size are read in a task, which OpenIDEA gives more time.
const LARGE_SYNC: usize = 1 << 20;
/// The same while following the cursor. OpenIDEA shows a task to the user, and one of 1 MB takes about 0.1 s.
const LARGE_FOLLOWED_SYNC: usize = 3 << 20;
/// Starts the key of a document's [`Places`].
const PLACES: &str = "out:";
const CARET_KEY: &str = "caret";
const DARK_KEY: &str = "dark";
const FOLLOW_KEY: &str = "follow";
const NO_LINK: &str = "This PDF has no link to its source. Compile it here first.";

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
    /// The last place of the cursor in a LaTeX file.
    caret: Option<Caret>,
    /// The file that had the cursor last.
    shown: String,
    /// The last line that the PDF followed, or that a double-click in the PDF went to: its file, and its number from 0.
    followed: Option<(String, u32)>,
    /// Counts the jumps to the PDF.
    reveals: u64,
    /// The words of each document, and the last save they include.
    words: BTreeMap<String, (u64, Option<Count>)>,
    /// The document of each LaTeX file, if it has one, and the last save it was looked for after.
    documents: BTreeMap<String, (u64, Option<String>)>,
    /// The commands of each document, and the last save they include.
    commands: BTreeMap<String, (u64, Rc<Commands>)>,
}

/// What OpenIDEA says when the cursor moves. Lines start at 0.
#[derive(Serialize, Deserialize)]
struct Caret {
    path: String,
    line: u32,
    /// The cursor has rested here for a moment.
    #[serde(default)]
    settled: bool,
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
        let target = find_document(&project, &root, &open)?;
        if !is_inside(&target, &root) {
            let name = file_name(&target);
            return Err(
                format!("{name} is outside the open project. Open its folder as a project to compile it.").into()
            );
        }
        Ok(Self { root, target, project })
    }
}

/// The main file of the document that the LaTeX file `open` belongs to.
fn find_document(project: &Project, root: &str, open: &str) -> Result<String, Error> {
    Ok(target::resolve(open, chosen_main(root)?.as_deref(), root, &ProjectFiles::new(project)?))
}

fn open_tex(ctx: &Invocation) -> Result<String, Error> {
    let path = ctx.editor().map(|editor| editor.path()).unwrap_or_default();
    if has_extension(&path, &["tex"]) { Ok(path) } else { Err("Open a .tex file first.".into()) }
}

impl Plugin for Main {
    fn activate(&mut self, _ctx: &Context) -> Result<(), Error> {
        let caret = host::storage::get(CARET_KEY)?;
        self.caret = caret.and_then(|text| serde_json::from_str(&text).ok());
        host::subscribe(EventKind::FileSaved)?;
        host::subscribe(EventKind::CaretMoved)?;
        host::subscribe(EventKind::ProjectClosed)
    }

    fn deactivate(&mut self) {
        if let Some(caret) = &self.caret {
            let _ = host::storage::set(CARET_KEY, &serde_json::to_string(caret).unwrap_or_default());
        }
    }

    fn run_command(&mut self, id: &str, ctx: &Invocation, arg: Option<&str>) -> Result<Option<String>, Error> {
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
                self.documents.clear();
                post(&json!({"op": "changed"}));
                let name = file_name(&path);
                return Ok(Some(format!("{name} is now this project's main LaTeX file.")));
            }
            "clear-main" => {
                let root = ctx.project().ok_or("Open a project first.")?.root()?;
                host::storage::delete(&main_key(&root))?;
                self.documents.clear();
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
                let root = normalize(&document.root);
                let rc = own_config(&document.project, &root, &document.target);
                let args = latexmk::clean_args(&relative(&root, &document.target), rc.as_deref());
                let run = document.project.run_process(PROGRAM, &args, None)?;
                if run.status != Some(0) {
                    return Err(format!("latexmk could not clean up: {}", run.stderr.trim()).into());
                }
                return Ok(Some(format!("Removed the helper files of {}.", file_name(&document.target))));
            }
            "show-in-pdf" => return self.show_in_pdf(ctx),
            "count-words" => {
                let Document { project, target, .. } = Document::of(ctx)?;
                let count =
                    count_words(&project, &target).ok_or_else(|| format!("{} can't be read.", file_name(&target)))?;
                return Ok(Some(words_text(&count)));
            }
            "add-arxiv" => return library::add(ctx),
            // Buttons of notifications.
            "open-document" => host::open_editor(arg.ok_or("no document was named")?, None)?,
            "permissions" => host::open_permissions()?,
            _ => return Err(format!("unknown command {id}").into()),
        }
        Ok(None)
    }

    fn handle_events(&mut self, events: &[Event], _ctx: &Invocation) {
        let mut rests = false;
        for event in events {
            match event {
                Event::Timer(id) if id.starts_with(REVEAL) => tell("Show the PDF preview first."),
                Event::Timer(id) => self.poll(id),
                Event::FileSaved(path) if has_extension(path, &["tex", "bib", "sty", "cls"]) => {
                    self.save += 1;
                    rests = true;
                    if let Some(root) = host::project_of(path).and_then(|project| project.root().ok()) {
                        self.saves.insert(project_key(&root), self.save);
                    }
                    // Only pages on screen answer. The others catch up when they open again.
                    post(&json!({"op": "saved"}));
                }
                Event::ProjectClosed(root) => {
                    self.stop_where(|target, _| is_inside(target, root));
                }
                Event::Other { kind, data } if kind == "caret-moved" => {
                    let Ok(caret) = serde_json::from_str::<Caret>(data) else { continue };
                    // The event also comes when another tab is shown; a plugin woken by a file is not told of it.
                    if self.shown != caret.path {
                        self.shown.clone_from(&caret.path);
                        if has_extension(&caret.path, &["bib"]) {
                            library::notice(&caret.path, seconds());
                        }
                    }
                    if has_extension(&caret.path, &["tex"]) {
                        rests |= caret.settled;
                        self.caret = Some(caret);
                    }
                }
                Event::Other { kind, data } if kind == "task-cancelled" => {
                    let id: String = serde_json::from_str(data).unwrap_or_default();
                    self.stop_where(|_, run| run.id == id);
                }
                _ => {}
            }
        }
        if let (true, Some(caret)) = (rests, &self.caret) {
            // OpenIDEA waits only a moment for a card, so what it may need is read before.
            let settled = caret.settled;
            self.commands_of(&caret.path.clone());
            if settled {
                self.follow();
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
        let request: Value = serde_json::from_str(&message).map_err(|e| e.to_string())?;
        match request["op"].as_str() {
            Some("jump") => {
                let pdf = match request["pdf"].as_str() {
                    Some(pdf) => pdf.to_owned(),
                    None => ctx.editor().ok_or("no PDF is open")?.path(),
                };
                if let Some(message) = open_source(ctx, &normalize(&pdf), &request, &mut self.followed)? {
                    tell(&message);
                }
                return Ok(());
            }
            Some("dark") => {
                let on = request["on"] == true;
                let stored = host::storage::set(DARK_KEY, if on { "true" } else { "false" });
                for view in [VIEW, TAB] {
                    post_to(view, &json!({"op": "dark", "on": on}));
                }
                return stored;
            }
            Some("follow") => {
                let on = request["on"] == true;
                let stored = host::storage::set(FOLLOW_KEY, if on { "true" } else { "false" });
                post(&json!({"op": "follow", "on": on}));
                self.followed = None;
                self.follow();
                return stored;
            }
            Some("link") => {
                let url = request["url"].as_str().ok_or("the page sent no link")?;
                if host::open_url(url).is_err() {
                    tell(&format!("OpenIDEA only opens web links. This one goes to {url}"));
                }
                return Ok(());
            }
            Some("hello") => {
                post_to(view, &json!({"op": "dark", "on": is_on(DARK_KEY)}));
                return Ok(());
            }
            _ if view != VIEW => return Ok(()),
            _ => {}
        }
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
            "revealed" => {
                host::cancel_schedule(&format!("{REVEAL}{}", request["id"]));
                return Ok(());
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
                // Another program may have changed the files.
                self.words.remove(target);
                self.documents.clear();
                self.commands.clear();
                self.commands_of(&open_tex(ctx)?);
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

impl SyntaxProvider for Main {
    fn highlights(&mut self, _language: &str, text: &str) -> Vec<Token> {
        bib::highlights(text)
    }

    fn outline(&mut self, _language: &str, text: &str) -> Vec<Symbol> {
        bib::outline(text)
    }

    fn folding(&mut self, _language: &str, text: &str) -> Vec<Fold> {
        bib::folding(text)
    }
}

impl HoverProvider for Main {
    fn hover(&mut self, doc: &hover::Document, at: Position) -> Option<Hover> {
        let commands = self.commands_of(&doc.path);
        let formula = math::formula_at(&doc.text, text::offset(&doc.text, at)?, &commands)?;
        let card = math::card(&formula, &commands)?;
        let [start, end] = [formula.range.start, formula.range.end].map(|at| text::position(&doc.text, at));
        Some(Hover::new(card).range(Range::new(start, end)))
    }
}

register_plugin!(Main, views, syntax, hover);

impl Main {
    /// Compiles now, or once more after the running compile. An error says why it could not start.
    fn compile(&mut self, document: &Document, by_command: bool) -> Result<(), Error> {
        match self.jobs.request(&document.target) {
            Ask::Start => self.start(&document.project, &document.target, by_command),
            Ask::Queued => Ok(()),
        }
    }

    /// Marks the cursor's line in the preview, or says why it can't.
    fn show_in_pdf(&mut self, ctx: &Invocation) -> Result<Option<String>, Error> {
        let Document { project, target, .. } = Document::of(ctx)?;
        let open = normalize(&open_tex(ctx)?);
        let Some(caret) = self.caret.as_ref().filter(|caret| same(&normalize(&caret.path), &open)) else {
            return Ok(Some("Click in the text first, then try again.".into()));
        };
        let pdf = pdf_path(&target);
        if project.stat(&pdf).is_ok_and(|stat| stat.size > MOST_PDF_BYTES) {
            return Ok(Some("This PDF is too large for the side preview, so the place can't be shown.".into()));
        }
        let area = match place(&project, &target, &open, caret.line, LARGE_SYNC) {
            Ok(Some(area)) => area,
            Ok(None) => return Ok(Some("Nothing from this line is in the PDF.".into())),
            Err(message) => return Ok(Some(message.into())),
        };
        self.reveals += 1;
        let mut message = reveal(&target, &area);
        message["id"] = self.reveals.into();
        post(&message);
        host::schedule(&format!("{REVEAL}{}", self.reveals), ANSWER_MS)?;
        Ok(None)
    }

    /// Lets the preview show the cursor's line, if the user wants that. Where it can't, nothing is said.
    fn follow(&mut self) {
        let Some(caret) = self.caret.as_ref().filter(|_| is_on(FOLLOW_KEY)) else { return };
        let (open, line) = (normalize(&caret.path), caret.line);
        if self.followed.as_ref().is_some_and(|(file, last)| *last == line && same(file, &open)) {
            return;
        }
        let Some(target) = self.document_of(&open) else { return };
        // The PDF is about to change.
        if self.jobs.is_active(&target) {
            return;
        }
        self.followed = Some((open.clone(), line));
        let Some(project) = host::project_of(&open) else { return };
        if project.stat(&pdf_path(&target)).is_ok_and(|stat| stat.size > MOST_PDF_BYTES) {
            return;
        }
        if let Ok(Some(area)) = place(&project, &target, &open, line, LARGE_FOLLOWED_SYNC) {
            let mut message = reveal(&target, &area);
            message["follow"] = true.into();
            post(&message);
        }
    }

    /// Counted once for each save of a file in the project.
    fn words(&mut self, project: &Project, target: &str) -> Option<Count> {
        let save = self.saves.get(&project_key(&project.root().unwrap_or_default())).copied().unwrap_or(0);
        match self.words.get(target) {
            Some((counted, words)) if *counted == save => *words,
            _ => {
                let words = count_words(project, target);
                self.words.insert(target.to_owned(), (save, words));
                words
            }
        }
    }

    /// The main file of the document that the LaTeX file `path` belongs to. Looked for again after each save.
    fn document_of(&mut self, path: &str) -> Option<String> {
        let open = normalize(path);
        if let Some((_, target)) = self.documents.get(&open).filter(|(save, _)| *save == self.save) {
            return target.clone();
        }
        let target = host::project_of(path).and_then(|project| {
            let root = project.root().ok()?;
            find_document(&project, &root, &open).ok().filter(|target| is_inside(target, &root))
        });
        self.documents.insert(open, (self.save, target.clone()));
        target
    }

    /// The commands of that document. Read again after each save.
    fn commands_of(&mut self, path: &str) -> Rc<Commands> {
        let Some(target) = self.document_of(path) else { return Rc::default() };
        if let Some((_, commands)) = self.commands.get(&target).filter(|(save, _)| *save == self.save) {
            return commands.clone();
        }
        let Some(project) = host::project_of(path) else { return Rc::default() };
        let commands = Rc::new(commands::read(&target, &ProjectFiles { project: &project, tex: Vec::new() }));
        self.commands.insert(target, (self.save, commands.clone()));
        commands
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
        let stored = if outcome.end == End::Failed || !outcome.problems.is_empty() {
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
        let rc = own_config(project, &root, target);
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
        remember_folders(target, report::output_folders(output));
        let read = |path: &str| project.read_bytes(path).ok().map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
        let log = project.read_bytes(&log_path(target, "log")).unwrap_or_default();
        let mut problems = Vec::new();
        if !ok {
            problems = latexmk::parse_log(&log, folder(target));
            report::point_at_missing_files(&mut problems, read);
            for blg in report::failed_bibliographies(output, folder(target)) {
                // latexmk may not print every letter of the name; it is nearly always the document's own.
                let blg = project.read_bytes(&blg).or_else(|_| project.read_bytes(&log_path(target, "blg")));
                problems.extend(report::parse_blg(&blg.unwrap_or_default(), folder(target)));
            }
        }
        let unexplained = !ok && problems.is_empty();
        problems.extend(report::parse_warnings(&log, || {
            let fls = project.read_bytes(&log_path(target, "fls")).unwrap_or_default();
            report::sources(&fls, target)
                .into_iter()
                .filter_map(|path| Some((read(&path)?, path)))
                .map(|(text, path)| (path, text))
                .collect()
        }));
        let pdf = pdf_path(target);
        let message = if unexplained {
            Some(latexmk::explain_output(last_bytes(output, SHOWN_BYTES)))
        } else if ok && !is_inside(&pdf, &project.root().unwrap_or_default()) {
            Some(format!("LaTeX wrote {pdf}, which is outside the open project, so it can't be shown here."))
        } else {
            None
        };
        if let (Some(message), true) = (&message, by_command && !ok) {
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
        post_to(TAB, &json!({"op": "compiled", "name": file_name(&pdf)}));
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
    fn state(&mut self, project: &Project, target: &str) -> Value {
        let words = self.words(project, target);
        let pdf = pdf_path(target);
        let outcome = self.outcome(target);
        let status = match outcome.as_ref().map(|outcome| outcome.end) {
            _ if self.jobs.is_active(target) => "running",
            Some(End::Failed) => "failed",
            Some(End::Stopped) => "stopped",
            Some(End::Done) if self.is_stale(&project.root().unwrap_or_default(), target) => "stale",
            // Only stored for its warnings; the files may have changed while the plugin was not running.
            Some(End::Done) if !self.outcomes.contains_key(target) => "idle",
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
            "dark": is_on(DARK_KEY),
            "follow": is_on(FOLLOW_KEY),
            "words": words,
        })
    }
}

/// Where a line, counted from 0, is in the PDF of `target`, or why that can't be found. A sync file above `large` is
/// read in a task.
fn place(
    project: &Project,
    target: &str,
    open: &str,
    line: u32,
    large: usize,
) -> Result<Option<synctex::Area>, &'static str> {
    let sync = read_sync(project, &pdf_path(target))?;
    let _task = allow_time(&sync, large);
    synctex::area_of(&sync, folder(target), open, line + 1).map_err(sync_fault)
}

/// Asks the previews of `target` to mark a place.
fn reveal(target: &str, area: &synctex::Area) -> Value {
    json!({
        "op": "reveal",
        "target": target,
        "page": area.page,
        "x": area.x,
        "y": area.y,
        "width": area.width,
        "height": area.height,
    })
}

/// The word that was double-clicked, in the printed text around it.
#[derive(Deserialize)]
struct Word {
    text: String,
    start: usize,
    end: usize,
}

/// Opens the source of the clicked point, and notes the line in `went`, or says why it can't. Where nothing is printed
/// there is nothing to say.
fn open_source(
    ctx: &Invocation,
    pdf: &str,
    click: &Value,
    went: &mut Option<(String, u32)>,
) -> Result<Option<String>, Error> {
    let project = ctx.project().ok_or("Open a project first.")?;
    let place = |key: &str| click[key].as_f64().ok_or_else(|| format!("the page sent no {key}"));
    let (page, x, y) = (place("page")? as u32, place("x")?, place("y")?);
    let spot = read_sync(&project, pdf).and_then(|sync| {
        let _task = allow_time(&sync, LARGE_SYNC);
        synctex::source_at(&sync, page, x, y).map_err(sync_fault)
    });
    let spot = match spot {
        Ok(Some(spot)) => spot,
        Ok(None) => return Ok(None),
        Err(message) => return Ok(Some(message.into())),
    };
    let Some(file) = find_source(&project, pdf, &spot)? else {
        let name = file_name(&spot.file);
        return Ok(Some(format!("This part comes from a file outside the project: {name}.")));
    };
    // With unsaved changes, as the editor has it.
    let source = project.read_file(&file).unwrap_or_default();
    let word = serde_json::from_value::<Word>(click["word"].clone()).ok().and_then(|word| {
        find::find(&source, spot.line, &find::Click { text: &word.text, from: word.start, to: word.end })
    });
    // The cursor comes to rest there, and the PDF should stay where the user clicked.
    let last = u32::try_from(source.matches('\n').count()).unwrap_or(u32::MAX);
    let line = word.as_ref().map_or(spot.line.saturating_sub(1), |word| word.start.line);
    *went = Some((normalize(&file), line.min(last)));
    match word {
        Some(word) => host::open_editor(&file, Some(word))?,
        None => host::open_location(&file, spot.line.saturating_sub(1), 0)?,
    }
    Ok(None)
}

/// The project's file that a sync file means, though the project may have been moved or copied since.
fn find_source(project: &Project, pdf: &str, spot: &synctex::Spot) -> Result<Option<String>, Error> {
    let now = synctex::moved(&spot.file, &spot.root, &document_folder(pdf));
    if project.exists(&now).unwrap_or(false) {
        return Ok(Some(now));
    }
    let files = ProjectFiles::new(project)?;
    let only = |fits: &dyn Fn(&str) -> bool| {
        let mut found = files.tex.iter().filter(|file| fits(file));
        found.next().filter(|_| found.next().is_none()).cloned()
    };
    // The sync file does not tell letters outside the system's code page.
    Ok(only(&|file| synctex::is_like(&now, file))
        .or_else(|| project.exists(&spot.file).unwrap_or(false).then(|| spot.file.clone()))
        .or_else(|| only(&|file| synctex::names(&spot.file, &spot.root, file))))
}

/// The folder of the document that was compiled to `pdf`: the PDF's own, unless latexmk is configured otherwise.
fn document_folder(pdf: &str) -> String {
    let moved = host::storage::keys(PLACES).unwrap_or_default();
    let target = moved.iter().filter_map(|key| key.strip_prefix(PLACES)).find(|target| same(&pdf_path(target), pdf));
    folder(target.unwrap_or(pdf)).to_owned()
}

/// Lets a call that reads `sync` go on for as long as it needs when that is `large`. Hold on to what it returns.
fn allow_time(sync: &[u8], large: usize) -> Option<Task> {
    (sync.len() > large).then(|| host::begin_task("Finding the place in the PDF", false))
}

/// The sync file that LaTeX wrote beside `pdf`, or the kept one of the PDF that is shown, or why there is none to use.
fn read_sync(project: &Project, pdf: &str) -> Result<Vec<u8>, &'static str> {
    let path = with_extension(pdf, "synctex.gz");
    if project.stat(&path).is_ok_and(|stat| stat.size > MOST_PDF_BYTES) {
        return Err(sync_fault(synctex::Fault::TooLarge));
    }
    let links = project.read_bytes(&path).ok().filter(|links| !links.is_empty());
    links.or_else(|| kept_links(project, pdf)).ok_or(NO_LINK)
}

/// Only when the kept PDF is the one that is shown.
fn kept_links(project: &Project, pdf: &str) -> Option<Vec<u8>> {
    let is_another = |bytes: Vec<u8>| pdf::is_whole(&bytes) && kept::read(pdf).is_none_or(|kept| kept != bytes);
    if project.read_bytes(pdf).is_ok_and(is_another) { None } else { kept::read_links(pdf) }
}

/// The words of a document and the files it includes, or none when it can't be read.
fn count_words(project: &Project, target: &str) -> Option<Count> {
    let files = ProjectFiles { project, tex: Vec::new() };
    let texts: Vec<String> = target::parts(target, &files).iter().filter_map(|path| files.read(path)).collect();
    let mut count = Count::default();
    for text in &texts {
        count += words::count(text);
    }
    (!texts.is_empty()).then_some(count)
}

fn words_text(count: &Count) -> String {
    let total = count.total();
    format!(
        "{} {}: {} in the text, {} in headings, {} in captions and footnotes.",
        thousands(total),
        if total == 1 { "word" } else { "words" },
        thousands(count.text),
        thousands(count.headings),
        thousands(count.notes)
    )
}

/// `1234` as `1,234`.
fn thousands(number: u32) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// The time, in seconds since 1970.
fn seconds() -> u64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    now.map_or(0, |time| time.as_secs())
}

/// Whether the user turned on what is stored as `key`.
fn is_on(key: &str) -> bool {
    host::storage::get(key).ok().flatten().as_deref() == Some("true")
}

/// Answers the user where no command can.
fn tell(message: &str) {
    host::notify(NotificationLevel::Info, "LaTeX Live Preview", message);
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

/// The latexmk configuration in the document's own folder: latexmk only looks for one where it is started.
fn own_config(project: &Project, root: &str, target: &str) -> Option<String> {
    let dir = folder(target);
    [".latexmkrc", "latexmkrc"]
        .iter()
        .map(|name| format!("{dir}/{name}"))
        .find(|rc| !same(dir, root) && project.exists(rc).unwrap_or(false))
        .map(|rc| relative(root, &rc))
}

/// The folders of a document's PDF and of its log, when a `.latexmkrc` moves them.
#[derive(Default, PartialEq, Serialize, Deserialize)]
struct Places {
    pdf: String,
    log: String,
}

fn places(target: &str) -> Places {
    let text = host::storage::get(&places_key(target)).ok().flatten();
    text.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

/// What latexmk did not say stays as it was: it names only the PDF when there was nothing to do.
fn remember_folders(target: &str, told: report::Folders) {
    let before = places(target);
    let now = Places {
        pdf: told.pdf.unwrap_or_else(|| before.pdf.clone()),
        log: told.log.unwrap_or_else(|| before.log.clone()),
    };
    if now == before {
        return;
    }
    let key = places_key(target);
    let stored = if now == Places::default() {
        host::storage::delete(&key)
    } else {
        host::storage::set(&key, &serde_json::to_string(&now).unwrap_or_default())
    };
    if let Err(error) = stored {
        host::log(LogLevel::Warn, &format!("could not remember where the PDF is: {error}"));
    }
}

/// `abc.tex` gives `abc.pdf`, in the same folder unless latexmk is configured otherwise.
fn pdf_path(target: &str) -> String {
    beside(target, &places(target).pdf, "pdf")
}

fn log_path(target: &str, extension: &str) -> String {
    beside(target, &places(target).log, extension)
}

fn beside(target: &str, dir: &str, extension: &str) -> String {
    let file = with_extension(file_name(target), extension);
    format!("{}/{file}", join(folder(target), dir))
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
        // TexLab marks what is undefined while you type.
        if let (Some(file), Some(line), false) = (&problem.file, problem.line, problem.warning) {
            let text = project.read_bytes(file).unwrap_or_default();
            let text = String::from_utf8_lossy(&text);
            // Biber counts one line more than a file has when an entry never ends.
            let line = line.min(text.lines().count().max(1) as u32).saturating_sub(1);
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

/// Why a jump can't be made with this sync file.
fn sync_fault(fault: synctex::Fault) -> &'static str {
    match fault {
        synctex::Fault::Damaged => NO_LINK,
        synctex::Fault::TooLarge => "The link data of this PDF is too large to read.",
    }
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
    post_to(VIEW, message);
}

fn post_to(view: &str, message: &Value) {
    if let Err(error) = host::post_view_message(view, &message.to_string()) {
        host::log(LogLevel::Warn, &format!("could not reach the preview: {error}"));
    }
}

fn main_key(root: &str) -> String {
    format!("main:{}", normalize(root))
}

fn failed_key(target: &str) -> String {
    format!("failed:{target}")
}

fn places_key(target: &str) -> String {
    format!("{PLACES}{target}")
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
    use openidea_plugin::ProcessOutput;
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
        messages_to(mock, VIEW)
    }

    fn messages_to(mock: &MockHost, wanted: &str) -> Vec<Value> {
        let sent = mock.view_messages();
        sent.iter().filter(|(view, _)| view == wanted).map(|(_, text)| serde_json::from_str(text).unwrap()).collect()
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

    /// Adds to what the running compiles printed.
    fn say(main: &mut Main, text: &str) {
        for (_, run) in main.jobs.running() {
            run.tail.push_str(text);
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
    fn warnings_are_listed_after_a_good_compile_and_outlive_the_plugin() {
        let (mock, mut main) = (ide(), Main::default());
        send(&mut main, &mock, json!({"op": "compile", "from": "p"}));
        let log = b"LaTeX Warning: Citation `foo' on page 1 undefined on input line 3.\n";
        mock.add_file_bytes("/project/abc.log", log);
        mock.add_file_bytes("/project/abc.tex", b"\n\n\\cite{foo}\n");
        end(&mut main, &mock, 0);
        let warning =
            json!([{"file": "/project/abc.tex", "line": 3, "message": "Undefined citation: foo", "warning": true}]);
        assert_eq!((&last_state(&mock)["status"], &last_state(&mock)["problems"]), (&json!("done"), &warning));
        // TexLab marks these in the editor already.
        assert!(mock.diagnostics().get("/project/abc.tex").is_none_or(Vec::is_empty));

        let mut main = Main::default();
        send(&mut main, &mock, json!({"op": "open", "from": "p"}));
        let state = last_state(&mock);
        assert_eq!((&state["status"], &state["problems"]), (&json!("idle"), &warning), "it may have changed since");
    }

    #[test]
    fn a_warning_in_an_included_file_opens_that_file() {
        let (mock, mut main) = (ide(), Main::default());
        send(&mut main, &mock, json!({"op": "compile", "from": "p"}));
        mock.add_file_bytes("/project/abc.log", b"LaTeX Warning: Reference `x' on page 1 undefined on input line 1.\n");
        mock.add_file_bytes("/project/abc.fls", b"INPUT abc.tex\nINPUT ./ch/one.tex\n");
        mock.add_file_bytes("/project/ch/one.tex", b"\\ref{x}");
        end(&mut main, &mock, 0);
        assert_eq!(last_state(&mock)["problems"][0]["file"], "/project/ch/one.tex");
    }

    #[test]
    fn a_broken_bib_entry_is_shown_and_marked_in_the_bib_file() {
        let (mock, mut main) = (ide(), Main::default());
        send(&mut main, &mock, json!({"op": "compile", "from": "p"}));
        mock.add_file_bytes("/project/abc.blg", b"I was expecting a `,' or a `}'---line 2 of file r.bib\n");
        mock.add_file_bytes("/project/r.bib", b"@book{k,\n  year=1 title=2}\n");
        say(&mut main, "  bibtex abc: Bibtex errors: See file 'abc.blg'\n");
        end(&mut main, &mock, 1);
        let state = last_state(&mock);
        assert_eq!((&state["status"], &state["message"]), (&json!("failed"), &Value::Null));
        assert_eq!(
            (&state["problems"][0]["file"], &state["problems"][0]["line"]),
            (&json!("/project/r.bib"), &json!(2))
        );
        assert_eq!(mock.diagnostics()["/project/r.bib"].len(), 1);
    }

    #[test]
    fn a_failure_with_only_warnings_still_shows_what_latexmk_said() {
        let (mock, mut main) = (ide(), Main::default());
        send(&mut main, &mock, json!({"op": "compile", "from": "p"}));
        mock.add_file_bytes("/project/abc.log", b"LaTeX Warning: Reference `x' on page 1 undefined on input line 1.\n");
        end(&mut main, &mock, 1);
        let state = last_state(&mock);
        assert!(state["message"].is_string() && state["problems"][0]["warning"] == true);
    }

    #[test]
    fn a_missing_package_is_marked_where_it_is_loaded() {
        let (mock, mut main) = (ide(), Main::default());
        send(&mut main, &mock, json!({"op": "compile", "from": "p"}));
        mock.add_file_bytes("/project/abc.tex", b"\\documentclass{article}\n\\usepackage{nopkg}\n\\begin{document}\n");
        let log = b"! LaTeX Error: File `nopkg.sty' not found.\n\n./abc.tex:3: Emergency stop.\n";
        mock.add_file_bytes("/project/abc.log", log);
        end(&mut main, &mock, 1);
        assert_eq!(last_state(&mock)["problems"].as_array().unwrap().len(), 1);
        assert_eq!(mock.diagnostics()["/project/abc.tex"][0].range.start.line, 1);
    }

    #[test]
    fn an_error_after_the_last_line_is_marked_on_it() {
        let (mock, mut main) = (ide(), Main::default());
        send(&mut main, &mock, json!({"op": "compile", "from": "p"}));
        mock.add_file_bytes("/project/abc.log", b"./abc.tex:9: Oops.\n");
        end(&mut main, &mock, 1);
        assert_eq!(mock.diagnostics()["/project/abc.tex"][0].range.start.line, 3);
    }

    #[test]
    fn a_configured_output_folder_is_learned_and_remembered() {
        let (mock, mut main) = (ide(), Main::default());
        send(&mut main, &mock, json!({"op": "compile", "from": "p"}));
        mock.add_file("/project/build/pdf/abc.pdf", "");
        mock.add_file_bytes("/project/build/aux/abc.log", b"./abc.tex:3: Oops.\n");
        let told =
            "Latexmk: Getting log file 'build/aux/abc.log'\nLatexmk: All targets (build/pdf/abc.pdf) are up-to-date\n";
        say(&mut main, told);
        end(&mut main, &mock, 1);
        let state = last_state(&mock);
        assert_eq!((&state["pdf"], &state["hasPdf"]), (&json!("/project/build/pdf/abc.pdf"), &json!(true)));
        assert_eq!(state["problems"][0]["message"], "Oops.");

        let mut main = Main::default();
        send(&mut main, &mock, json!({"op": "open", "from": "p"}));
        assert_eq!(last_state(&mock)["pdf"], "/project/build/pdf/abc.pdf");
        // The configuration was removed again.
        send(&mut main, &mock, json!({"op": "compile", "from": "p"}));
        say(&mut main, "Latexmk: Getting log file 'abc.log'\nLatexmk: All targets (abc.pdf) are up-to-date\n");
        end(&mut main, &mock, 0);
        assert_eq!(last_state(&mock)["pdf"], "/project/abc.pdf");
        assert!(!mock.storage().keys().any(|key| key.starts_with("out:")));
    }

    #[test]
    fn cleaning_follows_the_document_folders_configuration() {
        let (mock, mut main) = (ide(), Main::default());
        open_document(&mock, "/project/ch/a.tex");
        mock.add_file("/project/ch/.latexmkrc", "$out_dir = 'build';");
        mock.on_process(PROGRAM, |_, _| Ok(ProcessOutput { status: Some(0), ..Default::default() }));
        main.run_command("clean", &mock.invocation(), None).unwrap();
        assert_eq!(mock.process_runs()[0].args, ["-r", "ch/.latexmkrc", "-cd", "-c", "ch/a.tex"]);
    }

    #[test]
    fn open_pdf_tabs_hear_of_each_finished_compile() {
        let (mock, mut main) = (ide(), Main::default());
        send(&mut main, &mock, json!({"op": "compile", "from": "p"}));
        assert!(messages_to(&mock, TAB).is_empty());
        end(&mut main, &mock, 0);
        assert_eq!(messages_to(&mock, TAB), [json!({"op": "compiled", "name": "abc.pdf"})]);
    }

    #[test]
    fn a_pdf_written_outside_the_project_is_explained() {
        let (mock, mut main) = (ide(), Main::default());
        send(&mut main, &mock, json!({"op": "compile", "from": "p"}));
        say(&mut main, "Latexmk: All targets (/tmp/out/abc.pdf) are up-to-date\n");
        end(&mut main, &mock, 0);
        let state = last_state(&mock);
        assert_eq!((&state["status"], &state["hasPdf"]), (&json!("done"), &json!(false)));
        assert!(state["message"].as_str().unwrap().contains("/tmp/out/abc.pdf"));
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
    fn a_web_link_of_the_pdf_opens_in_the_browser() {
        let (mock, mut main) = (ide(), Main::default());
        let url = "https://example.com/a?b=1&c=2#d";
        for view in [VIEW, TAB] {
            let message = json!({"op": "link", "url": url}).to_string();
            main.handle(view, ViewEvent::Message(message), &mock.invocation()).unwrap();
        }
        assert_eq!(mock.opened_urls(), [url, url]);
        assert!(told(&mock).is_empty());
    }

    #[test]
    fn a_link_that_is_not_for_the_browser_is_shown() {
        let (mock, mut main) = (ide(), Main::default());
        send(&mut main, &mock, json!({"op": "link", "url": "mailto:a@example.com"}));
        assert!(mock.opened_urls().is_empty());
        assert_eq!(told(&mock), ["OpenIDEA only opens web links. This one goes to mailto:a@example.com"]);
    }

    #[test]
    fn a_pdf_opens_in_its_own_tab() {
        let (mock, mut main) = (ide(), Main::default());
        mock.add_file("/project/abc.pdf", "");
        send(&mut main, &mock, json!({"op": "tab", "from": "p", "pdf": "/project/abc.pdf"}));
        assert_eq!(mock.invocation().editor().unwrap().path(), "/project/abc.pdf");
    }

    /// a.tex has line 3 at the top of page 1 and line 5 on page 2; ch/one.tex has line 7 below; then a package.
    /// The card at the first `at` in the open file, whose text on disk may differ.
    fn card(main: &mut Main, path: &str, text: &str, at: &str) -> Option<Hover> {
        let doc = hover::Document { path: path.into(), language: "latex".into(), version: 1, text: text.to_owned() };
        main.hover(&doc, openidea_plugin::text::position(text, text.find(at).expect(at)))
    }

    fn drawn(tex: &str) -> String {
        format!("```math\n{tex}\n```")
    }

    #[test]
    fn a_formula_is_drawn_with_unsaved_changes() {
        let (_mock, mut main) = (ide(), Main::default());
        let hover = card(&mut main, "/project/abc.tex", "One\nế $$a\n+b$$ two", "+b").unwrap();
        assert_eq!(hover.markdown, drawn("a\n+b"));
        assert_eq!(hover.range, Some(Range::new(Position::new(1, 2), Position::new(2, 4))));
        assert!(card(&mut main, "/project/abc.tex", "One\nế $$a\n+b$$ two", "One").is_none());
    }

    #[test]
    fn a_chapter_uses_its_documents_commands() {
        let (mock, mut main) = (compiled_ide(), Main::default());
        mock.add_file_bytes("/project/own.sty", br"\newcommand{\x}{own}");
        let text = "\\documentclass{article}\n\\usepackage{own}\\newcommand{\\y}{main}\\include{ch/one}\n";
        mock.add_file_bytes("/project/a.tex", text.as_bytes());
        let hover = card(&mut main, "/project/ch/one.tex", r"$$\x\y$$", "x").unwrap();
        assert_eq!(hover.markdown, drawn("\\def\\x{own}\\def\\y{main}\n\\x\\y"));
    }

    #[test]
    fn commands_are_read_when_the_cursor_rests() {
        let (mock, mut main) = (ide(), Main::default());
        let define = |body: &str| {
            let text = format!("\\documentclass{{article}}\\newcommand{{\\x}}{{{body}}}");
            mock.add_file_bytes("/project/abc.tex", text.as_bytes());
        };
        let shown = |main: &mut Main| card(main, "/project/abc.tex", r"$$\x$$", "x").unwrap().markdown;
        define("1");
        point_at(&mut main, &mock, "/project/abc.tex", 0);
        define("2");
        assert_eq!(shown(&mut main), drawn("\\def\\x{1}\n\\x"), "nothing is read for the card itself");
        save(&mut main, &mock, "/project/abc.tex");
        assert_eq!(shown(&mut main), drawn("\\def\\x{2}\n\\x"));
        // Another program can change files too; a page that opens says so.
        define("3");
        send(&mut main, &mock, json!({"op": "open", "from": "p"}));
        define("4");
        assert_eq!(shown(&mut main), drawn("\\def\\x{3}\n\\x"));
    }

    #[test]
    fn a_new_main_file_brings_its_commands() {
        let (mock, mut main) = (compiled_ide(), Main::default());
        mock.add_file_bytes("/project/abc.tex", br"\documentclass{article}\newcommand{\x}{abc}");
        let shown = |main: &mut Main| card(main, "/project/ch/one.tex", r"$$\x$$", "x").unwrap().markdown;
        assert_eq!(shown(&mut main), drawn("\\x"));
        mock.open_editor("/project/abc.tex", "latex", DOC, &[]);
        main.run_command("set-main", &mock.invocation(), None).unwrap();
        assert_eq!(shown(&mut main), drawn("\\def\\x{abc}\n\\x"));
        main.run_command("clear-main", &mock.invocation(), None).unwrap();
        assert_eq!(shown(&mut main), drawn("\\x"));
    }

    #[test]
    fn a_file_without_a_project_still_has_cards() {
        let (mock, mut main) = (ide(), Main::default());
        mock.set_project_root(None);
        assert_eq!(card(&mut main, "/other/x.tex", "$$a$$", "a").unwrap().markdown, drawn("a"));
    }

    const PAGES: &str = "{1\n(1,3:100p,100p:200p,10p,2p\nx1,3:120p,100p\n)\n(2,7:100p,200p:200p,10p,2p\nx2,7:120p,200p\n)\n\
        Input:3:/texlive/tex/article.cls\n(3,9:100p,300p:200p,10p,2p\nx3,9:120p,300p\n)\n}1\n\
        {2\n(1,5:100p,100p:200p,10p,2p\nx1,5:120p,100p\n)\n}2\n";

    /// An IDE with a.tex open, which includes ch/one.tex and is compiled.
    fn compiled_ide() -> MockHost {
        let mock = ide();
        open_document(&mock, "/project/ch/one.tex");
        open_document(&mock, "/project/a.tex");
        for (path, text) in [
            ("/project/ch/one.tex", "\\section{Two words}\nIn the chapter.\\footnote{A note}\n"),
            ("/project/a.tex", "\\documentclass{article}\n\\begin{document}\nHi\n\\include{ch/one}\n\\end{document}\n"),
        ] {
            mock.add_file(path, text);
            mock.add_file_bytes(path, text.as_bytes());
        }
        mock.add_file_bytes("/project/a.synctex.gz", &synctex::tests::pack_in("/project", PAGES));
        mock.add_file_bytes("/project/a.pdf", PDF);
        mock
    }

    fn point_at(main: &mut Main, mock: &MockHost, path: &str, line: u32) {
        let data = json!({"path": path, "line": line, "col": 0, "settled": true}).to_string();
        main.handle_events(&[Event::Other { kind: "caret-moved".into(), data }], &mock.invocation());
    }

    fn show(main: &mut Main, mock: &MockHost) -> Option<String> {
        main.run_command("show-in-pdf", &mock.invocation(), None).unwrap()
    }

    fn reveals(mock: &MockHost) -> Vec<Value> {
        messages(mock).into_iter().filter(|m| m["op"] == "reveal").collect()
    }

    fn told(mock: &MockHost) -> Vec<String> {
        mock.notifications().iter().map(|shown| shown.body.clone()).collect()
    }

    #[test]
    fn show_in_pdf_sends_the_place_of_the_cursors_line() {
        let (mock, mut main) = (compiled_ide(), Main::default());
        point_at(&mut main, &mock, "/project/a.tex", 4);
        assert_eq!(show(&mut main, &mock), None);
        let place = &reveals(&mock)[0];
        assert_eq!((&place["target"], &place["page"]), (&json!("/project/a.tex"), &json!(2)));
        let near = |key: &str, wanted: f64| (place[key].as_f64().unwrap() - wanted).abs() < 0.1;
        assert!(near("x", 120.0) && near("y", 90.0) && near("width", 180.0) && near("height", 12.0), "{place}");
        point_at(&mut main, &mock, "/project/a.tex", 2);
        show(&mut main, &mock);
        assert_ne!(reveals(&mock)[1]["id"], place["id"]);
    }

    #[test]
    fn a_chapter_is_shown_in_its_documents_pdf() {
        let (mock, mut main) = (compiled_ide(), Main::default());
        mock.open_editor("/project/ch/one.tex", "latex", "", &[]);
        point_at(&mut main, &mock, "/project/ch/one.tex", 0);
        assert_eq!(show(&mut main, &mock), None);
        let place = &reveals(&mock)[0];
        assert_eq!((&place["target"], &place["page"]), (&json!("/project/a.tex"), &json!(1)));
        assert!((place["y"].as_f64().unwrap() - 190.0).abs() < 0.1);
    }

    #[test]
    fn a_pdf_in_another_folder_has_its_sync_data_there() {
        let (mock, mut main) = (compiled_ide(), Main::default());
        mock.add_file_bytes("/project/a.synctex.gz", b"");
        mock.add_file_bytes("/project/out/a.synctex.gz", &synctex::tests::pack_in("/project", PAGES));
        host::storage::set("out:/project/a.tex", &json!({"pdf": "out", "log": ""}).to_string()).unwrap();
        point_at(&mut main, &mock, "/project/a.tex", 2);
        assert_eq!(show(&mut main, &mock), None);
        assert_eq!(reveals(&mock).len(), 1);
    }

    const NO_CURSOR: &str = "Click in the text first, then try again.";

    #[test]
    fn without_a_cursor_it_says_where_to_click() {
        let (mock, mut main) = (compiled_ide(), Main::default());
        assert_eq!(show(&mut main, &mock).as_deref(), Some(NO_CURSOR));
        assert!(reveals(&mock).is_empty() && mock.timers().is_empty());
    }

    #[test]
    fn a_cursor_in_another_file_is_not_used() {
        let (mock, mut main) = (compiled_ide(), Main::default());
        point_at(&mut main, &mock, "/project/ch/one.tex", 6);
        assert_eq!(show(&mut main, &mock).as_deref(), Some(NO_CURSOR));
        // A file of another kind does not replace the last place in a LaTeX file.
        point_at(&mut main, &mock, "/project/a.tex", 2);
        point_at(&mut main, &mock, "/project/refs.bib", 8);
        assert_eq!(show(&mut main, &mock), None);
    }

    #[test]
    fn the_cursor_outlives_the_plugin() {
        let (mock, mut main) = (compiled_ide(), Main::default());
        main.activate(&mock.context("deogm2911.latex")).unwrap();
        assert!(mock.subscriptions().contains(&EventKind::CaretMoved));
        point_at(&mut main, &mock, "/project/a.tex", 4);
        main.deactivate();
        let mut main = Main::default();
        main.activate(&mock.context("deogm2911.latex")).unwrap();
        assert_eq!(show(&mut main, &mock), None);
        assert_eq!(reveals(&mock)[0]["page"], 2);
    }

    #[test]
    fn a_pdf_without_sync_data_is_explained() {
        let (mock, mut main) = (compiled_ide(), Main::default());
        point_at(&mut main, &mock, "/project/a.tex", 2);
        let whole = synctex::tests::pack_in("/project", PAGES);
        for data in [&b""[..], b"not gzip", &whole[..whole.len() / 2]] {
            mock.add_file_bytes("/project/a.synctex.gz", data);
            let expected = "This PDF has no link to its source. Compile it here first.";
            assert_eq!(show(&mut main, &mock).as_deref(), Some(expected));
            send(
                &mut main,
                &mock,
                json!({"op": "jump", "from": "p", "pdf": "/project/a.pdf", "page": 1, "x": 150, "y": 95}),
            );
            assert_eq!(told(&mock).pop().as_deref(), Some(expected));
        }
        assert!(mock.opened_locations().is_empty());
    }

    #[test]
    fn a_bibliography_on_its_own_is_told_about_when_it_is_shown() {
        let (mock, mut main) = (compiled_ide(), Main::default());
        mock.set_program_state("texlab", ProgramState::Ready);
        point_at(&mut main, &mock, "/project/a.tex", 2);
        mock.open_editor("/project/refs.bib", "bibtex", "", &[]);
        point_at(&mut main, &mock, "/project/refs.bib", 0);
        point_at(&mut main, &mock, "/project/refs.bib", 1);
        assert_eq!(mock.notifications().len(), 1);
        assert_eq!(main.caret.as_ref().unwrap().path, "/project/a.tex");
        main.run_command("open-document", &mock.invocation(), Some("/project/a.tex")).unwrap();
        assert_eq!(mock.invocation().editor().unwrap().path(), "/project/a.tex");
        main.run_command("permissions", &mock.invocation(), None).unwrap();
        assert_eq!(mock.opened_permissions(), 1);
    }

    /// Compiles a.tex, which has a PDF, and ends as LaTeX does after a fatal error.
    fn fail_fatally(main: &mut Main, mock: &MockHost, removes_pdf: bool) {
        mock.open_editor("/project/a.tex", "latex", DOC, &[]);
        main.run_command("compile", &mock.invocation(), None).unwrap();
        if removes_pdf {
            lose(mock, "/project/a.pdf");
        }
        lose(mock, "/project/a.synctex.gz");
        end(main, mock, 1);
    }

    #[test]
    fn jumps_work_after_a_fatal_error() {
        for removes_pdf in [true, false] {
            let (mock, mut main) = (compiled_ide(), Main::default());
            mock.add_file_bytes("/project/a.pdf", PDF);
            // More than once: what is kept must not be replaced by nothing.
            for _ in 0..3 {
                fail_fatally(&mut main, &mock, removes_pdf);
            }
            send(&mut main, &mock, jump(95));
            assert_eq!(mock.opened_locations(), [("/project/a.tex".into(), 2, 0)]);
            point_at(&mut main, &mock, "/project/a.tex", 2);
            mock.open_editor("/project/a.tex", "latex", DOC, &[]);
            assert_eq!(main.run_command("show-in-pdf", &mock.invocation(), None).unwrap(), None);
        }
    }

    #[test]
    fn kept_links_are_only_for_the_kept_pdf() {
        let (mock, mut main) = (compiled_ide(), Main::default());
        mock.add_file_bytes("/project/a.pdf", PDF);
        fail_fatally(&mut main, &mock, true);
        // Another program wrote a PDF without link data.
        let other = b"%PDF-1.5 other pages\n%%EOF\n";
        mock.add_file_bytes("/project/a.pdf", other);
        send(&mut main, &mock, jump(95));
        assert_eq!(told(&mock).last().unwrap(), NO_LINK);
        let before = told(&mock).len();
        // It is kept from the next compile on, still without links.
        fail_fatally(&mut main, &mock, true);
        send(&mut main, &mock, jump(95));
        assert_eq!(told(&mock)[before..].last().unwrap(), NO_LINK);
        assert!(mock.opened_locations().is_empty());
    }

    #[test]
    fn link_data_that_is_too_large_is_explained() {
        assert_eq!(sync_fault(synctex::Fault::TooLarge), "The link data of this PDF is too large to read.");
        let (mock, mut main) = (compiled_ide(), Main::default());
        mock.add_file("/project/a.synctex.gz", &" ".repeat(MOST_PDF_BYTES as usize + 1));
        point_at(&mut main, &mock, "/project/a.tex", 2);
        assert_eq!(show(&mut main, &mock).as_deref(), Some("The link data of this PDF is too large to read."));
    }

    #[test]
    fn a_line_after_the_last_text_is_explained() {
        let (mock, mut main) = (compiled_ide(), Main::default());
        point_at(&mut main, &mock, "/project/a.tex", 5);
        assert_eq!(show(&mut main, &mock).as_deref(), Some("Nothing from this line is in the PDF."));
    }

    #[test]
    fn a_hidden_preview_is_explained_and_an_answered_one_is_not() {
        let (mock, mut main) = (compiled_ide(), Main::default());
        point_at(&mut main, &mock, "/project/a.tex", 2);
        show(&mut main, &mock);
        assert_eq!(mock.timers().values().copied().collect::<Vec<_>>(), [1000]);
        send(&mut main, &mock, json!({"op": "revealed", "from": "p", "id": reveals(&mock)[0]["id"]}));
        assert!(mock.timers().is_empty() && told(&mock).is_empty());
        show(&mut main, &mock);
        let timer = mock.timers().into_keys().next().unwrap();
        fire(&mut main, &mock, &timer);
        assert_eq!(told(&mock), ["Show the PDF preview first."]);
    }

    fn jump(y: u32) -> Value {
        json!({"op": "jump", "from": "p", "pdf": "/project/a.pdf", "page": 1, "x": 150, "y": y})
    }

    fn follow(main: &mut Main, mock: &MockHost, on: bool) {
        send(main, mock, json!({"op": "follow", "from": "p", "on": on}));
    }

    /// The pages that following went to, and nothing else was done for it.
    fn followed(mock: &MockHost) -> Vec<u64> {
        assert!(told(mock).is_empty() && mock.timers().is_empty());
        let reveals = reveals(mock);
        assert!(reveals.iter().all(|place| place["follow"] == true && place["target"] == "/project/a.tex"));
        reveals.iter().map(|place| place["page"].as_u64().unwrap()).collect()
    }

    #[test]
    fn following_sends_each_new_line_once() {
        let (mock, mut main) = (compiled_ide(), Main::default());
        follow(&mut main, &mock, true);
        for line in [4, 4, 2, 2, 4] {
            point_at(&mut main, &mock, "/project/a.tex", line);
        }
        assert_eq!(followed(&mock), [2, 1, 2]);
        point_at(&mut main, &mock, "/project/ch/one.tex", 4);
        assert_eq!(followed(&mock).len(), 4, "the same line of another file is another place");
    }

    #[test]
    fn nothing_is_sent_while_it_is_off() {
        let (mock, mut main) = (compiled_ide(), Main::default());
        point_at(&mut main, &mock, "/project/a.tex", 4);
        follow(&mut main, &mock, true);
        follow(&mut main, &mock, false);
        point_at(&mut main, &mock, "/project/a.tex", 2);
        assert_eq!(followed(&mock), [2]);
    }

    #[test]
    fn a_moving_cursor_is_not_followed() {
        let (mock, mut main) = (compiled_ide(), Main::default());
        follow(&mut main, &mock, true);
        for settled in [false, true] {
            let data = json!({"path": "/project/a.tex", "line": 4, "col": 0, "settled": settled}).to_string();
            main.handle_events(&[Event::Other { kind: "caret-moved".into(), data }], &mock.invocation());
            assert_eq!(followed(&mock).len(), usize::from(settled));
        }
    }

    #[test]
    fn turning_it_on_goes_to_the_cursor() {
        let (mock, mut main) = (compiled_ide(), Main::default());
        point_at(&mut main, &mock, "/project/a.tex", 4);
        for times in 1..3 {
            follow(&mut main, &mock, true);
            assert_eq!(followed(&mock).len(), times);
            follow(&mut main, &mock, false);
        }
    }

    #[test]
    fn the_choice_to_follow_is_remembered() {
        let (mock, mut main) = (compiled_ide(), Main::default());
        send(&mut main, &mock, json!({"op": "open", "from": "p"}));
        assert_eq!(last_state(&mock)["follow"], false);
        follow(&mut main, &mock, true);
        assert!(messages(&mock).contains(&json!({"op": "follow", "on": true})));
        let mut main = Main::default();
        send(&mut main, &mock, json!({"op": "open", "from": "p"}));
        assert_eq!(last_state(&mock)["follow"], true);
        point_at(&mut main, &mock, "/project/a.tex", 4);
        assert_eq!(followed(&mock), [2]);
    }

    #[test]
    fn following_is_silent() {
        let (mock, mut main) = (compiled_ide(), Main::default());
        follow(&mut main, &mock, true);
        // Nothing of this line is in the PDF, this document has none, and this file is in no project.
        point_at(&mut main, &mock, "/project/a.tex", 90);
        point_at(&mut main, &mock, "/project/abc.tex", 2);
        point_at(&mut main, &mock, "/other/x.tex", 2);
        mock.add_file_bytes("/project/a.synctex.gz", b"damaged");
        point_at(&mut main, &mock, "/project/a.tex", 4);
        assert!(followed(&mock).is_empty());
    }

    #[test]
    fn a_compile_pauses_following() {
        let (mock, mut main) = (compiled_ide(), Main::default());
        follow(&mut main, &mock, true);
        send(&mut main, &mock, json!({"op": "compile", "from": "p"}));
        point_at(&mut main, &mock, "/project/a.tex", 4);
        assert!(reveals(&mock).is_empty());
        end(&mut main, &mock, 0);
        assert!(followed(&mock).is_empty());
        point_at(&mut main, &mock, "/project/a.tex", 4);
        assert_eq!(followed(&mock), [2]);
    }

    #[test]
    fn a_double_click_does_not_move_the_pdf() {
        let (mock, mut main) = (compiled_ide(), Main::default());
        follow(&mut main, &mock, true);
        point_at(&mut main, &mock, "/project/a.tex", 4);
        send(&mut main, &mock, jump(95));
        assert_eq!(mock.opened_locations(), [("/project/a.tex".into(), 2, 0)]);
        point_at(&mut main, &mock, "/project/a.tex", 2);
        assert_eq!(followed(&mock), [2]);
        point_at(&mut main, &mock, "/project/a.tex", 4);
        assert_eq!(followed(&mock), [2, 2]);
        // The file became shorter: the cursor lands on its last line.
        mock.add_file("/project/ch/one.tex", "one\n");
        send(&mut main, &mock, jump(195));
        point_at(&mut main, &mock, "/project/ch/one.tex", 1);
        assert_eq!(followed(&mock), [2, 2]);
    }

    #[test]
    fn a_double_click_opens_the_included_file() {
        let (mock, mut main) = (compiled_ide(), Main::default());
        send(&mut main, &mock, jump(95));
        send(&mut main, &mock, jump(195));
        assert_eq!(mock.opened_locations(), [("/project/a.tex".into(), 2, 0), ("/project/ch/one.tex".into(), 6, 0)]);
        assert!(told(&mock).is_empty());
        // Beside the text there is nothing to open.
        send(&mut main, &mock, jump(600));
        assert_eq!((mock.opened_locations().len(), told(&mock).len()), (2, 0));
    }

    #[test]
    fn a_double_click_selects_the_word() {
        let mut main = Main::default();
        // Only the test reads the editor.
        let mock = compiled_ide().with_capabilities(&["project.read", "storage", "editor.read"]);
        // Unsaved text, as the editor has it.
        let unsaved = "\\documentclass{article}\n\\begin{document}\nHé, 𝑥 Hi there\n\\end{document}\n";
        mock.add_file("/project/a.tex", unsaved);
        mock.open_editor("/project/a.tex", "latex", unsaved, &[]);
        let selected = || {
            let editor = mock.invocation().editor().unwrap();
            (editor.path(), editor.selections().unwrap())
        };
        let mut click = jump(95);
        click["word"] = json!({"text": "1\nHi there", "start": 2, "end": 4});
        send(&mut main, &mock, click.clone());
        let word = Range::new(Position::new(2, 7), Position::new(2, 9));
        assert_eq!(selected(), ("/project/a.tex".into(), vec![word]));
        assert!(mock.opened_locations().is_empty());
        // Without the word in the source the line is still right.
        for word in [json!({"text": "[1]", "start": 1, "end": 2}), json!({"text": 3}), json!(null)] {
            click["word"] = word;
            send(&mut main, &mock, click.clone());
        }
        assert_eq!(mock.opened_locations(), vec![("/project/a.tex".to_owned(), 2, 0); 3]);
        assert!(told(&mock).is_empty());
    }

    #[test]
    fn a_project_that_was_moved_opens_its_own_file() {
        let (mock, mut main) = (compiled_ide(), Main::default());
        mock.add_file_bytes("/project/a.synctex.gz", &synctex::tests::pack_in("/before/project", PAGES));
        send(&mut main, &mock, jump(195));
        assert_eq!(mock.opened_locations(), [("/project/ch/one.tex".into(), 6, 0)]);
    }

    #[test]
    fn a_copy_inside_the_project_opens_and_shows_its_own_files() {
        let (mock, mut main) = (compiled_ide(), Main::default());
        for path in ["/project/v2/a.tex", "/project/v2/ch/one.tex"] {
            open_document(&mock, path);
        }
        // Compiled in /project, then copied; that folder is still there.
        mock.add_file_bytes("/project/v2/a.synctex.gz", &synctex::tests::pack_in("/project", PAGES));
        let click = json!({"op": "jump", "from": "p", "pdf": "/project/v2/a.pdf", "page": 1, "x": 150, "y": 195});
        send(&mut main, &mock, click);
        assert_eq!(mock.opened_locations(), [("/project/v2/ch/one.tex".into(), 6, 0)]);
    }

    #[test]
    fn after_a_move_files_of_one_name_are_told_apart() {
        let (mock, mut main) = (compiled_ide(), Main::default());
        mock.add_file_bytes("/project/a.synctex.gz", &synctex::tests::pack_in("/before", PAGES));
        // Both end like the document's old path.
        open_document(&mock, "/project/ch/a.tex");
        send(&mut main, &mock, jump(95));
        assert_eq!(mock.opened_locations(), [("/project/a.tex".into(), 2, 0)]);
        assert!(told(&mock).is_empty());
        let gz = synctex::tests::pack_in("/before", PAGES);
        assert_eq!(synctex::area_of(&gz, "/project", "/project/x/ch/one.tex", 1), Ok(None));
        assert!(synctex::area_of(&gz, "/project", "/project/ch/one.tex", 1).unwrap().is_some());
    }

    #[test]
    fn a_pdf_in_an_output_folder_finds_the_moved_source() {
        let (mock, mut main) = (compiled_ide(), Main::default());
        open_document(&mock, "/project/ch/a.tex");
        mock.add_file_bytes("/project/out/a.synctex.gz", &synctex::tests::pack_in("/before", PAGES));
        host::storage::set("out:/project/a.tex", &json!({"pdf": "out", "log": ""}).to_string()).unwrap();
        let click = json!({"op": "jump", "from": "p", "pdf": "/project/out/a.pdf", "page": 1, "x": 150, "y": 95});
        send(&mut main, &mock, click);
        assert_eq!(mock.opened_locations(), [("/project/a.tex".into(), 2, 0)]);
    }

    // OpenIDEA stops a call after five seconds or five billion instructions, unless it shows a task.
    #[test]
    fn a_large_sync_file_is_read_in_a_task() {
        let (mock, mut main) = (compiled_ide(), Main::default());
        point_at(&mut main, &mock, "/project/a.tex", 2);
        show(&mut main, &mock);
        send(&mut main, &mock, jump(95));
        assert!(mock.tasks().is_empty(), "a small one needs none");
        let mut random = 7u32;
        let noise: String = (0..300_000)
            .map(|_| {
                random = random.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                format!("z{random}\n")
            })
            .collect();
        let gz = synctex::tests::pack_in("/project", &format!("{noise}{PAGES}"));
        assert!(gz.len() > LARGE_SYNC, "{}", gz.len());
        mock.add_file_bytes("/project/a.synctex.gz", &gz);
        assert_eq!(show(&mut main, &mock), None);
        assert_eq!(mock.tasks().len(), 1);
        send(&mut main, &mock, jump(95));
        assert_eq!(mock.tasks().len(), 2);
        assert!(mock.tasks().iter().all(|task| task.ended));
        assert_eq!(mock.opened_locations().len(), 2);
        // Following would show one each time the cursor rests.
        follow(&mut main, &mock, true);
        point_at(&mut main, &mock, "/project/a.tex", 4);
        assert_eq!((mock.tasks().len(), reveals(&mock).last().unwrap()["page"].as_u64()), (2, Some(2)));
    }

    #[test]
    fn a_pdf_the_preview_cannot_show_is_explained() {
        let (mock, mut main) = (compiled_ide(), Main::default());
        point_at(&mut main, &mock, "/project/a.tex", 2);
        mock.add_file("/project/a.pdf", &" ".repeat(MOST_PDF_BYTES as usize + 1));
        let expected = "This PDF is too large for the side preview, so the place can't be shown.";
        assert_eq!(show(&mut main, &mock).as_deref(), Some(expected));
        assert!(reveals(&mock).is_empty());
    }

    #[test]
    fn a_double_click_in_a_pdf_tab_works_too() {
        let (mock, mut main) = (compiled_ide(), Main::default());
        mock.open_editor("/project/a.pdf", "pdf", "", &[]);
        let click = json!({"op": "jump", "from": "p", "page": 2, "x": 150, "y": 95}).to_string();
        main.handle(TAB, ViewEvent::Message(click), &mock.invocation()).unwrap();
        assert_eq!(mock.opened_locations(), [("/project/a.tex".into(), 4, 0)]);
    }

    #[test]
    fn a_place_in_a_package_is_explained() {
        let (mock, mut main) = (compiled_ide(), Main::default());
        send(&mut main, &mock, jump(295));
        assert_eq!(told(&mock), ["This part comes from a file outside the project: article.cls."]);
        assert!(mock.opened_locations().is_empty());
    }

    #[test]
    fn dark_pages_are_remembered_and_reach_both_views() {
        let (mock, mut main) = (ide(), Main::default());
        send(&mut main, &mock, json!({"op": "open", "from": "p"}));
        assert_eq!(last_state(&mock)["dark"], false);
        let tab = |main: &mut Main, message: Value| {
            main.handle(TAB, ViewEvent::Message(message.to_string()), &mock.invocation()).unwrap();
        };
        tab(&mut main, json!({"op": "dark", "on": true}));
        let dark = json!({"op": "dark", "on": true});
        assert_eq!(messages(&mock).pop().as_ref(), Some(&dark));
        assert_eq!(messages_to(&mock, TAB).pop().as_ref(), Some(&dark));

        let mut main = Main::default();
        tab(&mut main, json!({"op": "hello"}));
        assert_eq!(messages_to(&mock, TAB), [dark.clone(), dark]);
        send(&mut main, &mock, json!({"op": "open", "from": "p"}));
        assert_eq!(last_state(&mock)["dark"], true);
        send(&mut main, &mock, json!({"op": "dark", "from": "p", "on": false}));
        assert_eq!(messages_to(&mock, TAB).pop(), Some(json!({"op": "dark", "on": false})));
        send(&mut main, &mock, json!({"op": "open", "from": "p"}));
        assert_eq!(last_state(&mock)["dark"], false);
    }

    #[test]
    fn the_state_has_the_words_of_all_files() {
        let (mock, mut main) = (compiled_ide(), Main::default());
        send(&mut main, &mock, json!({"op": "open", "from": "p"}));
        assert_eq!(last_state(&mock)["words"], json!({"text": 4, "headings": 2, "notes": 2}));
    }

    #[test]
    fn words_are_counted_again_after_a_save() {
        let (mock, mut main) = (compiled_ide(), Main::default());
        mock.set_setting("compileOnSave", "false");
        send(&mut main, &mock, json!({"op": "open", "from": "p"}));
        mock.add_file_bytes("/project/ch/one.tex", b"One.");
        send(&mut main, &mock, json!({"op": "stop", "from": "p"}));
        assert_eq!(last_state(&mock)["words"]["text"], 4, "nothing was saved");
        save(&mut main, &mock, "/project/ch/one.tex");
        answer_save(&mut main, &mock);
        assert_eq!(last_state(&mock)["words"], json!({"text": 2, "headings": 0, "notes": 0}));
        // Another program can change a file as well.
        mock.add_file_bytes("/project/ch/one.tex", b"One two.");
        send(&mut main, &mock, json!({"op": "open", "from": "q"}));
        assert_eq!(last_state(&mock)["words"]["text"], 3);
    }

    #[test]
    fn count_words_says_the_parts() {
        let (mock, mut main) = (compiled_ide(), Main::default());
        let text = format!("\\section{{{}}}{}\\footnote{{{}}}", "a ".repeat(34), "b ".repeat(1099), "c ".repeat(100));
        mock.add_file_bytes("/project/ch/one.tex", text.as_bytes());
        let mut said = || main.run_command("count-words", &mock.invocation(), None).unwrap().unwrap();
        assert_eq!(said(), "1,234 words: 1,100 in the text, 34 in headings, 100 in captions and footnotes.");
        mock.add_file_bytes("/project/ch/one.tex", b"");
        assert_eq!(said(), "1 word: 1 in the text, 0 in headings, 0 in captions and footnotes.");
    }

    #[test]
    fn windows_paths_are_given_back_the_way_windows_writes_them() {
        assert_eq!(native("C:\\p", "C:/p/a b.tex"), "C:\\p\\a b.tex");
        assert_eq!(native("/p", "/p/a.tex"), "/p/a.tex");
    }
}
