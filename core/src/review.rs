//! **Spaced review of highlights**: a few older highlights a day to read again, so what was worth
//! marking comes back before it is forgotten.
//!
//! Each day the apps show up to `limit` cards (5 by default): first the highlights due again,
//! the longest overdue first, then highlights never reviewed that are at least `MIN_AGE_DAYS`
//! old, picked anew each day (the same pick all day, on every device with the same logs). On a
//! card the reader chooses **Keep** (it comes back after 1, 3, 7, 21, then every 60 days: the
//! `INTERVAL_DAYS`, counted from the start of the day it was kept) or **Done with This One**
//! (it never comes back). Cards reviewed today count against the day's limit, so the day's
//! set doesn't refill.
//!
//! The state is a `SetReview` op per highlight in the change log, so it syncs; versions before
//! it skip the op. Highlights of papers in Recently Deleted, figure marks, explanations and
//! summaries are never shown.

use crate::model::*;
use crate::store::OpKind;
use crate::Library;
use serde::{Deserialize, Serialize};

/// Days until a kept highlight is shown again: after the first Keep, the second, … The last
/// repeats.
pub const INTERVAL_DAYS: [i64; 5] = [1, 3, 7, 21, 60];
/// A highlight is first shown once it is this many days old.
pub const MIN_AGE_DAYS: i64 = 7;
/// Cards a day when the app doesn't say.
pub const DEFAULT_LIMIT: u32 = 5;
const DAY_MS: i64 = 86_400_000;

/// A highlight's spaced review (`SetReview`).
#[derive(uniffi::Record, Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct ReviewState {
    /// How many times it was kept.
    pub kept: u32,
    /// When it is shown again (Unix ms); 0: not kept yet.
    pub due: i64,
    /// Done with it: never shown again.
    pub done: bool,
    /// When it was last reviewed (Unix ms): kept or done.
    pub reviewed: i64,
}

impl ReviewState {
    /// Never reviewed: the op puts the highlight back among those never reviewed.
    pub fn is_empty(&self) -> bool {
        self.kept == 0 && self.due == 0 && !self.done
    }
}

/// A highlight to review today.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct ReviewCard {
    pub annotation: Annotation,
    pub paper_title: String,
    /// "Kukanja et al. 2024".
    pub paper_label: String,
    /// How many times it was kept before (0: shown for the first time).
    pub kept: u32,
}

/// Today's review.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct ReviewDay {
    /// The cards still to review today, in order.
    pub cards: Vec<ReviewCard>,
    /// Cards reviewed today (kept or done, on any device).
    pub reviewed_today: u32,
}

/// Whether a highlight may come up for review: the reader's own highlight or note, with words.
pub fn reviewable(a: &Annotation) -> bool {
    matches!(a.kind, AnnotationKind::Highlight | AnnotationKind::Underline | AnnotationKind::Note)
        && !crate::figmark::is_mark(a)
        && !(a.quote.trim().is_empty() && a.note.trim().is_empty())
}

/// The state after Keep, at `now`, on the day starting at `day_start`.
pub fn kept(old: Option<&ReviewState>, now: i64, day_start: i64) -> ReviewState {
    let kept = old.map_or(0, |s| s.kept) + 1;
    let days = INTERVAL_DAYS[(kept as usize - 1).min(INTERVAL_DAYS.len() - 1)];
    ReviewState { kept, due: day_start + days * DAY_MS, done: false, reviewed: now }
}

