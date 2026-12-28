//! Reading positions, in the same files the Mac and iPhone apps use
//! (apple/Shared/ReadingPosition.swift): each device writes only its own
//! `<library>/positions/<device-id>.json`, a map paper id → `{offset, at, device}`, and a reader
//! opens at the newest position from any device. `offset` is a character offset into the page's
//! text (the same on every device); `at` is a Swift `Date` as JSONEncoder writes it by default,
//! i.e. seconds since 2001-01-01; `device` is a label for the "continuing where you left off on
//! your …" note.
//!
//! Since 1.4.4 a spot can also have the PDF's page last read on the device (`page`, 0 is the
//! first, `pageY`, how far down it the top of the screen was, 0 to 1, and `pageAt`, when) and the
//! device's model (`model`, "MacBook Pro", to tell two devices of one kind apart). All are optional, kept when the reading view's place is saved, and
//! not written when there are none, so older apps read the file as before. A spot with only a
//! page has Swift's `Date.distantPast` as its `at`, which is never the newest reading-view place.
//!
//! Positions are not in the core's op log (they change all the time); this module is the desktop
//! counterpart of ReadingPositions in Swift.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Seconds between 1970-01-01 and 2001-01-01 (Swift's reference date).
const SWIFT_EPOCH: f64 = 978_307_200.0;

/// Swift's `Date.distantPast` as JSONEncoder writes it (seconds since 2001-01-01): the `at` of a
/// spot that has only the PDF's page.
const DISTANT_PAST: f64 = -63_114_076_800.0;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Spot {
    pub offset: i64,
    pub at: f64,
    pub device: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<i64>,
    #[serde(rename = "pageAt", default, skip_serializing_if = "Option::is_none")]
    pub page_at: Option<f64>,
    #[serde(rename = "pageY", default, skip_serializing_if = "Option::is_none")]
    pub page_y: Option<f64>,
}

#[derive(Serialize, Clone, Debug)]
pub struct Latest {
    pub offset: i64,
    pub device: String,
    /// True if this device saved it.
    pub mine: bool,
    /// Where it was saved, for "… on your Mac": "your Mac", "your other Windows PC", "one of
    /// your iPhones"; none if on this device (`saved_on`).
    pub from: Option<String>,
}

/// The PDF's page last read on any device.
#[derive(Serialize, Clone, Debug)]
pub struct LatestPage {
    /// 0 is the first.
    pub page: i64,
    /// How far down the page (0 its top, 1 its bottom).
    pub y: f64,
    pub mine: bool,
    /// As in `Latest`.
    pub from: Option<String>,
    /// When it was read: "2 hours ago" (`ago`).
    pub ago: String,
}

fn folder(root: &Path) -> PathBuf {
    root.join("positions")
}

fn read(path: &Path) -> BTreeMap<String, Spot> {
    std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn now_swift() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
        - SWIFT_EPOCH
}

/// Saves this device's position for a paper (skipped if it moved fewer than 40 characters, like
/// the apps). Only ever writes this device's own file, atomically.
pub fn save(root: &Path, device_id: &str, label: &str, paper: &str, offset: i64) -> std::io::Result<()> {
    let dir = folder(root);
    let path = dir.join(format!("{device_id}.json"));
    let mut mine = read(&path);
    if let Some(old) = mine.get(paper) {
        if (old.offset - offset).abs() < 40 {
            return Ok(());
        }
    }
    // (the PDF's page kept)
    let mut spot = mine.remove(paper).unwrap_or(Spot { offset, at: 0.0, device: String::new(), model: None, page: None, page_at: None, page_y: None });
    spot.offset = offset;
    spot.at = now_swift();
    spot.device = label.to_string();
    mine.insert(paper.to_string(), spot);
    write(&dir, &path, device_id, &mine)
}

/// Saves the PDF's page this device is at (0 is the first) and how far down it (`y`, 0 to 1), the
/// reading view's place kept.
pub fn save_page(root: &Path, device_id: &str, label: &str, paper: &str, page: i64, y: Option<f64>) -> std::io::Result<()> {
    let dir = folder(root);
    let path = dir.join(format!("{device_id}.json"));
    let mut mine = read(&path);
    // only the page read so far: a place no reader takes for the newest reading-view place
    let mut spot = mine.remove(paper).unwrap_or(Spot { offset: 0, at: DISTANT_PAST, device: String::new(), model: None, page: None, page_at: None, page_y: None });
    spot.page = Some(page.max(0));
    spot.page_y = y.filter(|y| y.is_finite()).map(|y| y.clamp(0.0, 1.0));
    spot.page_at = Some(now_swift());
    spot.device = label.to_string();
    mine.insert(paper.to_string(), spot);
    write(&dir, &path, device_id, &mine)
}

fn write(dir: &Path, path: &Path, device_id: &str, mine: &BTreeMap<String, Spot>) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(".{device_id}.json.tmp"));
    std::fs::write(&tmp, serde_json::to_vec(mine).unwrap_or_default())?;
    std::fs::rename(tmp, path)
}

