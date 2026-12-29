//! What lunta-mcp's `current_reading` needs from the library: where the user last read, from the
//! reading positions every device keeps outside the op log (`<library>/positions/<device>.json`,
//! written by apple/Shared/ReadingPosition.swift and desktop/src-tauri/src/positions.rs: a map
//! paper id → `{offset, at, device, model?, page?, pageAt?}`, `at` and `pageAt` in seconds since
//! 2001-01-01 as Swift's JSONEncoder writes a `Date`), and the place in the reading view's text an
//! offset points at.
//!
//! Only papers in the library's own view are listed, so for an agent (`Library::open_for_agent`)
//! the papers kept away from AI never are, nor papers in Recently Deleted. Nothing is written.

use crate::Library;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Seconds between 1970-01-01 and 2001-01-01 (Swift's reference date).
const SWIFT_EPOCH: f64 = 978_307_200.0;
/// A position file larger than this is not one (each is a few hundred bytes a paper).
const MAX_FILE: u64 = 8 << 20;

/// Where the user last read a paper, on any device.
#[derive(Clone, Debug, PartialEq)]
pub struct ReadingNow {
    pub paper_id: String,
    /// When it was last read (Unix ms): the newer of the reading view's place and the PDF's page.
    pub at: i64,
    /// The kind of device it was last read on ("Mac", "iPhone", "iPad", "Windows PC", "Linux PC").
    pub device: String,
    /// Its model, where the app could tell it ("MacBook Air").
    pub model: Option<String>,
    /// The reading view's place (a UTF-16 offset into its text) and when it was saved (Unix ms).
    pub offset: Option<(i64, i64)>,
    /// The PDF's page last read (0 is the first) and when (Unix ms).
    pub page: Option<(i64, i64)>,
}

/// The text at a place in a paper's reading view.
#[derive(Clone, Debug, PartialEq)]
pub struct ReadingPlace {
    /// How far into the reading view's text (0–1).
    pub fraction: f64,
    /// About `n` characters of text from the place on, from a word's start.
    pub excerpt: String,
}

/// This computer's offset from UTC now, in minutes (New for You's days are local days).
pub fn local_utc_offset_min() -> i32 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    (crate::webmeta::utc_offset(now) / 60) as i32
}

fn swift_ms(secs: f64) -> Option<i64> {
    // Swift's Date.distantPast (a spot with only the PDF's page) and anything as old: none
    (secs.is_finite() && secs > -SWIFT_EPOCH).then(|| ((secs + SWIFT_EPOCH) * 1000.0) as i64)
}

impl Library {
    /// The library's folder.
    pub fn library_dir(&self) -> PathBuf {
        self.inner.lock().unwrap().store.root.clone()
    }

    /// True if `id` is a paper this view of the library leaves out because it is kept away from
    /// AI (only ever in an agent's view, `open_for_agent`).
    pub fn hidden_from_agent(&self, id: &str) -> bool {
        self.inner.lock().unwrap().state.hidden_from_ai.contains_key(id)
    }

