//! SyncTeX data: which source line made a place in the PDF, and the other way round.

use crate::target::{folder, normalize, same};
use flate2::bufread::GzDecoder;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read};

#[derive(Clone, PartialEq, Debug)]
pub struct Spot {
    /// As the sync file writes it, normalized; letters it writes in another encoding are U+FFFD.
    pub file: String,
    /// The folder the document was in, written the same way.
    pub root: String,
    /// 1-based.
    pub line: u32,
}

/// A place on a page (1-based) in points from its top left corner.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Area {
    pub page: u32,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fault {
    /// Cut off, or not a sync file.
    Damaged,
    TooLarge,
}

// TeX breaks a paragraph into printed lines at its end, and then reads some words again. The first word of a printed line
// can so carry a much later source line than it has. Along a printed line the source lines only grow, so a record that is
// followed by one of an earlier line of the same file is doubtful.

/// The source of the text at a point of a page; `None` on blank paper.
pub fn source_at(gz: &[u8], page: u32, x: f64, y: f64) -> Result<Option<Spot>, Fault> {
    /// Text lines are chosen from this far away, so that a click between two of them counts.
    const NEAR: f64 = 10.0;
    /// No printed line has as many records.
    const MOST: usize = 10_000;
    struct Open {
        shape: Option<Shape>,
        own: Source,
        /// How far each record is from the point; only for boxes near it.
        records: Vec<(f64, Source)>,
    }
    let away = |shape: &Shape| (shape.top - y).max(y - shape.bottom).max(0.0);
    let is_near = |shape: &Shape| x >= shape.left && x <= shape.right && away(shape) <= NEAR;
    let mut open: Vec<Open> = Vec::new();
    // Lower is better: a box around the point by its size, then others by their distance.
    let mut best: Option<((bool, f64), Source)> = None;
    let inputs = scan(gz, |on, record| {
        if on != page {
            open.clear();
            return;
        }
        match record {
            Record::Open { shape, source } => open.push(Open { shape, own: source, records: Vec::new() }),
            Record::Point { source, x: at, .. } => {
                if let Some(Open { shape: Some(shape), own, records }) = open.last_mut()
                    && is_near(shape)
                    && records.len() < MOST
                    // What fills a paragraph's last line has the line after it.
                    && (source != *own || at < shape.right - 0.5)
                    // LuaTeX gives the ends of words it could divide the last line it has read.
                    && (source.tag != own.tag || source.line <= own.line)
                {
                    records.push(((at - x).abs(), source));
                }
            }
            Record::Close => {
                let Some(Open { shape: Some(shape), own, records }) = open.pop() else { return };
                if !is_near(&shape) {
                    return;
                }
                let away = away(&shape);
                let rank = if away == 0.0 {
                    (false, (shape.right - shape.left) * (shape.bottom - shape.top))
                } else {
                    (true, away)
                };
                if best.is_some_and(|(least, _)| least <= rank) {
                    return;
                }
                let mut nearest: Option<(f64, Source)> = None;
                let mut earliest: Option<Source> = None;
                for (distance, source) in records.into_iter().rev() {
                    if earliest.is_some_and(|after| after.tag == source.tag && after.line < source.line) {
                        continue;
                    }
                    earliest = Some(source);
                    // The first of two at the same place, as they were read backwards.
                    if nearest.is_none_or(|(least, _)| distance <= least) {
                        nearest = Some((distance, source));
                    }
                }
                best = Some((rank, nearest.map_or(own, |(_, source)| source)));
            }
        }
    })?;
    let root = inputs.first().map_or("", |(_, path)| folder(path)).to_owned();
    Ok(best.and_then(|(_, Source { tag, line })| {
        let (_, file) = inputs.iter().find(|(known, _)| *known == tag)?;
        Some(Spot { file: file.clone(), root, line })
    }))
}

/// How much a record says about where its line is printed; the best first.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum Trust {
    Sure,
    /// Followed by an earlier line.
    Doubtful,
    /// What fills a paragraph's last line ends at the margin, and has the line of the blank one after it.
    Filler,
}

