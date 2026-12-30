//! The last whole PDF of each recent document, with its link data. A fatal error makes LaTeX delete the link data and
//! sometimes the PDF, and a stopped compile can leave half of one; the preview uses these copies until the next good
//! compile.

use crate::{native, pdf::is_whole, target::with_extension};
use openidea_plugin::host::{fs, storage};
use openidea_plugin::{Error, Project};

/// How many documents are remembered: each PDF can take 16 MB in the plugin's private folder.
const MOST: usize = 8;
const LIST: &str = "kept";
/// The extension of link data.
const LINKS: &str = "synctex.gz";

/// Copies `pdf` as it is now and the link data beside it, unless it is missing, half written or too large to read.
pub fn keep(project: &Project, pdf: &str) -> Result<(), Error> {
    let Ok(bytes) = project.read_bytes(pdf) else { return Ok(()) };
    if !is_whole(&bytes) {
        return Ok(());
    }
    let links = project.read_bytes(&with_extension(pdf, LINKS)).unwrap_or_default();
    let mut kept = list();
    if links.is_empty() && read(pdf).is_some_and(|before| before == bytes) {
        // A failed compile left this PDF and removed its link data, which is still here.
        if let Some(index) = kept.iter().position(|(path, _)| path == pdf) {
            kept[..=index].rotate_right(1);
        }
        return save(&kept);
    }
    let slot = match kept.iter().position(|(path, _)| path == pdf) {
        Some(index) => kept.remove(index).1,
        None => {
            kept.truncate(MOST - 1);
            // Saved before the file is replaced, so that no document is ever shown another one's pages.
            save(&kept)?;
            (0..MOST).find(|slot| kept.iter().all(|(_, used)| used != slot)).unwrap_or(0)
        }
    };
    // The link data is never that of another PDF, even when this stops halfway.
    fs::write_bytes(&file(slot, LINKS)?, b"")?;
    fs::write_bytes(&file(slot, "pdf")?, &bytes)?;
    if !links.is_empty() {
        fs::write_bytes(&file(slot, LINKS)?, &links)?;
    }
    kept.insert(0, (pdf.to_owned(), slot));
    save(&kept)
}

pub fn has(pdf: &str) -> bool {
    list().iter().any(|(path, _)| path == pdf)
}

pub fn read(pdf: &str) -> Option<Vec<u8>> {
    copy(pdf, "pdf")
}

/// The link data of the PDF that [`read`] gives.
pub fn read_links(pdf: &str) -> Option<Vec<u8>> {
    copy(pdf, LINKS).filter(|links| !links.is_empty())
}

fn copy(pdf: &str, extension: &str) -> Option<Vec<u8>> {
    let (_, slot) = list().into_iter().find(|(path, _)| path == pdf)?;
    fs::read_bytes(&file(slot, extension).ok()?).ok()
}

/// The documents' PDFs and the number of each one's copy, the last compiled first.
fn list() -> Vec<(String, usize)> {
    storage::get(LIST).ok().flatten().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

fn save(kept: &[(String, usize)]) -> Result<(), Error> {
    storage::set(LIST, &serde_json::to_string(kept).map_err(|error| error.to_string())?)
}

fn file(slot: usize, extension: &str) -> Result<String, Error> {
    let dir = fs::plugin_dir()?;
    Ok(native(&dir, &format!("{dir}/last-{slot}.{extension}")))
}
