//! LaTeX Live Preview: compiles with the installed `latexmk` and shows the PDF beside the source.

pub mod latexmk;
pub mod target;

use openidea_plugin::host::{self, Command};
use openidea_plugin::views::{View, ViewEvent, Viewport, Views};
use openidea_plugin::{Context, Error, Invocation, Plugin, Project, register_plugin};
use serde_json::json;

const VIEW: &str = "preview";

#[derive(Default)]
pub struct Main;

impl Plugin for Main {
    fn activate(&mut self, _ctx: &Context) -> Result<(), Error> {
        Ok(())
    }

    fn run_command(&mut self, id: &str, ctx: &Invocation, _arg: Option<&str>) -> Result<Option<String>, Error> {
        if id != "trial" {
            return Err(format!("unknown command {id}").into());
        }
        let tex = ctx.editor().map(|e| e.path()).filter(|p| p.ends_with(".tex")).ok_or("open a .tex file first")?;
        let project = ctx.project().ok_or("open a project first")?;
        let _task = host::begin_task("Trial compile", false);
        let cmd = Command::new("latexmk").args(["-cd", "-pdf", "-interaction=nonstopmode", &tex]);
        let run = host::run_command(&cmd, Some(&project), None)?;
        let pdf = project.read_bytes(&format!("{}pdf", tex.trim_end_matches("tex")))?;
        host::post_view_message(VIEW, &json!({"op": "trial", "data": base64(&pdf)}).to_string())?;
        Ok(Some(format!("latexmk exit {:?}, PDF of {} bytes", run.status, pdf.len())))
    }
}

impl Views for Main {
    // The editor is a web page; nothing is drawn from here.
    fn render(&mut self, _: &str, _: Option<Viewport>, _: &Invocation) -> Result<View, Error> {
        Ok(View::message("LaTeX Live Preview"))
    }

    fn handle(&mut self, _: &str, _: ViewEvent, _: &Invocation) -> Result<(), Error> {
        Ok(())
    }
}

register_plugin!(Main, views);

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

fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().fold(0u32, |n, b| n << 8 | u32::from(*b)) << (8 * (3 - chunk.len()));
        for i in 0..4 {
            out.push(if i <= chunk.len() { ABC[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::mock::MockHost;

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
}