/// FNV-1a: the same everywhere and in every version, so devices pick the same new cards.
fn fnv(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

impl Library {
    fn review_state_of(&self, annotation: &str) -> Option<ReviewState> {
        let g = self.inner.lock().unwrap();
        g.state.reviews.get(annotation).map(|(_, s)| s.clone())
    }

    fn write_review(&self, annotation: &str, state: ReviewState) -> Result<()> {
        let a = self.annotation(annotation.to_string()).ok_or_else(|| CoreError::NotFound(annotation.to_string()))?;
        self.op(OpKind::SetReview { paper: a.paper_id, annotation: a.id, state })
    }
}

#[uniffi::export]
impl Library {
    /// Today's highlights to review: at most `limit` (0: `DEFAULT_LIMIT`) less those reviewed
    /// since `day_start` (the start of the reader's day, Unix ms). `now`: Unix ms.
    pub fn review_today(&self, now: i64, day_start: i64, limit: u32) -> ReviewDay {
        let limit = if limit == 0 { DEFAULT_LIMIT } else { limit } as usize;
        let g = self.inner.lock().unwrap();
        let st = &g.state;
        let reviewed_today = st.reviews.values().filter(|(_, s)| s.reviewed >= day_start).count();
        let day = day_start.div_euclid(DAY_MS).to_string();
        let mut due: Vec<(i64, &Annotation)> = Vec::new();
        let mut new: Vec<(u64, &Annotation)> = Vec::new();
        for (pid, anns) in &st.annotations {
            if !st.papers.contains_key(pid) {
                continue;
            }
            for a in anns.values().filter(|a| reviewable(a)) {
                match st.reviews.get(&a.id) {
                    Some((_, s)) if s.done => {}
                    Some((_, s)) => {
                        if s.due <= now && s.reviewed < day_start {
                            due.push((s.due, a));
                        }
                    }
                    None => {
                        if a.created <= now - MIN_AGE_DAYS * DAY_MS {
                            new.push((fnv(&format!("{day}:{}", a.id)), a));
                        }
                    }
                }
            }
        }
        due.sort_by(|x, y| (x.0, &x.1.id).cmp(&(y.0, &y.1.id)));
        new.sort_by(|x, y| (x.0, &x.1.id).cmp(&(y.0, &y.1.id)));
        let cards = due
            .into_iter()
            .map(|(_, a)| a)
            .chain(new.into_iter().map(|(_, a)| a))
            .take(limit.saturating_sub(reviewed_today))
            .map(|a| {
                let meta = &st.papers[&a.paper_id].meta;
                ReviewCard {
                    annotation: a.clone(),
                    paper_title: meta.title.clone(),
                    paper_label: crate::outline::author_year(meta),
                    kept: st.reviews.get(&a.id).map_or(0, |(_, s)| s.kept),
                }
            })
            .collect();
        ReviewDay { cards, reviewed_today: reviewed_today as u32 }
    }

    /// How many cards are left today (the sidebar's count): `review_today`'s.
    pub fn review_count(&self, now: i64, day_start: i64, limit: u32) -> u32 {
        self.review_today(now, day_start, limit).cards.len() as u32
    }

    /// Keep: the highlight comes back after the next interval. Returns its state before, for Undo.
    pub fn review_keep(&self, annotation: String, now: i64, day_start: i64) -> Result<ReviewState> {
        let old = self.review_state_of(&annotation);
        self.write_review(&annotation, kept(old.as_ref(), now, day_start))?;
        Ok(old.unwrap_or_default())
    }

    /// Done with This One: never shown again. Returns its state before, for Undo.
    pub fn review_done(&self, annotation: String, now: i64) -> Result<ReviewState> {
        let old = self.review_state_of(&annotation).unwrap_or_default();
        self.write_review(&annotation, ReviewState { done: true, reviewed: now, ..old.clone() })?;
        Ok(old)
    }

    /// The highlight's review state (an empty one if never reviewed).
    pub fn review_state(&self, annotation: String) -> ReviewState {
        self.review_state_of(&annotation).unwrap_or_default()
    }

    /// Sets the state back (Undo of Keep or Done; an empty state: as never reviewed).
    pub fn set_review_state(&self, annotation: String, state: ReviewState) -> Result<()> {
        self.write_review(&annotation, state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    const DAY: i64 = DAY_MS;

    fn lib(dir: &std::path::Path, device: &str) -> Arc<Library> {
        Library::open(dir.join("lib").to_string_lossy().into(), dir.join(format!("cache-{device}")).to_string_lossy().into(), device.into()).unwrap()
    }

    /// A library with `n` highlights in one paper, made now.
    fn with_highlights(n: usize) -> (tempfile::TempDir, Arc<Library>, String, Vec<String>) {
        let d = tempfile::tempdir().unwrap();
        let l = lib(d.path(), "a");
        let text: String = (0..n).map(|i| format!("Sentence number {i} says something new. ")).collect();
        let p = l
            .add_paper(PaperMeta { title: "Lesions over time".into(), authors: vec!["Petra Kukanja".into(), "A B".into(), "C D".into()], date: "2024".into(), ..Default::default() }, None, None, Some(text))
            .unwrap()
            .id;
        let ids = (0..n).map(|i| l.add_highlight(p.clone(), format!("Sentence number {i} says something new."), None, "yellow".into(), String::new()).unwrap().id).collect();
        (d, l, p, ids)
    }

    fn day_of(t: i64) -> i64 {
        t.div_euclid(DAY) * DAY
    }

    #[test]
    fn new_highlights_wait_a_week_then_come_a_few_a_day() {
        let (_d, l, _p, ids) = with_highlights(8);
        let now = now_ms();
        assert!(l.review_today(now, day_of(now), 5).cards.is_empty(), "too new");
        let later = now + 8 * DAY;
        let day = l.review_today(later, day_of(later), 5);
        assert_eq!(day.cards.len(), 5);
        assert_eq!(day.reviewed_today, 0);
        assert!(day.cards.iter().all(|c| ids.contains(&c.annotation.id) && c.kept == 0));
        assert_eq!(day.cards[0].paper_label, "Kukanja et al. 2024");
        // the same pick all day
        assert_eq!(l.review_today(later + 3_600_000, day_of(later), 5), day);
        assert_eq!(l.review_count(later, day_of(later), 5), 5);
        assert_eq!(l.review_today(later, day_of(later), 0).cards.len(), DEFAULT_LIMIT as usize);
    }

    #[test]
    fn keep_spaces_them_out_and_done_ends_it() {
        let (_d, l, _p, ids) = with_highlights(1);
        let id = ids[0].clone();
        let mut t = now_ms() + 10 * DAY;
        for days in INTERVAL_DAYS.iter().chain([60, 60].iter()) {
            let today = l.review_today(t, day_of(t), 5);
            assert_eq!(today.cards.len(), 1, "due again");
            l.review_keep(id.clone(), t, day_of(t)).unwrap();
            // reviewed: gone for today, and the day's set doesn't refill
            let after = l.review_today(t, day_of(t), 5);
            assert!(after.cards.is_empty());
            assert_eq!(after.reviewed_today, 1);
            // not the day before it is due
            let before = t + (days - 1) * DAY;
            assert!(l.review_today(before, day_of(before), 5).cards.is_empty(), "{days} days");
            t += days * DAY;
        }
        assert_eq!(l.review_state(id.clone()).kept, 7);
        l.review_done(id.clone(), t).unwrap();
        let far = t + 400 * DAY;
        assert!(l.review_today(far, day_of(far), 5).cards.is_empty(), "done with it");
        assert!(l.review_state(id).done);
    }

    #[test]
    fn overdue_first_and_the_days_limit_counts_what_was_reviewed() {
        let (_d, l, _p, ids) = with_highlights(6);
        let t0 = now_ms() + 8 * DAY;
        l.review_keep(ids[4].clone(), t0, day_of(t0)).unwrap();
        l.review_keep(ids[2].clone(), t0 + 1, day_of(t0)).unwrap();
        let t = t0 + 5 * DAY;
        let day = l.review_today(t, day_of(t), 3);
        let shown: Vec<&str> = day.cards.iter().map(|c| c.annotation.id.as_str()).collect();
        assert_eq!(shown.len(), 3);
        assert!(shown[..2].contains(&ids[4].as_str()) && shown[..2].contains(&ids[2].as_str()), "due ones first: {shown:?}");
        assert_eq!(day.cards[0].kept, 1);
        l.review_done(shown[2].to_string(), t).unwrap();
        assert_eq!(l.review_today(t, day_of(t), 3).cards.len(), 2);
    }

    #[test]
    fn undo_puts_the_state_back() {
        let (_d, l, _p, ids) = with_highlights(1);
        let t = now_ms() + 8 * DAY;
        let old = l.review_keep(ids[0].clone(), t, day_of(t)).unwrap();
        assert!(old.is_empty());
        l.set_review_state(ids[0].clone(), old).unwrap();
        assert!(l.review_state(ids[0].clone()).is_empty());
        let day = l.review_today(t, day_of(t), 5);
        assert_eq!((day.cards.len(), day.reviewed_today), (1, 0));
        let old = l.review_done(ids[0].clone(), t).unwrap();
        l.set_review_state(ids[0].clone(), old).unwrap();
        assert_eq!(l.review_today(t, day_of(t), 5).cards.len(), 1);
    }

    #[test]
    fn syncs_and_leaves_out_deleted_papers_and_other_kinds() {
        let (d, l, p, ids) = with_highlights(2);
        let t = now_ms() + 8 * DAY;
        l.review_done(ids[0].clone(), t).unwrap();
        // another device reads the same logs
        let other = lib(d.path(), "b");
        assert!(other.review_state(ids[0].clone()).done);
        assert_eq!(other.review_today(t, day_of(t), 5).cards.len(), 1);
        // a deleted highlight, then a paper in Recently Deleted
        l.delete_annotation(p.clone(), ids[1].clone()).unwrap();
        assert!(l.review_today(t, day_of(t), 5).cards.is_empty());
        let (_d2, l2, p2, _) = with_highlights(2);
        l2.delete_paper(p2).unwrap();
        assert!(l2.review_today(t, day_of(t), 5).cards.is_empty());
        // a figure mark and an explanation are not reviewed
        let mark = Annotation { kind: AnnotationKind::FigureMark, location: "figure".into(), quote: "Figure 1 (region)".into(), ..sample(&p) };
        let expl = Annotation { kind: AnnotationKind::Explanation, quote: "x".into(), note: "y".into(), ..sample(&p) };
        assert!(!reviewable(&mark) && !reviewable(&expl));
        assert!(reviewable(&Annotation { kind: AnnotationKind::Note, note: "a note".into(), ..sample(&p) }));
        assert!(!reviewable(&sample(&p)));
    }

    #[test]
    fn older_versions_skip_the_op() {
        let line = r#"{"at":1,"device":"x","op":"set_review","paper":"p","annotation":"a","state":{"kept":1,"due":5,"done":false,"reviewed":1}}"#;
        let op: crate::store::Op = serde_json::from_str(line).unwrap();
        assert!(matches!(op.kind, OpKind::SetReview { .. }));
        // what an older version sees: an op it doesn't know (skipped quietly by Store::replay)
        #[derive(serde::Deserialize, Debug)]
        #[serde(tag = "op", rename_all = "snake_case")]
        #[allow(dead_code)]
        enum Old {
            SetRead { paper: String, read: bool },
        }
        let e = serde_json::from_str::<Old>(line).unwrap_err();
        assert!(e.is_data() && e.to_string().contains("unknown variant"));
    }

    fn sample(p: &str) -> Annotation {
        Annotation {
            id: "x".into(),
            paper_id: p.into(),
            kind: AnnotationKind::Highlight,
            color: "yellow".into(),
            location: "epub".into(),
            position: String::new(),
            quote: String::new(),
            prefix: String::new(),
            suffix: String::new(),
            note: String::new(),
            created: 0,
            modified: 0,
            spans: String::new(),
        }
    }
}
