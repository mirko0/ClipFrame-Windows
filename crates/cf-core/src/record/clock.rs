//! The recording clock: maps capture timestamps to positions in the recording, leaving out
//! the time spent paused, so the file plays without gaps.

/// Times are in 100 ns units of one monotonic clock (`QueryPerformanceCounter` on Windows).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordClock {
    start: i64,
    /// Total paused time before the current pause.
    paused_total: i64,
    /// When the current pause began.
    paused_at: Option<i64>,
    /// Every finished pause, as (position in the recording, length).
    pauses: Vec<(i64, i64)>,
}

impl RecordClock {
    /// A clock whose position 0 is at `start`.
    pub const fn new(start: i64) -> Self {
        Self {
            start,
            paused_total: 0,
            paused_at: None,
            pauses: Vec::new(),
        }
    }

    /// Where `time` falls in the recording; `None` before the start or while paused at
    /// `time` (samples then are dropped).
    pub fn position(&self, time: i64) -> Option<i64> {
        if self.paused_at.is_some_and(|at| time >= at) {
            return None;
        }
        // A sample stamped inside an earlier pause is dropped too.
        let mut elapsed = time - self.start;
        let mut offset = 0;
        for &(position, length) in &self.pauses {
            let began = self.start + position + offset;
            if time < began {
                break;
            }
            if time < began + length {
                return None;
            }
            offset += length;
        }
        elapsed -= offset;
        (elapsed >= 0).then_some(elapsed)
    }

    /// The recording's length at `now`.
    pub fn elapsed(&self, now: i64) -> i64 {
        let end = self.paused_at.unwrap_or(now);
        (end - self.start - self.paused_total).max(0)
    }

    /// Whether the clock is paused.
    pub const fn is_paused(&self) -> bool {
        self.paused_at.is_some()
    }

    /// Pauses at `now` (no effect when already paused).
    pub fn pause(&mut self, now: i64) {
        if self.paused_at.is_none() {
            self.paused_at = Some(now.max(self.start));
        }
    }

    /// Resumes at `now` (no effect when running).
    pub fn resume(&mut self, now: i64) {
        if let Some(at) = self.paused_at.take() {
            let length = (now - at).max(0);
            let position = at - self.start - self.paused_total;
            self.pauses.push((position, length));
            self.paused_total += length;
        }
    }

    /// Where the recording was paused, as positions in the recording.
    pub fn pause_positions(&self) -> Vec<i64> {
        self.pauses.iter().map(|&(position, _)| position).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_from_the_start() {
        let clock = RecordClock::new(1_000);
        assert_eq!(clock.position(999), None);
        assert_eq!(clock.position(1_000), Some(0));
        assert_eq!(clock.position(1_500), Some(500));
        assert_eq!(clock.elapsed(1_500), 500);
    }

    #[test]
    fn pauses_are_left_out() {
        let mut clock = RecordClock::new(0);
        clock.pause(100);
        assert!(clock.is_paused());
        assert_eq!(clock.position(150), None);
        assert_eq!(clock.elapsed(500), 100);
        clock.resume(300);
        assert_eq!(clock.position(300), Some(100));
        assert_eq!(clock.position(400), Some(200));
        // Late samples stamped inside the pause are dropped; earlier ones keep their place.
        assert_eq!(clock.position(200), None);
        assert_eq!(clock.position(50), Some(50));
        assert_eq!(clock.elapsed(400), 200);
        assert_eq!(clock.pause_positions(), vec![100]);
    }

    #[test]
    fn several_pauses_add_up() {
        let mut clock = RecordClock::new(0);
        clock.pause(10);
        clock.resume(20);
        clock.pause(30);
        clock.resume(50);
        assert_eq!(clock.position(60), Some(30));
        assert_eq!(clock.position(25), Some(15));
        assert_eq!(clock.position(40), None);
        assert_eq!(clock.pause_positions(), vec![10, 20]);
    }

    #[test]
    fn double_pause_and_resume_are_harmless() {
        let mut clock = RecordClock::new(0);
        clock.resume(5);
        clock.pause(10);
        clock.pause(20);
        clock.resume(30);
        clock.resume(40);
        assert_eq!(clock.position(40), Some(20));
    }
}