/// When a spot was saved: its reading view's place (`reading`) or its PDF's page.
fn time(s: &Spot, reading: bool) -> Option<f64> {
    if reading {
        (s.at > DISTANT_PAST).then_some(s.at)
    } else {
        s.page.and(s.page_at)
    }
}

/// The newest spot for a paper (by `time`), whether it is this device's, and how many devices of
/// each kind keep positions in the library (this one counted as `label`).
fn newest(root: &Path, device_id: &str, label: &str, paper: &str, reading: bool) -> Option<(Spot, bool, BTreeMap<String, usize>)> {
    let rd = std::fs::read_dir(folder(root)).ok()?;
    let mut best: Option<(Spot, bool, f64)> = None;
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    kinds.insert(label.to_string(), 1);
    for e in rd.filter_map(|e| e.ok()) {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || p.extension().map_or(true, |x| x != "json") {
            continue;
        }
        let mine = name == format!("{device_id}.json");
        let mut all = read(&p);
        if !mine {
            // the device's kind, as its newest spot says (an iPad's older spots say "iPhone")
            let when = |s: &Spot| s.at.max(s.page_at.unwrap_or(DISTANT_PAST));
            if let Some(k) = all.values().max_by(|a, b| when(*a).total_cmp(&when(*b))).map(|s| s.device.clone()) {
                *kinds.entry(k).or_default() += 1;
            }
        }
        if let Some(s) = all.remove(paper) {
            if let Some(t) = time(&s, reading) {
                if best.as_ref().map_or(true, |(_, _, b)| t > *b) {
                    best = Some((s, mine, t));
                }
            }
        }
    }
    best.map(|(s, mine, _)| (s, mine, kinds))
}

/// Where a spot was saved, as the Apple apps say it (FoundSpot in apple/Shared/ReadingSpot.swift):
/// "your Mac"; with several devices of its kind, its model ("your MacBook Pro") where it has one,
/// else "your other Windows PC" (one of this device's kind) or "one of your iPhones". None when it
/// is this device's. Never a device's own name.
pub fn saved_on(s: &Spot, mine: bool, kinds: &BTreeMap<String, usize>, here: &str) -> Option<String> {
    if mine {
        return None;
    }
    let kind = &s.device;
    let same = kind == here;
    if kinds.get(kind).copied().unwrap_or(1) <= 1 && !same {
        return Some(format!("your {kind}"));
    }
    if let Some(m) = s.model.as_ref().filter(|m| !m.is_empty()) {
        return Some(format!("your {m}"));
    }
    Some(if same { format!("your other {kind}") } else { format!("one of your {kind}s") })
}

/// The most recent position for a paper from any device.
pub fn latest(root: &Path, device_id: &str, label: &str, paper: &str) -> Option<Latest> {
    let (s, mine, kinds) = newest(root, device_id, label, paper, true)?;
    let from = saved_on(&s, mine, &kinds, label);
    Some(Latest { offset: s.offset, device: s.device, mine, from })
}

/// The PDF's most recent page for a paper from any device.
pub fn latest_page(root: &Path, device_id: &str, label: &str, paper: &str) -> Option<LatestPage> {
    let (s, mine, kinds) = newest(root, device_id, label, paper, false)?;
    let from = saved_on(&s, mine, &kinds, label);
    let ago = ago(now_swift() - s.page_at.unwrap_or_else(now_swift));
    Some(LatestPage { page: s.page.unwrap_or(0), y: s.page_y.unwrap_or(0.0), mine, from, ago })
}

