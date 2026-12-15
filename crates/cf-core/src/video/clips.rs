//! The cut of a recording: which parts of the source play, in which order and how fast.
//!
//! Two clocks meet here. *Source* time is a position in the recorded files (and in
//! `timeline.json`); *output* time is a position in the edited video. Every layer (clicks,
//! keys, annotations, zooms) is stored in source time, so it stays on its moment when the
//! cut changes.

use serde::{Deserialize, Serialize};

/// Slowest playback speed.
pub const MIN_SPEED: f32 = 0.25;
/// Fastest playback speed.
pub const MAX_SPEED: f32 = 4.0;
/// Shortest clip an edit may leave (shorter pieces are not split off).
pub const MIN_CLIP_MS: u64 = 100;

/// A source range played at a speed.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    /// First source millisecond.
    pub start: u64,
    /// End of the range (exclusive), in source milliseconds.
    pub end: u64,
    /// Playback speed (1 = as recorded).
    pub speed: f32,
}

impl Clip {
    /// Source length.
    pub const fn source_len(&self) -> u64 {
        self.end.saturating_sub(self.start)
    }

    /// Length in the edited video.
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )] // lengths are far below f64's exact range and non-negative
    pub fn output_len(&self) -> u64 {
        (self.source_len() as f64 / f64::from(self.speed.max(MIN_SPEED))).round() as u64
    }

    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    fn source_at(&self, offset: u64) -> u64 {
        let scaled = (offset as f64 * f64::from(self.speed)).round() as u64;
        (self.start + scaled).min(self.end.saturating_sub(1).max(self.start))
    }

    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    fn offset_of(&self, source: u64) -> u64 {
        ((source - self.start) as f64 / f64::from(self.speed)).round() as u64
    }
}

/// The ordered clips of the edited video; never empty.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sequence {
    clips: Vec<Clip>,
}

impl Default for Sequence {
    fn default() -> Self {
        Self::whole(MIN_CLIP_MS)
    }
}

impl Sequence {
    /// The whole recording, unchanged.
    pub fn whole(duration: u64) -> Self {
        Self {
            clips: vec![Clip {
                start: 0,
                end: duration.max(1),
                speed: 1.0,
            }],
        }
    }

    /// The clips in playing order.
    pub fn clips(&self) -> &[Clip] {
        &self.clips
    }

    /// Whether the recording plays unchanged from `0` to `duration`.
    pub fn is_whole(&self, duration: u64) -> bool {
        matches!(self.clips.as_slice(), [c] if c.start == 0 && c.end >= duration && (c.speed - 1.0).abs() < f32::EPSILON)
    }

    /// Length of the edited video.
    pub fn duration(&self) -> u64 {
        self.clips.iter().map(Clip::output_len).sum()
    }

    /// Where clip `index` starts in the edited video.
    pub fn clip_start(&self, index: usize) -> u64 {
        self.clips.iter().take(index).map(Clip::output_len).sum()
    }

    /// The clip playing at output time `out` and the source time shown then. Past the end,
    /// the last frame.
    pub fn locate(&self, out: u64) -> (usize, u64) {
        let mut start = 0;
        for (index, clip) in self.clips.iter().enumerate() {
            let len = clip.output_len();
            if out < start + len {
                return (index, clip.source_at(out - start));
            }
            start += len;
        }
        let last = self.clips.len() - 1;
        (last, self.clips[last].source_at(u64::MAX / 8))
    }

    /// The source time shown at output time `out`.
    pub fn source_at(&self, out: u64) -> u64 {
        self.locate(out).1
    }

    /// When source time `source` plays in the edited video (its first appearance), or
    /// `None` when it was cut out.
    pub fn output_of(&self, source: u64) -> Option<u64> {
        let mut start = 0;
        for clip in &self.clips {
            if (clip.start..clip.end).contains(&source) {
                return Some(start + clip.offset_of(source));
            }
            start += clip.output_len();
        }
        None
    }

    /// Output times where one clip joins the next.
    pub fn joins(&self) -> Vec<u64> {
        let mut at = 0;
        let mut joins = Vec::with_capacity(self.clips.len());
        for clip in &self.clips[..self.clips.len() - 1] {
            at += clip.output_len();
            joins.push(at);
        }
        joins
    }

    /// Splits the clip playing at `out` there; `false` when too close to a clip edge.
    pub fn split(&mut self, out: u64) -> bool {
        let (index, source) = self.locate(out);
        let clip = self.clips[index];
        if source < clip.start + MIN_CLIP_MS || source + MIN_CLIP_MS > clip.end {
            return false;
        }
        self.clips[index].end = source;
        self.clips.insert(
            index + 1,
            Clip {
                start: source,
                ..clip
            },
        );
        true
    }

    /// Removes clip `index`; the last clip can't be removed.
    pub fn delete(&mut self, index: usize) -> bool {
        if self.clips.len() < 2 || index >= self.clips.len() {
            return false;
        }
        self.clips.remove(index);
        true
    }

