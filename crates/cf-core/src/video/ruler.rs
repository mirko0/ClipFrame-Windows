//! Mapping between time and position on the editor's timeline, the ruler's ticks and the
//! time labels.

/// A timeline strip `width` pixels wide from `left`, showing `duration` ms.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimeScale {
    /// Left edge.
    pub left: f32,
    /// Width.
    pub width: f32,
    /// Shown length (ms).
    pub duration: u64,
}

/// Tick spacings tried for the ruler (ms), finest first.
const SPACINGS: [u64; 10] = [
    100, 250, 500, 1_000, 2_000, 5_000, 10_000, 30_000, 60_000, 300_000,
];
/// Labelled ticks are at least this far apart (pixels).
const MIN_LABEL_GAP: f32 = 70.0;

impl TimeScale {
    /// Position of time `t`.
    #[allow(clippy::cast_precision_loss)] // millisecond times
    pub fn x_of(&self, t: u64) -> f32 {
        self.left + self.width * (t.min(self.duration) as f32 / self.duration.max(1) as f32)
    }

    /// Time at position `x` (clamped to the strip).
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )] // millisecond times
    pub fn t_of(&self, x: f32) -> u64 {
        let f = ((x - self.left) / self.width.max(1.0)).clamp(0.0, 1.0);
        (f64::from(f) * self.duration as f64).round() as u64
    }

    /// Milliseconds one pixel stands for.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    pub fn ms_per_px(&self) -> u64 {
        ((self.duration as f32 / self.width.max(1.0)).ceil() as u64).max(1)
    }

    /// Ruler ticks: `(time, labelled)`, labelled ones far enough apart to read.
    #[allow(clippy::cast_precision_loss)] // millisecond times
    pub fn ticks(&self, scale: f32) -> Vec<(u64, bool)> {
        let px_per_ms = self.width / self.duration.max(1) as f32;
        let label = SPACINGS
            .iter()
            .copied()
            .find(|s| *s as f32 * px_per_ms >= MIN_LABEL_GAP * scale)
            .unwrap_or(SPACINGS[SPACINGS.len() - 1]);
        let minor = label / 5;
        let step = if minor as f32 * px_per_ms >= 6.0 * scale && minor > 0 {
            minor
        } else {
            label
        };
        (0..=self.duration / step)
            .map(|i| i * step)
            .map(|t| (t, t % label == 0))
            .collect()
    }
}

/// `m:ss.d` (or `h:mm:ss` from an hour on).
pub fn time_label(ms: u64) -> String {
    let (s, tenths) = (ms / 1000, (ms % 1000) / 100);
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{}:{:02}.{tenths}", s / 60, s % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STRIP: TimeScale = TimeScale {
        left: 100.0,
        width: 1000.0,
        duration: 10_000,
    };

    #[test]
    fn positions_and_times_round_trip() {
        assert!((STRIP.x_of(5_000) - 600.0).abs() < 0.01);
        assert_eq!(STRIP.t_of(600.0), 5_000);
        assert_eq!(STRIP.t_of(0.0), 0);
        assert_eq!(STRIP.t_of(5_000.0), 10_000);
        assert_eq!(STRIP.ms_per_px(), 10);
    }

    #[test]
    fn labelled_ticks_are_readable() {
        let ticks = STRIP.ticks(1.0);
        let labelled: Vec<u64> = ticks.iter().filter(|(_, l)| *l).map(|(t, _)| *t).collect();
        assert_eq!(labelled.first(), Some(&0));
        assert_eq!(labelled[1], 1_000); // 100 px apart
        assert!(ticks.len() > labelled.len());
    }

    #[test]
    fn labels() {
        assert_eq!(time_label(65_430), "1:05.4");
        assert_eq!(time_label(3_725_000), "1:02:05");
    }
}
