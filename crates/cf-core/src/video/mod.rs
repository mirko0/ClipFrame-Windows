//! The video editor's document and the maths behind it: the cut ([`clips`]), timed
//! annotations, zoom-and-pan, the recorded layers at a moment, output sizes, the audio mix
//! and GIF encoding. Pure, so it is unit-tested; drawing and decoding live in the app.

pub mod annotations;
pub mod audio;
pub mod clips;
pub mod gif;
pub mod history;
pub mod layout;
pub mod overlay;
pub mod project;
pub mod ruler;
pub mod settings;
pub mod zoom;

pub use annotations::TimedAnnotation;
pub use clips::{Clip, Sequence};
pub use history::History;
pub use layout::{CropRect, ExportPreset};
pub use project::{Anchor, AudioMix, FrameSettings, Overlays, Project, TrackMix, WebcamShape};
pub use zoom::{View, Zoom, ZoomTarget};

/// Output frame times (ms) for a video `duration_ms` long at `fps`.
pub fn frame_times(duration_ms: u64, fps: u32) -> impl Iterator<Item = u64> {
    let fps = u64::from(fps.max(1));
    let frames = (duration_ms * fps).div_ceil(1000);
    (0..frames).map(move |i| i * 1000 / fps)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_cover_the_duration() {
        let times: Vec<u64> = frame_times(100, 30).collect();
        assert_eq!(times, vec![0, 33, 66]);
        assert_eq!(frame_times(1_000, 10).count(), 10);
    }
}