    /// Removes output time `from..to`; refuses when nothing (or everything) would go.
    pub fn cut(&mut self, from: u64, to: u64) -> bool {
        let (from, to) = (from.min(to), from.max(to).min(self.duration()));
        if to <= from || self.duration() - (to - from) < MIN_CLIP_MS {
            return false;
        }
        let mut kept = Vec::with_capacity(self.clips.len() + 1);
        let mut start = 0;
        for clip in &self.clips {
            let len = clip.output_len();
            let (a, b) = (start, start + len);
            start = b;
            if b <= from || a >= to {
                kept.push(*clip);
                continue;
            }
            if from > a {
                let end = clip.source_at(from - a);
                kept.push(Clip { end, ..*clip });
            }
            if to < b {
                let begin = clip.source_at(to - a);
                kept.push(Clip {
                    start: begin,
                    ..*clip
                });
            }
        }
        kept.retain(|c| c.source_len() > 0);
        if kept.is_empty() {
            return false;
        }
        self.clips = kept;
        true
    }

    /// Removes everything before output time `out`.
    pub fn trim_start(&mut self, out: u64) -> bool {
        self.cut(0, out)
    }

    /// Removes everything from output time `out` on.
    pub fn trim_end(&mut self, out: u64) -> bool {
        self.cut(out, self.duration())
    }

    /// Sets clip `index`'s speed (clamped to [`MIN_SPEED`]–[`MAX_SPEED`]).
    pub fn set_speed(&mut self, index: usize, speed: f32) {
        if let Some(clip) = self.clips.get_mut(index) {
            clip.speed = speed.clamp(MIN_SPEED, MAX_SPEED);
        }
    }
}

/// The candidate closest to `t` within `tolerance`, else `t` itself (timeline snapping to
/// clicks, pauses and clip joins).
pub fn snap(t: u64, candidates: &[u64], tolerance: u64) -> u64 {
    candidates
        .iter()
        .copied()
        .filter(|c| c.abs_diff(t) <= tolerance)
        .min_by_key(|c| c.abs_diff(t))
        .unwrap_or(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_whole_recording_maps_one_to_one() {
        let seq = Sequence::whole(10_000);
        assert!(seq.is_whole(10_000));
        assert_eq!(seq.duration(), 10_000);
        assert_eq!(seq.source_at(1_234), 1_234);
        assert_eq!(seq.output_of(5_000), Some(5_000));
        assert_eq!(
            seq.source_at(99_999),
            9_999,
            "past the end shows the last frame"
        );
    }

    #[test]
    fn splitting_makes_two_clips_with_the_same_content() {
        let mut seq = Sequence::whole(10_000);
        assert!(seq.split(4_000));
        assert_eq!(seq.clips().len(), 2);
        assert_eq!(seq.duration(), 10_000);
        assert_eq!(seq.joins(), vec![4_000]);
        assert!(!seq.split(4_050), "too close to the join");
        assert_eq!(seq.locate(4_000), (1, 4_000));
    }

    #[test]
    fn cutting_removes_the_range_and_shifts_later_content() {
        let mut seq = Sequence::whole(10_000);
        assert!(seq.cut(2_000, 5_000));
        assert_eq!(seq.duration(), 7_000);
        assert_eq!(seq.source_at(1_999), 1_999);
        assert_eq!(seq.source_at(2_000), 5_000);
        assert_eq!(seq.output_of(3_000), None);
        assert_eq!(seq.output_of(6_000), Some(3_000));
        assert!(!seq.cut(0, 10_000), "can't cut everything");
    }

    #[test]
    fn trimming_keeps_the_middle() {
        let mut seq = Sequence::whole(10_000);
        assert!(seq.trim_start(1_000));
        assert!(seq.trim_end(8_000));
        assert_eq!(seq.duration(), 8_000);
        assert_eq!(seq.source_at(0), 1_000);
        assert_eq!(seq.clips()[0].end, 9_000);
    }

    #[test]
    fn speed_changes_the_output_length() {
        let mut seq = Sequence::whole(10_000);
        seq.split(4_000);
        seq.set_speed(1, 2.0);
        assert_eq!(seq.duration(), 7_000);
        assert_eq!(seq.source_at(5_000), 6_000);
        assert_eq!(seq.output_of(8_000), Some(6_000));
        seq.set_speed(0, 100.0);
        assert!((seq.clips()[0].speed - MAX_SPEED).abs() < f32::EPSILON);
    }

    #[test]
    fn deleting_keeps_at_least_one_clip() {
        let mut seq = Sequence::whole(10_000);
        assert!(!seq.delete(0));
        seq.split(5_000);
        assert!(seq.delete(0));
        assert_eq!(seq.duration(), 5_000);
        assert_eq!(seq.source_at(0), 5_000);
    }

    #[test]
    fn cuts_across_clips_and_speeds() {
        let mut seq = Sequence::whole(10_000);
        seq.split(5_000);
        seq.set_speed(1, 2.0); // 5000 + 2500
        assert!(seq.cut(4_000, 6_000)); // 1000 of clip 0, 1000 out (= 2000 source) of clip 1
        assert_eq!(seq.duration(), 5_500);
        assert_eq!(seq.source_at(4_000), 7_000);
    }

    #[test]
    fn snapping_picks_the_nearest_candidate() {
        assert_eq!(snap(1_020, &[1_000, 1_050], 40), 1_000);
        assert_eq!(snap(1_040, &[1_000, 1_050], 40), 1_050);
        assert_eq!(snap(1_200, &[1_000], 40), 1_200);
    }
}
