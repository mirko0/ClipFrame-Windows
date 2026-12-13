//! The timeline's waveform: peaks of the recorded sound (both tracks together), computed
//! once on a worker when the editor opens.

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use cf_core::video::audio::Peaks;
use cf_render::video::AudioReader;

use crate::capture::Waker;

/// Milliseconds of source time per peak.
pub const MS_PER_PEAK: u32 = 25;

/// Peaks of the source sound, filled in by a worker (empty until it is done).
#[derive(Clone, Default)]
pub struct Waveform(Arc<Mutex<Vec<f32>>>);

impl Waveform {
    /// Starts reading the tracks in `dir`; `notify` runs when the peaks are ready.
    pub fn start(dir: &Path, notify: Waker) -> Self {
        let waveform = Self::default();
        let tracks: Vec<_> = ["system.m4a", "mic.m4a"]
            .iter()
            .map(|f| dir.join(f))
            .filter(|p| p.exists())
            .collect();
        if tracks.is_empty() {
            return waveform;
        }
        let out = waveform.clone();
        let spawned = std::thread::Builder::new()
            .name("video-waveform".into())
            .spawn(move || {
                let peaks = tracks
                    .iter()
                    .map(|p| peaks_of(p))
                    .reduce(|a, b| combine(&a, &b))
                    .unwrap_or_default();
                *out.0.lock().unwrap_or_else(PoisonError::into_inner) = peaks;
                notify();
            });
        if let Err(err) = spawned {
            tracing::warn!("no waveform: {err}");
        }
        waveform
    }

    /// The peaks (0–1), one per [`MS_PER_PEAK`] of source time.
    pub fn peaks(&self) -> std::sync::MutexGuard<'_, Vec<f32>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn peaks_of(path: &Path) -> Vec<f32> {
    let mut peaks = Peaks::new(MS_PER_PEAK);
    let Ok(mut reader) = AudioReader::open(path) else {
        return Vec::new();
    };
    let mut chunk = Vec::new();
    while let Ok(Some(_)) = reader.read(&mut chunk) {
        peaks.push(&chunk);
        chunk.clear();
    }
    peaks.finish()
}

fn combine(a: &[f32], b: &[f32]) -> Vec<f32> {
    let len = a.len().max(b.len());
    (0..len)
        .map(|i| {
            let x = a.get(i).copied().unwrap_or(0.0);
            let y = b.get(i).copied().unwrap_or(0.0);
            x.max(y)
        })
        .collect()
}
