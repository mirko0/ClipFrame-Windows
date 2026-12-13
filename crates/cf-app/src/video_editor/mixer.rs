//! The edited audio as a stream: the recorded tracks read clip by clip, sped up or slowed
//! down with their clip, scaled by the mix's volumes and fades and summed. Used by playback
//! and by export.

use std::path::Path;

use cf_core::video::audio::{self, CHANNELS, SAMPLE_RATE};
use cf_core::video::{AudioMix, Sequence, TrackMix};
use cf_render::video::AudioReader;

/// Output frames per chunk (100 ms).
pub const CHUNK_FRAMES: usize = SAMPLE_RATE as usize / 10;
const FRAMES_PER_MS: u64 = SAMPLE_RATE as u64 / 1000;

/// Which recorded track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Track {
    System,
    Mic,
}

impl Track {
    const fn mix(self, mix: &AudioMix) -> &TrackMix {
        match self {
            Self::System => &mix.system,
            Self::Mic => &mix.mic,
        }
    }
}

/// One recorded track and the source samples read ahead of the play position.
struct Source {
    track: Track,
    reader: AudioReader,
    /// Decoded interleaved samples, starting at source frame `start`.
    buf: Vec<f32>,
    start: u64,
    /// The reader is at the end of its file.
    ended: bool,
}

impl Source {
    fn seek(&mut self, frame: u64) {
        let ticks = i64::try_from(frame * 10_000_000 / u64::from(SAMPLE_RATE)).unwrap_or(0);
        if let Err(err) = self.reader.seek(ticks) {
            tracing::debug!("audio seek failed: {err}");
        }
        self.buf.clear();
        self.start = frame;
        self.ended = false;
        // The first chunk after a seek says where it really starts.
        let mut chunk = Vec::new();
        match self.reader.read(&mut chunk) {
            Ok(Some(time)) => {
                let at = u64::try_from(time).unwrap_or(0) * u64::from(SAMPLE_RATE) / 10_000_000;
                self.place(at, &chunk);
            }
            Ok(None) => self.ended = true,
            Err(err) => {
                tracing::warn!("audio read failed: {err}");
                self.ended = true;
            }
        }
    }

    /// Puts a chunk that starts at source frame `at` after what is buffered.
    fn place(&mut self, at: u64, chunk: &[f32]) {
        let end = self.start + (self.buf.len() / CHANNELS) as u64;
        if at > end {
            // A gap in the recording: silence.
            let gap = usize::try_from(at - end).unwrap_or(0) * CHANNELS;
            self.buf.resize(self.buf.len() + gap, 0.0);
        }
        let skip = usize::try_from(end.saturating_sub(at)).unwrap_or(usize::MAX) * CHANNELS;
        self.buf.extend_from_slice(chunk.get(skip..).unwrap_or(&[]));
    }

    /// Source frames `[from, from + frames)`, silence where there is nothing.
    fn take(&mut self, from: u64, frames: usize, out: &mut Vec<f32>) {
        let end = from + frames as u64;
        while !self.ended && self.start + (self.buf.len() / CHANNELS) as u64 <= end {
            let mut chunk = Vec::new();
            match self.reader.read(&mut chunk) {
                Ok(Some(time)) => {
                    let at = u64::try_from(time).unwrap_or(0) * u64::from(SAMPLE_RATE) / 10_000_000;
                    self.place(at, &chunk);
                }
                Ok(None) | Err(_) => self.ended = true,
            }
        }
        out.clear();
        out.resize(frames * CHANNELS, 0.0);
        let first = usize::try_from(from.saturating_sub(self.start)).unwrap_or(usize::MAX);
        let skip = usize::try_from(self.start.saturating_sub(from)).unwrap_or(0);
        for (i, slot) in out
            .as_chunks_mut::<CHANNELS>()
            .0
            .iter_mut()
            .enumerate()
            .skip(skip)
        {
            let at = (first + i - skip) * CHANNELS;
            if let Some(sample) = self.buf.get(at..at + CHANNELS) {
                slot.copy_from_slice(sample);
            }
        }
        // Drop what has been played.
        let used = usize::try_from(end.saturating_sub(self.start))
            .unwrap_or(usize::MAX)
            .min(self.buf.len() / CHANNELS);
        self.buf.drain(..used * CHANNELS);
        self.start += used as u64;
    }
}

