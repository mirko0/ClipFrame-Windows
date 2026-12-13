//! Mixing the recorded audio tracks: per-track volume, fades at the ends of the edited
//! video, and the waveform drawn on the timeline.

use super::project::{AudioMix, TrackMix};

/// Samples per second of every track.
pub const SAMPLE_RATE: u32 = 48_000;
/// Interleaved channels of every track.
pub const CHANNELS: usize = 2;

/// The gain of `track` at output time `t` of a video `duration` long.
#[allow(clippy::cast_precision_loss)] // millisecond times
pub fn gain(track: &TrackMix, mix: &AudioMix, t: u64, duration: u64) -> f32 {
    if track.muted {
        return 0.0;
    }
    let mut gain = track.volume.clamp(0.0, 2.0);
    if mix.fade_in_ms > 0 && t < mix.fade_in_ms {
        gain *= t as f32 / mix.fade_in_ms as f32;
    }
    let left = duration.saturating_sub(t);
    if mix.fade_out_ms > 0 && left < mix.fade_out_ms {
        gain *= left as f32 / mix.fade_out_ms as f32;
    }
    gain
}

/// Adds `source × gain` into `out` (as far as both reach).
pub fn add_scaled(out: &mut [f32], source: &[f32], gain: f32) {
    if gain == 0.0 {
        return;
    }
    for (o, s) in out.iter_mut().zip(source) {
        *o += s * gain;
    }
}

/// Stretches interleaved stereo `input` to exactly `frames` output frames (nearest
/// sample: a sped-up clip plays higher, as in most screen recorders' previews).
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)] // frame indices
pub fn stretch(input: &[f32], frames: usize, out: &mut Vec<f32>) {
    let available = input.len() / CHANNELS;
    out.clear();
    if available == 0 {
        out.resize(frames * CHANNELS, 0.0);
        return;
    }
    let step = available as f64 / frames.max(1) as f64;
    for i in 0..frames {
        let at = ((i as f64 * step) as usize).min(available - 1) * CHANNELS;
        out.extend_from_slice(&input[at..at + CHANNELS]);
    }
}

/// Converts mixed samples to 16-bit, clipping what is too loud.
pub fn to_i16(samples: &[f32], out: &mut Vec<i16>) {
    out.clear();
    #[allow(clippy::cast_possible_truncation)] // clamped into range first
    out.extend(
        samples
            .iter()
            .map(|s| (s.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16),
    );
}

/// Builds waveform peaks from a stream of interleaved stereo samples: one peak (0–1) per
/// `frames_per_peak` frames.
#[derive(Debug, Clone)]
pub struct Peaks {
    frames_per_peak: usize,
    frames: usize,
    current: f32,
    list: Vec<f32>,
}

impl Peaks {
    /// One peak per `ms_per_peak` milliseconds.
    pub fn new(ms_per_peak: u32) -> Self {
        Self {
            frames_per_peak: (SAMPLE_RATE * ms_per_peak.max(1) / 1000) as usize,
            frames: 0,
            current: 0.0,
            list: Vec::new(),
        }
    }

    /// Adds samples.
    pub fn push(&mut self, samples: &[f32]) {
        for frame in samples.as_chunks::<CHANNELS>().0 {
            let level = frame.iter().fold(0.0_f32, |m, s| m.max(s.abs()));
            self.current = self.current.max(level);
            self.frames += 1;
            if self.frames == self.frames_per_peak {
                self.list.push(self.current.min(1.0));
                self.frames = 0;
                self.current = 0.0;
            }
        }
    }

    /// Adds `ms` milliseconds of silence (a gap in the track).
    pub fn push_silence(&mut self, ms: u64) {
        let frames = usize::try_from(ms * u64::from(SAMPLE_RATE) / 1000).unwrap_or(0);
        let whole = (self.frames + frames) / self.frames_per_peak;
        for _ in 0..whole {
            self.list.push(self.current.min(1.0));
            self.current = 0.0;
        }
        self.frames = (self.frames + frames) % self.frames_per_peak;
    }

    /// The finished peaks.
    pub fn finish(mut self) -> Vec<f32> {
        if self.frames > 0 {
            self.list.push(self.current.min(1.0));
        }
        self.list
    }
}

/// The highest peak among `peaks` for the span `from..to` (indices), 0 when empty.
pub fn peak_between(peaks: &[f32], from: usize, to: usize) -> f32 {
    peaks
        .get(from.min(peaks.len())..to.min(peaks.len()))
        .map_or(0.0, |s| s.iter().fold(0.0, |m: f32, p| m.max(*p)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stretch_keeps_length_and_order() {
        let input = [1.0, 1.0, 2.0, 2.0, 3.0, 3.0, 4.0, 4.0];
        let mut out = Vec::new();
        stretch(&input, 2, &mut out);
        assert_eq!(out, [1.0, 1.0, 3.0, 3.0]);
        stretch(&input, 8, &mut out);
        assert_eq!(out.len(), 16);
        assert_eq!(&out[..4], &[1.0, 1.0, 1.0, 1.0]);
        assert_eq!(&out[14..], &[4.0, 4.0]);
        stretch(&[], 3, &mut out);
        assert_eq!(out, [0.0; 6]);
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    #[test]
    fn volume_mute_and_fades_combine() {
        let track = TrackMix {
            volume: 0.5,
            muted: false,
        };
        let mix = AudioMix {
            fade_in_ms: 1_000,
            fade_out_ms: 2_000,
            ..AudioMix::default()
        };
        assert!(near(gain(&track, &mix, 500, 10_000), 0.25));
        assert!(near(gain(&track, &mix, 5_000, 10_000), 0.5));
        assert!(near(gain(&track, &mix, 9_000, 10_000), 0.25));
        let muted = TrackMix {
            muted: true,
            ..track
        };
        assert!(near(gain(&muted, &mix, 5_000, 10_000), 0.0));
    }

    #[test]
    fn mixing_adds_and_clips() {
        let mut out = vec![0.5, 0.5];
        add_scaled(&mut out, &[1.0, -1.0], 1.0);
        let mut pcm = Vec::new();
        to_i16(&out, &mut pcm);
        assert_eq!(pcm, vec![i16::MAX, -16_383]);
    }

    #[test]
    fn peaks_follow_the_loudest_sample() {
        let mut peaks = Peaks::new(1); // 48 frames per peak
        let mut samples = vec![0.1_f32; 48 * 2];
        samples[10] = -0.8;
        peaks.push(&samples);
        peaks.push(&[0.2, 0.2]);
        peaks.push_silence(2);
        let list = peaks.finish();
        assert_eq!(list.len(), 4);
        assert!(near(list[0], 0.8));
        assert!(near(list[1], 0.2));
        assert!(near(peak_between(&list, 0, 99), 0.8));
        assert!(near(peak_between(&list, 5, 9), 0.0));
    }
}