/// The best place of each file so far, with the rank that made it best.
type Places = BTreeMap<u32, ((u32, Trust, bool), Area)>;

/// Where `line` of `file` first is in the PDF, or the first later line that is. `home` is the document's folder now.
pub fn area_of(gz: &[u8], home: &str, file: &str, line: u32) -> Result<Option<Area>, Fault> {
    struct Open {
        shape: Option<Shape>,
        own: Source,
        /// Where each wanted line begins in this box, as long as no earlier line follows.
        rising: Vec<(Source, f64, bool)>,
        /// Itself has text of lines before its own, as the printed lines of a paragraph have.
        mixed: bool,
        /// The last box inside this one that is `mixed`.
        above: Option<Source>,
    }
    // Inputs can come after their records, so the best place in every file is kept.
    let mut best = Places::new();
    let mut offer = |page, shape: Shape, (source, x, glue): (Source, f64, bool), trust| {
        // Glue can stand at the end of the line before, so a line's other records are better.
        let rank = (source.line, trust, glue);
        if best.get(&source.tag).is_none_or(|(least, _)| rank < *least) {
            let (width, height) = ((shape.right - x).max(0.0), shape.bottom - shape.top);
            best.insert(source.tag, (rank, Area { page, x, y: shape.top, width, height }));
        }
    };
    let mut open: Vec<Open> = Vec::new();
    let inputs = scan(gz, |page, record| match record {
        Record::Open { shape, source } => {
            open.push(Open { shape, own: source, rising: Vec::new(), mixed: false, above: None });
        }
        Record::Close => {
            let Some(Open { shape: Some(shape), own, rising, mixed, .. }) = open.pop() else { return };
            let parent = open.last_mut();
            // The rest of a word can be all there is on a paragraph's last printed line.
            let rest = parent.as_ref().is_some_and(|parent| parent.above == Some(own));
            let trust = if rest && !mixed { Trust::Doubtful } else { Trust::Sure };
            rising.into_iter().for_each(|record| offer(page, shape, record, trust));
            if let (true, Some(parent)) = (mixed, parent) {
                parent.above = Some(own);
            }
        }
        Record::Point { source, x, glue } => {
            if let Some(Open { own, mixed, .. }) = open.last_mut() {
                *mixed |= own.tag == source.tag && source.line < own.line;
            }
            for Open { shape, rising, .. } in &mut open {
                while let (Some(shape), Some(last)) = (*shape, rising.last().copied())
                    && last.0.tag == source.tag
                    && last.0.line > source.line
                {
                    offer(page, shape, last, Trust::Doubtful);
                    rising.pop();
                }
            }
            if source.line < line {
                return;
            }
            // Headers and footers carry the line where the page was finished, as the page itself does.
            let finish = open.first().filter(|page| page.shape.is_none()).map(|page| page.own);
            let Some(Open { shape: Some(shape), own, rising, .. }) =
                open.iter_mut().rev().find(|open| open.shape.is_some())
            else {
                return;
            };
            if finish == Some(*own) && *own == source {
                return;
            }
            if x >= shape.right - 0.5 {
                return offer(page, *shape, (source, shape.left, glue), Trust::Filler);
            }
            match rising.last_mut() {
                Some(last) if last.0 == source => {
                    if last.2 && !glue {
                        *last = (source, x, glue);
                    }
                }
                _ => rising.push((source, x, glue)),
            }
        }
    })?;
    let root = inputs.first().map_or("", |(_, path)| folder(path));
    let tags = inputs.iter().filter(|(_, told)| is_like(&moved(told, root, home), file)).map(|(tag, _)| tag);
    let places = tags.filter_map(|tag| best.get(tag));
    Ok(places.min_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal)).map(|(_, area)| *area))
}