    /// The papers read most recently, newest first, at most `limit`, each with where it was last
    /// read on any device: from every device's positions file. Papers not in this view of the
    /// library (deleted, in Recently Deleted, kept away from AI) are left out.
    pub fn reading_now(&self, limit: usize) -> Vec<ReadingNow> {
        let dir = self.library_dir().join("positions");
        let mut by_paper: BTreeMap<String, ReadingNow> = BTreeMap::new();
        let Ok(rd) = std::fs::read_dir(&dir) else { return vec![] };
        for e in rd.flatten() {
            let path = e.path();
            let is_file = std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_file() && m.len() <= MAX_FILE);
            if !is_file || path.extension().and_then(|x| x.to_str()) != Some("json") {
                continue;
            }
            let Some(map) = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&t).ok()) else {
                continue;
            };
            for (paper, spot) in map {
                let device = spot["device"].as_str().unwrap_or("").to_string();
                let model = spot["model"].as_str().filter(|m| !m.is_empty()).map(String::from);
                let offset = spot["offset"].as_i64().zip(spot["at"].as_f64().and_then(swift_ms));
                let page = spot["page"].as_i64().zip(spot["pageAt"].as_f64().and_then(swift_ms));
                let at = offset.map(|o| o.1).max(page.map(|p| p.1));
                let Some(at) = at else { continue };
                let r = by_paper.entry(paper.clone()).or_insert_with(|| ReadingNow { paper_id: paper, at: i64::MIN, device: String::new(), model: None, offset: None, page: None });
                if offset.is_some_and(|o| r.offset.is_none_or(|old| o.1 > old.1)) {
                    r.offset = offset;
                }
                if page.is_some_and(|p| r.page.is_none_or(|old| p.1 > old.1)) {
                    r.page = page;
                }
                if at > r.at {
                    r.at = at;
                    r.device = device;
                    r.model = model;
                }
            }
        }
        let g = self.inner.lock().unwrap();
        let mut out: Vec<ReadingNow> = by_paper.into_values().filter(|r| g.state.papers.contains_key(&r.paper_id)).collect();
        out.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.paper_id.cmp(&b.paper_id)));
        out.truncate(limit);
        out
    }

    /// The text at `offset` (UTF-16, as the reader saves its place) in the paper's reading view on
    /// this device: how far in, and about `n` characters from there. None without a reading view
    /// here or for a paper not in this view of the library.
    pub fn reading_place(&self, paper: &str, offset: i64, n: usize) -> Option<ReadingPlace> {
        self.paper(paper.to_string())?;
        let book = self.open_epub(paper.to_string()).ok()?;
        let text = crate::highlight::dom_text(&std::fs::read_to_string(&book.combined).ok()?);
        let total: usize = text.encode_utf16().count();
        if total == 0 {
            return None;
        }
        let want = offset.clamp(0, total as i64) as usize;
        let mut units = 0;
        let mut at = text.len();
        for (i, c) in text.char_indices() {
            if units >= want {
                at = i;
                break;
            }
            units += c.len_utf16();
        }
        // from the start of the word the place is in
        let start = text[..at].rfind(char::is_whitespace).map(|i| i + 1).unwrap_or(0);
        let rest: String = text[start..].chars().take(n).collect();
        let rest = if text[start..].chars().count() > n { rest.rsplit_once(char::is_whitespace).map(|(a, _)| a.to_string()).unwrap_or(rest) } else { rest };
        Some(ReadingPlace { fraction: want as f64 / total as f64, excerpt: rest.split_whitespace().collect::<Vec<_>>().join(" ") })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::PaperMeta;

    fn lib() -> (std::path::PathBuf, std::sync::Arc<Library>) {
        let dir = std::env::temp_dir().join(format!("lunta-reading-now-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        let l = Library::open(dir.join("lib").display().to_string(), dir.join("cache").display().to_string(), "t".into()).unwrap();
        (dir, l)
    }

    #[test]
    fn newest_place_from_any_device() {
        let (dir, l) = lib();
        let a = l.add_paper(PaperMeta { title: "A".into(), ..Default::default() }, None, None, None).unwrap();
        let b = l.add_paper(PaperMeta { title: "B".into(), ..Default::default() }, None, None, None).unwrap();
        let pos = dir.join("lib/positions");
        std::fs::create_dir_all(&pos).unwrap();
        // the Mac read A's reading view at 1000 s and B's PDF (page only) at 3000 s; the iPhone read A at 2000 s
        std::fs::write(pos.join("mac.json"), format!(r#"{{"{}": {{"offset": 10, "at": 1000, "device": "Mac", "model": "MacBook Air"}},
            "{}": {{"offset": 0, "at": -63114076800, "device": "Mac", "page": 4, "pageAt": 3000}},
            "gone": {{"offset": 5, "at": 9000, "device": "Mac"}}}}"#, a.id, b.id)).unwrap();
        std::fs::write(pos.join("phone.json"), format!(r#"{{"{}": {{"offset": 500, "at": 2000, "device": "iPhone"}}}}"#, a.id)).unwrap();
        std::fs::write(pos.join("junk.json"), "not json").unwrap();
        let r = l.reading_now(10);
        assert_eq!(r.iter().map(|x| x.paper_id.as_str()).collect::<Vec<_>>(), [b.id.as_str(), a.id.as_str()], "{r:?}");
        let ms = |s: f64| ((s + SWIFT_EPOCH) * 1000.0) as i64;
        assert_eq!((r[0].offset, r[0].page, r[0].device.as_str()), (None, Some((4, ms(3000.0))), "Mac"));
        assert_eq!((r[1].offset, r[1].device.as_str(), r[1].model.as_deref()), (Some((500, ms(2000.0))), "iPhone", None));
        assert_eq!(l.reading_now(1).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
