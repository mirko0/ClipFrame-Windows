//! Screenshot annotations placed in time: each shows from `start` to `end` (source time)
//! and fades in and out. They are edited with the screenshot editor's [`EditorState`],
//! which knows nothing of time, so after every edit [`reconcile`] carries each item's time
//! range over to the edited list.
//!
//! [`EditorState`]: crate::annotate::EditorState

use serde::{Deserialize, Serialize};

use crate::annotate::Annotation;

/// How long a new annotation shows.
pub const DEFAULT_LEN_MS: u64 = 3_000;
/// Fade in and out.
pub const FADE_MS: u64 = 200;
/// Shortest range.
pub const MIN_LEN_MS: u64 = 100;

/// An annotation and when it shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimedAnnotation {
    /// The annotation.
    pub item: Annotation,
    /// First source millisecond.
    pub start: u64,
    /// End (exclusive), source milliseconds.
    pub end: u64,
}

impl TimedAnnotation {
    /// How visible it is at source time `t`.
    #[allow(clippy::cast_precision_loss)] // short durations
    pub fn opacity_at(&self, t: u64) -> f32 {
        if t < self.start || t >= self.end {
            return 0.0;
        }
        let fade = FADE_MS.min((self.end - self.start) / 2).max(1);
        let edge = (t - self.start).min(self.end - t);
        (edge as f32 / fade as f32).min(1.0)
    }

    /// Whether it shows at `t`.
    pub const fn is_visible_at(&self, t: u64) -> bool {
        t >= self.start && t < self.end
    }

    /// Moves its start to `t` (keeping it at least [`MIN_LEN_MS`] long).
    pub fn set_start(&mut self, t: u64) {
        self.start = t.min(self.end.saturating_sub(MIN_LEN_MS));
    }

    /// Moves its end to `t`.
    pub fn set_end(&mut self, t: u64) {
        self.end = t.max(self.start + MIN_LEN_MS);
    }
}

/// The edited list `items` with time ranges: unchanged items keep theirs, changed ones take
/// over the range of the item they replaced (in order), and new ones show from `at` for
/// [`DEFAULT_LEN_MS`] (cut short at `duration`, the source length).
pub fn reconcile(
    old: &[TimedAnnotation],
    items: &[Annotation],
    at: u64,
    duration: u64,
) -> Vec<TimedAnnotation> {
    let mut used = vec![false; old.len()];
    let mut ranges: Vec<Option<(u64, u64)>> = items
        .iter()
        .map(|item| {
            let found = old
                .iter()
                .enumerate()
                .position(|(i, o)| !used[i] && o.item == *item)?;
            used[found] = true;
            Some((old[found].start, old[found].end))
        })
        .collect();
    let mut leftovers = old
        .iter()
        .zip(&used)
        .filter(|(_, u)| !**u)
        .map(|(o, _)| (o.start, o.end));
    for range in ranges.iter_mut().filter(|r| r.is_none()) {
        *range = leftovers.next();
    }
    let end = (at + DEFAULT_LEN_MS).min(duration.max(at + MIN_LEN_MS));
    items
        .iter()
        .zip(ranges)
        .map(|(item, range)| {
            let (start, end) = range.unwrap_or((at, end));
            TimedAnnotation {
                item: item.clone(),
                start,
                end,
            }
        })
        .collect()
}

/// Puts `edited` back into `list` at `slots` (ascending indices of the items that were
/// being edited), keeping their place so step numbers don't change: the first ones
/// replace the slots in order, slots left over are removed, extra items go at the end.
/// Returns the indices the edited items now have.
pub fn put_back<T>(list: &mut Vec<T>, slots: &[usize], edited: Vec<T>) -> Vec<usize> {
    let kept = slots.len().min(edited.len());
    let mut edited = edited.into_iter();
    for (&slot, item) in slots.iter().zip(edited.by_ref()) {
        if let Some(place) = list.get_mut(slot) {
            *place = item;
        }
    }
    for &slot in slots[kept..].iter().rev() {
        if slot < list.len() {
            list.remove(slot);
        }
    }
    let mut ids = slots[..kept].to_vec();
    for item in edited {
        ids.push(list.len());
        list.push(item);
    }
    ids
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annotate::{Shape, Style, Vec2};

    fn rect(x: f32) -> Annotation {
        Annotation {
            shape: Shape::Rect {
                a: Vec2::new(x, 0.0),
                b: Vec2::new(x + 10.0, 10.0),
            },
            style: Style::default(),
        }
    }

    fn timed(x: f32, start: u64) -> TimedAnnotation {
        TimedAnnotation {
            item: rect(x),
            start,
            end: start + 1_000,
        }
    }

    #[test]
    fn annotations_fade_at_both_ends() {
        let a = timed(0.0, 1_000);
        assert!(a.opacity_at(999).abs() < f32::EPSILON);
        assert!((a.opacity_at(1_100) - 0.5).abs() < 1e-6);
        assert!((a.opacity_at(1_500) - 1.0).abs() < f32::EPSILON);
        assert!(!a.is_visible_at(2_000));
    }

    #[test]
    fn new_items_start_at_the_playhead() {
        let list = reconcile(&[timed(0.0, 500)], &[rect(0.0), rect(5.0)], 4_000, 60_000);
        assert_eq!((list[0].start, list[1].start), (500, 4_000));
        assert_eq!(list[1].end, 4_000 + DEFAULT_LEN_MS);
        let near_end = reconcile(&[], &[rect(1.0)], 59_000, 60_000);
        assert_eq!(near_end[0].end, 60_000);
    }

    #[test]
    fn moved_and_reordered_items_keep_their_time() {
        let old = [timed(0.0, 100), timed(5.0, 200)];
        let reordered = reconcile(&old, &[rect(5.0), rect(0.0)], 9_000, 60_000);
        assert_eq!((reordered[0].start, reordered[1].start), (200, 100));
        let moved = reconcile(&old, &[rect(0.0), rect(7.0)], 9_000, 60_000);
        assert_eq!(moved[1].start, 200, "a changed item keeps its range");
        let removed = reconcile(&old, &[rect(5.0)], 9_000, 60_000);
        assert_eq!(removed[0].start, 200);
    }

    #[test]
    fn ranges_stay_at_least_minimal() {
        let mut a = timed(0.0, 1_000);
        a.set_start(5_000);
        assert_eq!(a.start, 2_000 - MIN_LEN_MS);
        a.set_end(0);
        assert_eq!(a.end, a.start + MIN_LEN_MS);
    }

    #[test]
    fn edited_items_keep_their_place() {
        let mut list = vec!['a', 'b', 'c', 'd'];
        assert_eq!(put_back(&mut list, &[0, 2], vec!['A', 'C']), [0, 2]);
        assert_eq!(list, ['A', 'b', 'C', 'd']);

        // One of two removed: the later slot goes.
        assert_eq!(put_back(&mut list, &[0, 2], vec!['X']), [0]);
        assert_eq!(list, ['X', 'b', 'd']);

        // A new item goes at the end.
        assert_eq!(put_back(&mut list, &[1], vec!['B', 'N']), [1, 3]);
        assert_eq!(list, ['X', 'B', 'd', 'N']);

        // Everything removed.
        assert_eq!(
            put_back(&mut list, &[1, 3], Vec::new()),
            Vec::<usize>::new()
        );
        assert_eq!(list, ['X', 'd']);
    }
}