/// How long ago, in a few words, from seconds: "just now", "5 min ago", "2 hours ago",
/// "yesterday", "12 days ago" (as the Apple apps say it, timeAgo in ReadingSpot.swift).
pub fn ago(secs: f64) -> String {
    let min = (secs / 60.0).round() as i64;
    if min < 1 {
        return "just now".into();
    }
    if min < 60 {
        return format!("{min} min ago");
    }
    let hours = (min as f64 / 60.0).round() as i64;
    if hours < 24 {
        return if hours == 1 { "1 hour ago".into() } else { format!("{hours} hours ago") };
    }
    let days = (hours as f64 / 24.0).round() as i64;
    if days <= 1 { "yesterday".into() } else { format!("{days} days ago") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_newest_wins() {
        let root = std::env::temp_dir().join(format!("lunta-pos-{}", uuid::Uuid::new_v4()));
        // another device's file, as the Swift app writes it
        std::fs::create_dir_all(root.join("positions")).unwrap();
        std::fs::write(root.join("positions/mac-1.json"), r#"{"p1":{"offset":500,"at":100.5,"device":"Mac"}}"#).unwrap();
        let l = latest(&root, "linux-1", "Linux PC", "p1").unwrap();
        assert_eq!((l.device.as_str(), l.from.as_deref()), ("Mac", Some("your Mac")));
        save(&root, "linux-1", "Linux PC", "p1", 900).unwrap();
        let l = latest(&root, "linux-1", "Linux PC", "p1").unwrap();
        assert_eq!((l.offset, l.mine, l.from), (900, true, None));
        // the other device's file is untouched
        assert!(std::fs::read_to_string(root.join("positions/mac-1.json")).unwrap().contains("500"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn pdf_pages_beside_the_place() {
        let root = std::env::temp_dir().join(format!("lunta-pos-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("positions")).unwrap();
        // an iPad's file, as the 1.4.4 Swift app writes it: the reading view's place and the PDF's page
        std::fs::write(
            root.join("positions/ipad-1.json"),
            r#"{"p1":{"offset":500,"at":100.5,"device":"iPad","page":11,"pageAt":200.0},"p2":{"offset":0,"at":-63114076800,"device":"iPad","page":3,"pageAt":150.0}}"#,
        )
        .unwrap();
        let pg = latest_page(&root, "linux-1", "Linux PC", "p1").unwrap();
        assert_eq!((pg.page, pg.mine, pg.from.as_deref()), (11, false, Some("your iPad")));
        // a spot with only a page is never the reading view's place
        assert!(latest(&root, "linux-1", "Linux PC", "p2").is_none());
        assert_eq!(latest_page(&root, "linux-1", "Linux PC", "p2").unwrap().page, 3);
        // this device's page, then its place: each kept when the other is saved
        save_page(&root, "linux-1", "Linux PC", "p1", 4, None).unwrap();
        let pg = latest_page(&root, "linux-1", "Linux PC", "p1").unwrap();
        assert_eq!((pg.page, pg.mine, pg.from), (4, true, None));
        assert_eq!(latest(&root, "linux-1", "Linux PC", "p1").unwrap().device, "iPad", "a page alone doesn't make a newer place");
        save(&root, "linux-1", "Linux PC", "p1", 900).unwrap();
        assert_eq!(latest_page(&root, "linux-1", "Linux PC", "p1").unwrap().page, 4, "the page kept");
        save_page(&root, "linux-1", "Linux PC", "p1", 5, Some(0.4)).unwrap();
        assert_eq!(latest(&root, "linux-1", "Linux PC", "p1").unwrap().offset, 900, "the place kept");
        let pg = latest_page(&root, "linux-1", "Linux PC", "p1").unwrap();
        assert_eq!((pg.page, pg.y, pg.ago.as_str()), (5, 0.4, "just now"), "how far down the page");
        // another device's place on its page, and when
        std::fs::write(
            root.join("positions/ipad-1.json"),
            format!(r#"{{"p3":{{"offset":0,"at":-63114076800,"device":"iPad","page":7,"pageY":0.75,"pageAt":{}}}}}"#, now_swift() - 2.0 * 3600.0),
        )
        .unwrap();
        let pg = latest_page(&root, "linux-1", "Linux PC", "p3").unwrap();
        assert_eq!((pg.page, pg.y, pg.from.as_deref(), pg.ago.as_str()), (7, 0.75, Some("your iPad"), "2 hours ago"));
        // the file still reads as before (no page fields where there are none)
        let text = std::fs::read_to_string(root.join("positions/linux-1.json")).unwrap();
        assert!(!text.contains("model"), "{text}");
        assert!(text.contains(r#""pageY":0.4"#), "{text}");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn device_words() {
        let spot = |device: &str, model: Option<&str>| Spot { offset: 1, at: 1.0, device: device.into(), model: model.map(Into::into), page: None, page_at: None, page_y: None };
        let kinds = |k: &[(&str, usize)]| k.iter().map(|(a, b)| (a.to_string(), *b)).collect::<BTreeMap<_, _>>();
        assert_eq!(saved_on(&spot("Mac", None), false, &kinds(&[("Mac", 1), ("Linux PC", 1)]), "Linux PC").as_deref(), Some("your Mac"));
        assert_eq!(saved_on(&spot("Mac", None), true, &kinds(&[("Mac", 1)]), "Mac"), None);
        assert_eq!(saved_on(&spot("Linux PC", None), false, &kinds(&[("Linux PC", 2)]), "Linux PC").as_deref(), Some("your other Linux PC"));
        assert_eq!(saved_on(&spot("iPhone", None), false, &kinds(&[("iPhone", 2), ("Linux PC", 1)]), "Linux PC").as_deref(), Some("one of your iPhones"));
        assert_eq!(saved_on(&spot("Mac", Some("MacBook Air")), false, &kinds(&[("Mac", 2), ("Linux PC", 1)]), "Linux PC").as_deref(), Some("your MacBook Air"));
    }

    #[test]
    fn how_long_ago() {
        assert_eq!(ago(20.0), "just now");
        assert_eq!(ago(300.0), "5 min ago");
        assert_eq!(ago(3600.0), "1 hour ago");
        assert_eq!(ago(7200.0), "2 hours ago");
        assert_eq!(ago(30.0 * 3600.0), "yesterday");
        assert_eq!(ago(12.0 * 86400.0), "12 days ago");
    }
}