/// Where the file `told` by a sync file is, now that the document is in `home` and no longer in `root`. The project may have
/// been moved or copied since: what the two folders have in common at their end moved along.
pub fn moved(told: &str, root: &str, home: &str) -> String {
    let (mut from, mut to) = (root, home);
    while let (Some((above_from, a)), Some((above_to, b))) = (from.rsplit_once('/'), to.rsplit_once('/'))
        && matches(&a.to_lowercase(), &b.to_lowercase())
    {
        (from, to) = (above_from, above_to);
    }
    if is_like(from, to) {
        return told.to_owned();
    }
    let rest = told.get(..from.len()).filter(|start| same(start, from)).map(|_| &told[from.len()..]);
    match rest.filter(|rest| rest.starts_with('/')) {
        Some(rest) => format!("{to}{rest}"),
        None => told.to_owned(),
    }
}

/// Whether the path `told` by a sync file can be the real `file`: letters may be missing in it.
pub fn is_like(told: &str, file: &str) -> bool {
    let (told, file) = (told.to_lowercase(), file.to_lowercase());
    told.split('/').count() == file.split('/').count()
        && told.split('/').zip(file.split('/')).all(|(a, b)| matches(a, b))
}

/// Whether the path `told` by a sync file whose document was in `root` can be the real `file`.
pub fn names(told: &str, root: &str, file: &str) -> bool {
    let (told, root, file) = (told.to_lowercase(), root.to_lowercase(), file.to_lowercase());
    let parts = |path: &str| path.split('/').map(str::to_owned).collect::<Vec<_>>();
    let alike = |a: &[String], b: &[String]| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| matches(a, b));
    let real = parts(&file);
    if alike(&parts(&told), &real) {
        return true;
    }
    let Some(rest) = told.strip_prefix(&root).and_then(|rest| rest.strip_prefix('/')) else { return false };
    let (folder, rest) = (parts(&root), parts(rest));
    // In the same place only the same path is right; elsewhere the project was moved or copied.
    let moved = real.len() < folder.len() || !alike(&folder, &real[..folder.len()]);
    moved && real.len() > rest.len() && alike(&rest, &real[real.len() - rest.len()..])
}

