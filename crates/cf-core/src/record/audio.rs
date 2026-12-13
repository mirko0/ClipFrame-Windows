//! Keeping recorded audio in step with the recording clock, and mixing sources.
//!
//! Audio arrives in packets stamped with the time their first sample was captured. An
//! [`Aligner`] turns those into one continuous track: a gap before a packet (the system
//! played nothing, or a device hiccup) becomes silence, an overlap is trimmed, and small
//! jitter is ignored so the track never clicks. Positions are in 100 ns units of the
//! recording (paused time already left out).

/// Samples per second of every recorded track.
pub const SAMPLE_RATE: u32 = 48_000;
/// Interleaved channels (stereo).
pub const CHANNELS: usize = 2;
/// Differences below this many frames (20 ms) are jitter, not gaps.
const TOLERANCE: i64 = 960;

/// The frame (sample per channel) at `position`.
pub fn frame_at(position: i64) -> i64 {
    position.max(0) * i64::from(SAMPLE_RATE) / 10_000_000
}

/// The position of frame `frame`.
pub fn position_of(frame: u64) -> i64 {
    i64::try_from(u128::from(frame) * 10_000_000 / u128::from(SAMPLE_RATE)).unwrap_or(i64::MAX)
}

/// Where a packet goes in the track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placement {
    /// Silent frames to insert before the packet.
    pub pad: usize,
    /// Frames to drop from the packet's start.
    pub skip: usize,
}

/// One continuous track built from time-stamped packets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Aligner {
    written: u64,
}

impl Aligner {
    /// A track whose first frame is frame `start` of the recording.
    pub const fn starting_at(start: u64) -> Self {
        Self { written: start }
    }

    /// Frames placed so far (the next frame's index).
    pub const fn written(&self) -> u64 {
        self.written
    }

    /// Places a packet of `frames` frames captured at `position`.
    pub fn place(&mut self, position: i64, frames: usize) -> Placement {
        let expected = i64::try_from(self.written).unwrap_or(i64::MAX);
        let gap = frame_at(position) - expected;
        let count = i64::try_from(frames).unwrap_or(i64::MAX);
        let placement = if gap > TOLERANCE {
            Placement {
                pad: usize::try_from(gap).unwrap_or(0),
                skip: 0,
            }
        } else if gap < -TOLERANCE {
            Placement {
                pad: 0,
                skip: usize::try_from(-gap).unwrap_or(0).min(frames),
            }
        } else {
            Placement { pad: 0, skip: 0 }
        };
        let added = i64::try_from(placement.pad).unwrap_or(0) + count
            - i64::try_from(placement.skip).unwrap_or(0);
        self.written += u64::try_from(added).unwrap_or(0);
        placement
    }

    /// Silent frames needed so the track reaches `position` (when it lags by more than the
    /// tolerance, e.g. no sound is playing); counts them as written.
    pub fn fill_to(&mut self, position: i64) -> usize {
        let behind = frame_at(position) - i64::try_from(self.written).unwrap_or(i64::MAX);
        if behind <= TOLERANCE {
            return 0;
        }
        self.written += u64::try_from(behind).unwrap_or(0);
        usize::try_from(behind).unwrap_or(0)
    }
}

/// Adds `source` (interleaved float samples) into `mix`, which grows as needed.
pub fn add_into(mix: &mut [f32], source: &[f32]) {
    for (m, s) in mix.iter_mut().zip(source) {
        *m += *s;
    }
}

/// Float samples to 16-bit, clipping what exceeds full scale.
pub fn to_i16(samples: &[f32]) -> Vec<i16> {
    samples
        .iter()
        .map(|s| {
            #[allow(clippy::cast_possible_truncation)] // clamped to the i16 range first
            let v = (s.clamp(-1.0, 1.0) * 32_767.0).round() as i16;
            v
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: i64 = 10_000;

    #[test]
    fn continuous_packets_need_nothing() {
        let mut track = Aligner::starting_at(0);
        assert_eq!(track.place(0, 480), Placement { pad: 0, skip: 0 });
        assert_eq!(track.place(10 * MS, 480), Placement { pad: 0, skip: 0 });
        // A few ms of jitter is ignored.
        assert_eq!(track.place(23 * MS, 480), Placement { pad: 0, skip: 0 });
        assert_eq!(track.written(), 1440);
    }

    #[test]
    fn gaps_become_silence() {
        let mut track = Aligner::starting_at(0);
        track.place(0, 480);
        assert_eq!(
            track.place(1_000 * MS, 480),
            Placement {
                pad: 47_520,
                skip: 0
            }
        );
        assert_eq!(track.written(), 48_480);
    }

    #[test]
    fn overlaps_are_trimmed() {
        let mut track = Aligner::starting_at(4_800);
        assert_eq!(
            track.place(50 * MS, 4_800),
            Placement {
                pad: 0,
                skip: 2_400
            }
        );
        assert_eq!(track.written(), 7_200);
        assert_eq!(track.place(0, 100), Placement { pad: 0, skip: 100 });
        assert_eq!(track.written(), 7_200);
    }

    #[test]
    fn silent_stretches_are_filled() {
        let mut track = Aligner::starting_at(0);
        assert_eq!(track.fill_to(10 * MS), 0);
        assert_eq!(track.fill_to(500 * MS), 24_000);
        assert_eq!(track.written(), 24_000);
        assert_eq!(track.fill_to(500 * MS), 0);
    }

    #[test]
    fn positions_and_frames_convert() {
        assert_eq!(frame_at(10_000_000), 48_000);
        assert_eq!(position_of(48_000), 10_000_000);
        assert_eq!(frame_at(-5), 0);
    }

    #[test]
    fn mixing_adds_and_clips() {
        let mut mix = vec![0.5, -0.5, 0.25];
        add_into(&mut mix, &[0.75, -0.75]);
        assert_eq!(to_i16(&mix), vec![32_767, -32_767, 8_192]);
    }
}
