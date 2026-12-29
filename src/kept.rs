//! The last whole PDF of each recent document. A fatal error makes LaTeX delete the PDF, and a stopped compile can
//! leave half of one; the preview shows this copy until the next good compile.

use crate::{native, pdf::is_whole};
use openidea_plugin::host::{fs, storage};
use openidea_plugin::{Error, Project};

/// How many documents are remembered: each PDF can take 16 MB in the plugin's private folder.
const MOST: usize = 8;
const LIST: &str = "kept";

/// Copies `pdf` as it is now, unless it is missing, half written or too large to read.
pub fn keep(project: &Project, pdf: &str) -> Result<(), Error> {
    let Ok(bytes) = project.read_bytes(pdf) else { return Ok(()) };
    if !is_whole(&bytes) {
        return Ok(());
    }
    let mut kept = list();
    let slot = match kept.iter().position(|(path, _)| path == pdf) {
        Some(index) => kept.remove(index).1,
        None => {
            kept.truncate(MOST - 1);
            // Saved before the file is replaced, so that no document is ever shown another one's pages.
            save(&kept)?;
            (0..MOST).find(|slot| kept.iter().all(|(_, used)| used != slot)).unwrap_or(0)
        }
    };
    fs::write_bytes(&file(slot)?, &bytes)?;
    kept.insert(0, (pdf.to_owned(), slot));
    save(&kept)
}

pub fn has(pdf: &str) -> bool {
    list().iter().any(|(path, _)| path == pdf)
}

pub fn read(pdf: &str) -> Option<Vec<u8>> {
    let (_, slot) = list().into_iter().find(|(path, _)| path == pdf)?;
    fs::read_bytes(&file(slot).ok()?).ok()
}

/// The documents' PDFs and the number of each one's copy, the last compiled first.
fn list() -> Vec<(String, usize)> {
    storage::get(LIST).ok().flatten().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

fn save(kept: &[(String, usize)]) -> Result<(), Error> {
    storage::set(LIST, &serde_json::to_string(kept).map_err(|error| error.to_string())?)
}

fn file(slot: usize) -> Result<String, Error> {
    let dir = fs::plugin_dir()?;
    Ok(native(&dir, &format!("{dir}/last-{slot}.pdf")))
}