/// The edited audio, read from an output time onwards.
pub struct Mixer {
    sources: Vec<Source>,
    sequence: Sequence,
    mix: AudioMix,
    /// Next clip to read and the source frame reached in it.
    clip: usize,
    frame: u64,
    /// Output frames produced since the start of the video.
    out_frames: u64,
    scratch: (Vec<f32>, Vec<f32>),
}

impl Mixer {
    /// Opens the project's recorded tracks; `None` when it has none.
    pub fn open(dir: &Path, sequence: Sequence, mix: AudioMix) -> Option<Self> {
        let sources: Vec<Source> = [(Track::System, "system.m4a"), (Track::Mic, "mic.m4a")]
            .into_iter()
            .filter_map(|(track, file)| {
                let path = dir.join(file);
                if !path.exists() {
                    return None;
                }
                let reader = AudioReader::open(&path)
                    .inspect_err(|err| tracing::warn!("cannot read {}: {err}", path.display()))
                    .ok()?;
                Some(Source {
                    track,
                    reader,
                    buf: Vec::new(),
                    start: 0,
                    ended: false,
                })
            })
            .collect();
        if sources.is_empty() {
            return None;
        }
        let mut mixer = Self {
            sources,
            sequence,
            mix,
            clip: 0,
            frame: 0,
            out_frames: 0,
            scratch: (Vec::new(), Vec::new()),
        };
        mixer.seek(0);
        Some(mixer)
    }

    /// Restarts at output time `out_ms`.
    pub fn seek(&mut self, out_ms: u64) {
        let (clip, source_ms) = self.sequence.locate(out_ms);
        self.clip = clip;
        self.frame = source_ms * FRAMES_PER_MS;
        self.out_frames = out_ms * FRAMES_PER_MS;
        for source in &mut self.sources {
            source.seek(self.frame);
        }
    }

    /// Appends the next chunk of mixed output (interleaved stereo) to `out`; `false` once
    /// the edited video has ended.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )] // frame counts
    pub fn next(&mut self, out: &mut Vec<f32>) -> bool {
        let Some(clip) = self.sequence.clips().get(self.clip).copied() else {
            return false;
        };
        let clip_end = clip.end * FRAMES_PER_MS;
        let speed = f64::from(clip.speed.max(0.01));
        let left_out = (clip_end.saturating_sub(self.frame) as f64 / speed).ceil() as usize;
        let frames = CHUNK_FRAMES.min(left_out.max(1));
        let need = ((frames as f64 * speed).round() as usize).max(1);
        let need = need.min(usize::try_from(clip_end.saturating_sub(self.frame)).unwrap_or(need));
        let duration = self.sequence.duration();
        let t = self.out_frames / FRAMES_PER_MS;
        let start = out.len();
        out.resize(start + frames * CHANNELS, 0.0);
        let (read, stretched) = &mut self.scratch;
        for source in &mut self.sources {
            source.take(self.frame, need, read);
            audio::stretch(read, frames, stretched);
            let gain = audio::gain(source.track.mix(&self.mix), &self.mix, t, duration);
            audio::add_scaled(&mut out[start..], stretched, gain);
        }
        self.frame += need as u64;
        self.out_frames += frames as u64;
        if self.frame >= clip_end {
            self.next_clip();
        }
        true
    }

    /// Moves on to the next clip, seeking when it doesn't follow on in the source.
    fn next_clip(&mut self) {
        self.clip += 1;
        let Some(next) = self.sequence.clips().get(self.clip) else {
            return;
        };
        let at = next.start * FRAMES_PER_MS;
        if at != self.frame {
            for source in &mut self.sources {
                source.seek(at);
            }
        }
        self.frame = at;
    }

    /// Output time reached, in ms.
    pub fn position_ms(&self) -> u64 {
        self.out_frames / FRAMES_PER_MS
    }
}