/// Whether `name` is `told`, where each run of U+FFFD stands for letters the sync file has in another encoding.
fn matches(told: &str, name: &str) -> bool {
    match told.split_once('\u{fffd}') {
        None => told == name,
        Some((start, rest)) => {
            let rest = rest.trim_start_matches('\u{fffd}');
            name.strip_prefix(start).is_some_and(|name| {
                name.char_indices()
                    .skip(1)
                    .map(|(at, _)| at)
                    .chain([name.len()])
                    .any(|at| at > 0 && matches(rest, &name[at..]))
            })
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Source {
    tag: u32,
    line: u32,
}

/// A box of text, in points.
#[derive(Clone, Copy)]
struct Shape {
    left: f64,
    right: f64,
    top: f64,
    bottom: f64,
}

enum Record {
    /// `shape` only for horizontal boxes: a vertical one holds many lines.
    Open {
        shape: Option<Shape>,
        source: Source,
    },
    Point {
        source: Source,
        x: f64,
        glue: bool,
    },
    Close,
}

/// Reads the records in order, each with its page, and returns the input files by tag. Nothing else is kept: an
/// unpacked file can be larger than a plugin's memory.
fn scan(gz: &[u8], mut each: impl FnMut(u32, Record)) -> Result<Vec<(u32, String)>, Fault> {
    const MOST: u64 = 128 << 20;
    const LONGEST: u64 = 64 << 10;
    let mut reader = BufReader::with_capacity(64 << 10, GzDecoder::new(gz).take(MOST + 1));
    let mut inputs = Vec::new();
    let (mut scale, mut offset) = (1.0, (0.0, 0.0));
    let (mut read, mut page, mut last_x, mut last_y, mut forms, mut whole) = (0, 0, 0.0, 0.0, 0u32, false);
    let mut line = Vec::new();
    loop {
        line.clear();
        // A file of one endless line would fill the plugin's memory.
        read += reader.by_ref().take(LONGEST).read_until(b'\n', &mut line).map_err(|_| Fault::Damaged)? as u64;
        if line.len() as u64 == LONGEST {
            return Err(Fault::Damaged);
        }
        if read > MOST {
            return Err(Fault::TooLarge);
        }
        let Some(&kind) = line.first() else { break };
        let rest = line[1..].trim_ascii_end();
        match kind {
            b'I' if rest.starts_with(b"nput:") => {
                let text = String::from_utf8_lossy(&rest[5..]);
                if let Some((Ok(tag), path)) = text.split_once(':').map(|(tag, path)| (tag.parse(), path)) {
                    inputs.push((tag, normalize(path)));
                }
            }
            b'M' | b'U' => {
                let text = std::str::from_utf8(rest).unwrap_or_default();
                if let Some(value) = text.strip_prefix("agnification:").and_then(|value| value.parse::<f64>().ok()) {
                    scale *= value / 1000.0;
                } else if let Some(value) = text.strip_prefix("nit:").and_then(|value| value.parse::<f64>().ok()) {
                    scale *= value;
                }
            }
            b'X' | b'Y' => {
                let value = rest.strip_prefix(b" Offset:").and_then(|value| Numbers(value).next()).unwrap_or(0.0);
                if kind == b'X' { offset.0 = value } else { offset.1 = value }
            }
            b'P' => whole |= rest.starts_with(b"ostamble:"),
            b'{' => page = Numbers(rest).next().unwrap_or(0.0) as u32,
            b'}' => page = 0,
            // The records of a reused box are not at their place on the page.
            b'<' => forms += 1,
            b'>' => forms = forms.saturating_sub(1),
            _ if page == 0 || forms > 0 => {}
            b')' | b']' => each(page, Record::Close),
            b'(' | b'[' | b'x' | b'g' | b'k' | b'$' | b'r' | b'h' => {
                let mut fields = rest.split(|byte| *byte == b':');
                let mut next = || Numbers(fields.next().unwrap_or_default());
                let (mut from, mut at, mut size) = (next(), next(), next());
                let points = |units: f64| units / 65536.0 / 72.27 * 72.0;
                let source = Source { tag: from.next().unwrap_or(0.0) as u32, line: from.next().unwrap_or(0.0) as u32 };
                let x = points(at.next().unwrap_or(0.0) * scale + offset.0);
                let y =
                    if at.0.starts_with(b"=") { last_y } else { points(at.next().unwrap_or(0.0) * scale + offset.1) };
                // LuaTeX writes some kerns of a font late, and with any number for their file and line.
                let late = kind == b'k' && y == last_y && x < last_x;
                (last_x, last_y) = (x, y);
                let mut length = || points(size.next().unwrap_or(0.0) * scale);
                let (width, height, depth) = (length(), length(), length());
                match kind {
                    b'(' => {
                        let (left, right) = (x.min(x + width), x.max(x + width));
                        let shape = Shape { left, right, top: y - height, bottom: y + depth };
                        each(page, Record::Open { shape: Some(shape), source });
                    }
                    b'[' => each(page, Record::Open { shape: None, source }),
                    // Indents and empty headers print nothing, and carry the line where the page was finished.
                    b'h' if height + depth == 0.0 => {}
                    _ if late => {}
                    _ => each(page, Record::Point { source, x, glue: kind == b'g' }),
                }
            }
            _ => {}
        }
    }
    if whole { Ok(inputs) } else { Err(Fault::Damaged) }
}

/// The numbers of a comma-separated field.
struct Numbers<'a>(&'a [u8]);

impl Iterator for Numbers<'_> {
    type Item = f64;

    fn next(&mut self) -> Option<f64> {
        let end = self.0.iter().position(|byte| *byte == b',').unwrap_or(self.0.len());
        let field = &self.0[..end];
        let digits = field.strip_prefix(b"-").unwrap_or(field);
        // Nearly all are whole numbers, and there are millions of them.
        let number = if !digits.is_empty() && digits.len() < 16 && digits.iter().all(u8::is_ascii_digit) {
            let value = digits.iter().fold(0, |value, digit| value * 10 + i64::from(digit - b'0'));
            Some(if digits.len() < field.len() { -value } else { value } as f64)
        } else {
            std::str::from_utf8(field).ok().and_then(|text| text.parse().ok())
        };
        self.0 = self.0.get(end + 1..).unwrap_or_default();
        number
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::GzEncoder;
    use std::io::Write;

    const POINT: f64 = 65781.76;

    fn gzip(text: &[u8]) -> Vec<u8> {
        let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
        gz.write_all(text).unwrap();
        gz.finish().unwrap()
    }

    /// A sync file of C:/p/a.tex (tag 1) and C:/p/ch/one.tex (tag 2). In `records`, `12.5p` is that many points.
    fn pack(records: &str) -> Vec<u8> {
        pack_in("C:/p", records)
    }

    /// The same for a.tex and ch/one.tex in the folder `root`.
    pub(crate) fn pack_in(root: &str, records: &str) -> Vec<u8> {
        let mut content = String::new();
        let mut parts = records.split('p').peekable();
        while let Some(part) = parts.next() {
            let number = part.rfind(|c: char| !c.is_ascii_digit() && c != '.').map_or(0, |at| at + 1);
            content.push_str(&part[..number]);
            match part[number..].parse::<f64>() {
                Ok(points) if parts.peek().is_some() => content.push_str(&format!("{:.0}", points * POINT)),
                _ => {
                    content.push_str(&part[number..]);
                    content.push_str(if parts.peek().is_some() { "p" } else { "" });
                }
            }
        }
        let text = format!(
            "SyncTeX Version:1\nInput:1:{root}/./a.tex\nInput:2:{root}/./ch/one.tex\nOutput:pdf\nMagnification:1000\nUnit:1\n\
             X Offset:0\nY Offset:0\nContent:\n!100\n{content}!10\nPostamble:\nCount:9\n!5\nPost scriptum:\n"
        );
        gzip(text.as_bytes())
    }

    fn at(gz: &[u8], page: u32, x: f64, y: f64) -> Option<(String, u32)> {
        source_at(gz, page, x, y).unwrap().map(|spot| (spot.file, spot.line))
    }

    /// One line of text: 100 to 300 points across, 90 to 102 down.
    const LINE: &str =
        "{1\n[1,9:0p,700p:600p,700p,0\n(1,4:100p,100p:200p,10p,2p\nx1,3:120p,100p\nx1,4:220p,100p\n)\n]\n}1\n";

    #[test]
    fn a_point_gives_the_line_of_the_nearest_record() {
        let gz = pack(LINE);
        assert_eq!(at(&gz, 1, 130.0, 95.0), Some(("C:/p/a.tex".into(), 3)));
        assert_eq!(at(&gz, 1, 200.0, 95.0), Some(("C:/p/a.tex".into(), 4)));
        assert_eq!(source_at(&gz, 1, 200.0, 95.0).unwrap().unwrap().root, "C:/p");
    }

    #[test]
    fn the_smallest_box_wins() {
        let gz = pack(
            "{1\n(1,4:100p,100p:200p,10p,2p\nx1,3:150p,100p\n(2,7:140p,100p:30p,10p,2p\nx2,6:141p,100p\n)\n\
             x1,4:290p,100p\n)\n}1\n",
        );
        assert_eq!(at(&gz, 1, 150.0, 95.0), Some(("C:/p/ch/one.tex".into(), 6)));
        assert_eq!(at(&gz, 1, 180.0, 95.0), Some(("C:/p/a.tex".into(), 3)));
    }

    #[test]
    fn a_box_without_records_has_its_own_line() {
        assert_eq!(at(&pack("{1\n(2,8:100p,100p:200p,10p,2p\n)\n}1\n"), 1, 150.0, 95.0).unwrap().1, 8);
    }

    #[test]
    fn blank_paper_gives_nothing() {
        let gz = pack(LINE);
        assert_eq!(at(&gz, 1, 130.0, 152.0), None);
        assert_eq!(at(&gz, 1, 130.0, 107.0).unwrap().1, 3);
        assert_eq!(at(&gz, 1, 130.0, 85.0).unwrap().1, 3);
        assert_eq!(at(&gz, 1, 400.0, 95.0), None);
    }

    #[test]
    fn other_pages_are_ignored() {
        let gz = pack(&format!(
            "{LINE}{}",
            LINE.replace("{1", "{2").replace("}1", "}2").replace("x1,3", "x1,30").replace("1,4:", "1,31:")
        ));
        assert_eq!(at(&gz, 1, 130.0, 95.0).unwrap().1, 3);
        assert_eq!(at(&gz, 2, 130.0, 95.0).unwrap().1, 30);
        assert_eq!(at(&gz, 3, 130.0, 95.0), None);
    }

    /// Three printed lines of a paragraph on lines 3 to 5 that ended at line 6, and the next text of line 6.
    const PARAGRAPH: &str = "{1\n[1,9:0p,700p:600p,700p,0\n\
        (1,6:100p,100p:200p,10p,2p\nx1,3:120p,100p\nx1,4:280p,100p\n)\n\
        (1,6:100p,112p:200p,10p,2p\nx1,6:120p,112p\nx1,4:140p,112p\nx1,5:200p,112p\n)\n\
        (1,6:100p,124p:200p,10p,2p\nx1,6:110p,124p\nk1,6:300p,124p:190p\n)\n\
        (1,8:100p,150p:200p,10p,2p\nx1,6:120p,150p\nx1,7:140p,150p\n)\n]\n}1\n";

    #[test]
    fn a_word_that_tex_read_again_does_not_count() {
        let gz = pack(PARAGRAPH);
        let top = |line| area_of(&gz, "C:/p", "C:/p/a.tex", line).unwrap().unwrap().y;
        assert!((top(6) - 140.0).abs() < 0.1, "{}", top(6));
        assert!((top(5) - 102.0).abs() < 0.1);
        assert_eq!(at(&gz, 1, 118.0, 107.0).unwrap().1, 4, "the first word of the second printed line");
        assert_eq!(at(&gz, 1, 250.0, 119.0).unwrap().1, 6, "there is nothing else");
    }

    #[test]
    fn a_table_does_not_hide_its_caption() {
        let gz = pack(
            "{1\n[1,9:0p,700p:600p,700p,0\n(1,8:100p,100p:200p,20p,2p\nk1,8:150p,100p:50p\n\
             (1,5:150p,100p:50p,20p,2p\nx1,5:160p,100p\n)\ng1,8:200p,100p\n)\n\
             (1,8:100p,150p:200p,10p,2p\nx1,8:120p,150p\n)\n]\n}1\n",
        );
        assert!((area_of(&gz, "C:/p", "C:/p/a.tex", 8).unwrap().unwrap().y - 140.0).abs() < 0.1);
    }

    #[test]
    fn kerns_that_luatex_writes_late_do_not_count() {
        let gz = pack(
            "{1\n(1,5:100p,100p:200p,10p,2p\nx1,5:140p,100p\nk1,2:120p,100p:0.3p\nx1,9:160p,100p\ng1,5:165p,100p\n)\n}1\n",
        );
        assert_eq!(at(&gz, 1, 122.0, 95.0).unwrap().1, 5);
        assert!((area_of(&gz, "C:/p", "C:/p/a.tex", 5).unwrap().unwrap().x - 140.0).abs() < 0.1);
    }

    #[test]
    fn a_line_gives_its_first_area() {
        let gz = pack(&format!("{LINE}{}", LINE.replace("{1", "{2").replace("}1", "}2")));
        let area = area_of(&gz, "C:/p", "C:/p/a.tex", 4).unwrap().unwrap();
        assert_eq!(area.page, 1);
        for (found, wanted) in [(area.x, 220.0), (area.y, 90.0), (area.width, 80.0), (area.height, 12.0)] {
            assert!((found - wanted).abs() < 0.01, "{area:?}");
        }
    }

    #[test]
    fn a_silent_line_moves_on_to_the_next() {
        let gz = pack("{1\n(1,9:100p,100p:200p,10p,2p\nx1,8:150p,100p\nx1,6:120p,100p\n)\n}1\n");
        assert!((area_of(&gz, "C:/p", "C:/p/a.tex", 5).unwrap().unwrap().x - 120.0).abs() < 0.01);
        assert_eq!(area_of(&gz, "C:/p", "C:/p/a.tex", 9).unwrap(), None);
        assert_eq!(area_of(&gz, "C:/p", "C:/p/ch/one.tex", 1).unwrap(), None);
    }

    #[test]
    fn a_page_number_is_not_the_text_of_a_line() {
        // The page was finished at line 7; its number carries that line.
        let gz = pack(
            "{1\n[1,7:0p,700p:600p,700p,0\n(1,4:100p,100p:200p,10p,2p\nx1,3:120p,100p\n)\n\
             (1,7:100p,690p:200p,10p,0\nx1,7:200p,690p\n)\n]\n}1\n\
             {2\n[1,9:0p,700p:600p,700p,0\n(1,8:100p,100p:200p,10p,2p\nx1,8:120p,100p\n)\n]\n}2\n",
        );
        assert_eq!(area_of(&gz, "C:/p", "C:/p/a.tex", 5).unwrap().unwrap().page, 2);
        assert_eq!(area_of(&gz, "C:/p", "C:/p/a.tex", 9).unwrap(), None);
    }

    #[test]
    fn a_blank_line_after_a_paragraph_is_its_last_line() {
        let gz = pack(
            "{1\n(1,5:100p,100p:200p,10p,2p\nx1,3:120p,100p\nk1,4:300p,100p:90p\ng1,4:300p,100p\n)\n\
             (1,6:100p,120p:200p,10p,2p\nx1,6:110p,120p\n)\n}1\n",
        );
        let area = area_of(&gz, "C:/p", "C:/p/a.tex", 4).unwrap().unwrap();
        assert!((area.x - 100.0).abs() < 0.01 && (area.y - 90.0).abs() < 0.01 && area.width > 199.0, "{area:?}");
    }

    #[test]
    fn an_offset_moves_everything() {
        // XeLaTeX's data describes the .xdv file, which starts an inch further in.
        let text = "Input:1:C:/p/a.tex\nMagnification:1000\nUnit:1\nX Offset:4736287\nY Offset:4736287\nContent:\n{1\n\
                    (1,4:0,1000000:9000000,500000,0\nx1,3:0,1000000\n)\n}1\nPostamble:\n";
        let area = area_of(&gzip(text.as_bytes()), "C:/p", "C:/p/a.tex", 3).unwrap().unwrap();
        assert!((area.x - 72.0).abs() < 0.01 && (area.y - 79.6).abs() < 0.01, "{area:?}");
    }

    #[test]
    fn glue_counts_only_when_a_line_has_nothing_else() {
        let gz = pack(
            "{1\n(1,9:100p,100p:200p,10p,2p\ng1,6:110p,100p\nx1,6:120p,100p\ng1,7:130p,100p\nx1,8:140p,100p\n)\n}1\n",
        );
        assert!((area_of(&gz, "C:/p", "C:/p/a.tex", 6).unwrap().unwrap().x - 120.0).abs() < 0.01);
        assert!((area_of(&gz, "C:/p", "C:/p/a.tex", 7).unwrap().unwrap().x - 130.0).abs() < 0.01);
    }

    #[test]
    fn inputs_after_the_content_starts_count() {
        let gz = pack("Input:3:C:/p/./late.tex\n{1\n(3,2:100p,100p:200p,10p,2p\nx3,2:120p,100p\n)\n}1\n");
        assert_eq!(at(&gz, 1, 130.0, 95.0), Some(("C:/p/late.tex".into(), 2)));
        assert!(area_of(&gz, "C:/p", "C:/p/late.tex", 1).unwrap().is_some());
    }

    // LuaTeX divides words late, and gives their ends the last line it has read.
    #[test]
    fn a_line_after_the_paragraph_is_not_believed() {
        let gz = pack(
            "{1\n(1,4:100p,100p:200p,10p,2p\nx1,3:120p,100p\nx1,9:200p,100p\nx1,9:300p,100p\ng1,4:300p,100p\n)\n}1\n",
        );
        for x in [110.0, 190.0, 299.0] {
            assert_eq!(at(&gz, 1, x, 95.0).unwrap().1, 3, "{x}");
        }
    }

    #[test]
    fn a_repeated_y_is_understood() {
        let gz = pack("{1\n(1,4:100p,100p:200p,10p,2p\nx1,3:120p,=\n)\n(1,5:100p,=:20p,10p,2p\nx1,5:101p,=\n)\n}1\n");
        assert_eq!(at(&gz, 1, 110.0, 95.0).unwrap().1, 5);
    }

    #[test]
    fn a_column_is_skipped_over() {
        assert_eq!(at(&pack(&LINE.replace("x1,3:", "x1,3,17:")), 1, 130.0, 95.0).unwrap().1, 3);
    }

    #[test]
    fn accented_names_match() {
        let (told, root) = ("C:/\u{fffd} 1/ch/lu\u{fffd}n.tex", "C:/\u{fffd} 1");
        assert!(names(told, root, "C:/é 1/ch/luận.tex"));
        assert!(!names(told, root, "C:/é 1/ch/toan.tex"));
        // One letter can be several bytes, and several letters one run of them.
        assert!(names("C:/p/\u{fffd}\u{fffd}.tex", "C:/p", "C:/p/ế.tex"));
        assert!(!names("C:/p/\u{fffd}.tex", "C:/p", "C:/p/a/b.tex"));
    }

    #[test]
    fn a_moved_project_still_matches() {
        assert!(names("C:/old/ch/one.tex", "C:/old", "D:/new/ch/one.tex"));
        assert!(names("c:/P/ONE.tex", "c:/P", "C:/p/one.tex"));
    }

    #[test]
    fn two_files_with_one_name() {
        assert!(!names("C:/p/a/one.tex", "C:/p", "C:/p/b/one.tex"));
        assert!(!names("C:/p/one.tex", "C:/p", "C:/p/b/one.tex"));
        assert!(!names("C:/texmf/one.tex", "C:/p", "C:/p/one.tex"));
    }

    #[test]
    fn a_cut_off_file_is_a_fault() {
        let whole = pack(LINE);
        let no_end = gzip(b"SyncTeX Version:1\nInput:1:C:/p/a.tex\nContent:\n{1\n");
        let endless = gzip(&[&b"SyncTeX Version:1\n"[..], &vec![b'x'; 1 << 20], b"\nPostamble:\n"].concat());
        for bytes in [&whole[..whole.len() / 2], &no_end, &endless, b"hello", b""] {
            assert_eq!(source_at(bytes, 1, 130.0, 95.0), Err(Fault::Damaged));
            assert_eq!(area_of(bytes, "C:/p", "C:/p/a.tex", 3), Err(Fault::Damaged));
        }
    }

    #[test]
    fn nonsense_records_do_no_harm() {
        let gz = pack("x1,1:1,1\n)\n]\n}\n{\n{x\n(\n(1:2\n(1,2:3\n[1,2:3,4:5\nx,:,\n(9,9:1,1:-5p,9p,\n)\n");
        assert_eq!(source_at(&gz, 1, 1.0, 1.0), Ok(None));
        assert_eq!(area_of(&gz, "C:/p", "C:/p/a.tex", 1), Ok(None));
    }

    #[test]
    fn an_unpacked_file_over_the_limit_is_refused() {
        let line = b"x1,1:100,100\n".repeat(80 << 10);
        let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
        for _ in 0..129 {
            gz.write_all(&line).unwrap();
        }
        let gz = gz.finish().unwrap();
        assert_eq!(area_of(&gz, "C:/p", "C:/p/a.tex", 1), Err(Fault::TooLarge));
    }
}
