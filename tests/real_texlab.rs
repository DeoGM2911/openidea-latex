//! Runs the installed TexLab: `cargo test --test real_texlab -- --ignored`.

use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

const MAIN: &str = "\\documentclass{article}\n\\begin{document}\n\\cite{knuth}\n\\include{chapters/one}\n\\bibliography{refs}\n\\end{document}\n";
const REFS: &str = "@book{knuth,\n  title = {The Book},\n  auth\n}\n@misc{alone, title = {A}}\n@misc{twice, title = {B}}\n@misc{twice, title = {C}}\n";

struct Server {
    child: Child,
    input: ChildStdin,
    messages: Receiver<Value>,
    asked: u64,
    /// The last warnings of each file, by its name.
    warnings: BTreeMap<String, Vec<(u64, String)>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

impl Server {
    fn start(root: &Path) -> Self {
        let mut command = if cfg!(windows) { Command::new("cmd") } else { Command::new("texlab") };
        if cfg!(windows) {
            command.args(["/c", "texlab"]);
        }
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let (sender, messages) = channel();
        std::thread::spawn(move || {
            loop {
                let mut length = 0;
                let mut line = String::new();
                while output.read_line(&mut line).is_ok_and(|read| read > 0) && !line.trim().is_empty() {
                    if let Some(value) = line.strip_prefix("Content-Length:") {
                        length = value.trim().parse().unwrap();
                    }
                    line.clear();
                }
                let mut body = vec![0; length];
                if length == 0 || output.read_exact(&mut body).is_err() {
                    return;
                }
                if sender.send(serde_json::from_slice(&body).unwrap()).is_err() {
                    return;
                }
            }
        });
        let input = child.stdin.take().unwrap();
        let mut server = Self { child, input, messages, asked: 0, warnings: BTreeMap::new() };
        let uri = uri(root);
        server.ask(
            "initialize",
            json!({"processId": null, "rootUri": uri, "workspaceFolders": [{"uri": uri, "name": "p"}], "capabilities": {
                "textDocument": {"rename": {"prepareSupport": true}, "publishDiagnostics": {}}
            }}),
        );
        server.send(json!({"method": "initialized", "params": {}}));
        server
    }

    fn send(&mut self, mut message: Value) {
        message["jsonrpc"] = json!("2.0");
        let text = message.to_string();
        write!(self.input, "Content-Length: {}\r\n\r\n{text}", text.len()).unwrap();
        self.input.flush().unwrap();
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.asked += 1;
        let id = self.asked;
        self.send(json!({"id": id, "method": method, "params": params}));
        loop {
            let message = self.next(Duration::from_secs(20)).expect("an answer");
            if message["id"] == id && message.get("method").is_none() {
                assert!(message.get("error").is_none(), "{message}");
                return message["result"].clone();
            }
        }
    }

    fn next(&mut self, wait: Duration) -> Option<Value> {
        let message = self.messages.recv_timeout(wait).ok()?;
        if message.get("method").is_some() && message.get("id").is_some() {
            // Settings and the like: there are none.
            let count = message["params"]["items"].as_array().map_or(0, Vec::len);
            let result = if count > 0 { json!(vec![Value::Null; count]) } else { Value::Null };
            self.send(json!({"id": message["id"], "result": result}));
        }
        if message["method"] == "textDocument/publishDiagnostics" {
            let found = message["params"]["diagnostics"].as_array().unwrap().iter().map(|one| {
                (one["range"]["start"]["line"].as_u64().unwrap(), one["message"].as_str().unwrap().to_owned())
            });
            let name = message["params"]["uri"].as_str().unwrap().rsplit('/').next().unwrap().to_owned();
            self.warnings.insert(name, found.collect());
        }
        Some(message)
    }

    fn open(&mut self, path: &Path, language: &str) {
        let text = std::fs::read_to_string(path).unwrap();
        self.send(json!({"method": "textDocument/didOpen", "params": {
            "textDocument": {"uri": uri(path), "languageId": language, "version": 1, "text": text}
        }}));
    }
}

fn uri(path: &Path) -> String {
    format!("file:///{}", path.to_str().unwrap().replace('\\', "/").trim_start_matches('/').replace(' ', "%20"))
}

#[test]
#[ignore = "needs TexLab"]
fn a_document_and_its_bibliography_in_one_server() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("texlab");
    std::fs::create_dir_all(dir.join("chapters")).unwrap();
    // It is not open; TexLab has to find it on its own.
    std::fs::write(dir.join("chapters/one.tex"), "One \\cite{knuth}\n").unwrap();
    let (main, refs) = (dir.join("main.tex"), dir.join("refs.bib"));
    std::fs::write(&main, MAIN).unwrap();
    std::fs::write(&refs, REFS).unwrap();
    let mut server = Server::start(&dir);
    server.open(&main, "latex");
    server.open(&refs, "bibtex");

    let at = |line: u32, character: u32| json!({"textDocument": {"uri": uri(&refs)}, "position": {"line": line, "character": character}});
    let offered = server.ask("textDocument/completion", at(2, 6));
    let offered = offered["items"].as_array().or(offered.as_array()).unwrap();
    assert!(offered.iter().any(|item| item["label"] == "author"), "{offered:?}");

    let mut rename = at(0, 8);
    rename["newName"] = json!("texbook");
    let edits = server.ask("textDocument/rename", rename);
    let changed: Vec<String> = match edits["changes"].as_object() {
        Some(changes) => changes.keys().cloned().collect(),
        None => edits["documentChanges"]
            .as_array()
            .unwrap()
            .iter()
            .map(|change| change["textDocument"]["uri"].as_str().unwrap().to_owned())
            .collect(),
    };
    for name in ["main.tex", "refs.bib", "chapters/one.tex"] {
        assert!(changed.iter().any(|uri| uri.ends_with(name)), "{edits}");
    }

    while server.next(Duration::from_secs(3)).is_some() {}
    let warnings = &server.warnings["refs.bib"];
    let lines = |text: &str| -> Vec<u64> {
        warnings.iter().filter(|(_, message)| message.contains(text)).map(|(line, _)| *line).collect()
    };
    assert!(lines("Unused entry").contains(&4) && !lines("Unused entry").contains(&0), "{warnings:?}");
    assert!(!lines("Duplicate entry").is_empty(), "{warnings:?}");
}
