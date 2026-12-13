//! Which captured frames to encode: at most the chosen frame rate, and a repeat of the last
//! frame when the screen has been still for a while (keeps the file seekable).

/// 100 ns units per second.
const SECOND: i64 = 10_000_000;
/// Longest gap between encoded frames on a still screen.
const MAX_GAP: i64 = SECOND;

/// Decides frame by frame; positions are in 100 ns units of the recording.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FramePacer {
    interval: i64,
    last: Option<i64>,
}

impl FramePacer {
    /// A pacer for `fps` frames per second.
    pub fn new(fps: u32) -> Self {
        Self {
            interval: SECOND / i64::from(fps.max(1)),
            last: None,
        }
    }

    /// Whether a new frame at `position` should be encoded (and if so, remembers it).
    /// Frames arriving up to a quarter interval early still count, so a 60 Hz screen
    /// recorded at 30 fps keeps every other frame rather than drifting.
    pub fn take(&mut self, position: i64) -> bool {
        let due = self
            .last
            .is_none_or(|last| position > last && position - last >= self.interval * 3 / 4);
        if due {
            self.last = Some(position);
        }
        due
    }

    /// Whether the last frame should be encoded again at `position` (nothing new for
    /// [`MAX_GAP`]); remembers it when so.
    pub fn repeat(&mut self, position: i64) -> bool {
        let stale = self.last.is_some_and(|last| position - last >= MAX_GAP);
        if stale {
            self.last = Some(position);
        }
        stale
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: i64 = 10_000;

    #[test]
    fn keeps_every_other_frame_of_a_faster_screen() {
        let mut pacer = FramePacer::new(30);
        let kept: Vec<bool> = (0..6)
            .map(|i| pacer.take(i * 16 * MS + i * 6_667))
            .collect();
        assert_eq!(kept, [true, false, true, false, true, false]);
    }

    #[test]
    fn never_goes_backwards() {
        let mut pacer = FramePacer::new(60);
        assert!(pacer.take(100 * MS));
        assert!(!pacer.take(50 * MS));
        assert!(!pacer.take(100 * MS));
    }

    #[test]
    fn repeats_after_a_still_second() {
        let mut pacer = FramePacer::new(30);
        assert!(!pacer.repeat(5 * SECOND), "nothing to repeat yet");
        assert!(pacer.take(0));
        assert!(!pacer.repeat(SECOND - MS));
        assert!(pacer.repeat(SECOND));
        assert!(!pacer.repeat(SECOND + 500 * MS));
        assert!(pacer.take(SECOND + 600 * MS));
    }
}
