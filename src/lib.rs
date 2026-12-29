//! LaTeX Live Preview: compiles with the installed `latexmk` and shows the PDF beside the source.

use openidea_plugin::host::{self, Command};
use openidea_plugin::views::{View, ViewEvent, Viewport, Views};
use openidea_plugin::{Context, Error, Invocation, Plugin, register_plugin};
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
