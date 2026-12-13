//! `project.json`: the video editor's document. The recorded files are never changed; the
//! project says how to cut, restyle and compose them.

use serde::{Deserialize, Serialize};

use super::annotations::TimedAnnotation;
use super::clips::Sequence;
use super::layout::{CropRect, ExportPreset};
use super::zoom::Zoom;
use crate::record::timeline::Timeline;

/// File name inside the project folder.
pub const FILE_NAME: &str = "project.json";
/// Current format version.
pub const VERSION: u32 = 1;

/// The edit of one recording.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Project {
    /// Format version ([`VERSION`]).
    pub version: u32,
    /// The cut.
    pub sequence: Sequence,
    /// Annotations with their time ranges.
    pub annotations: Vec<TimedAnnotation>,
    /// Zoom-and-pan segments.
    pub zooms: Vec<Zoom>,
    /// Crop, padding and background.
    pub frame: FrameSettings,
    /// Clicks, keys, webcam and drawings.
    pub overlays: Overlays,
    /// Track volumes and fades.
    pub audio: AudioMix,
    /// Export choices.
    pub export: ExportSettings,
}

impl Default for Project {
    fn default() -> Self {
        Self {
            version: VERSION,
            sequence: Sequence::default(),
            annotations: Vec::new(),
            zooms: Vec::new(),
            frame: FrameSettings::default(),
            overlays: Overlays::default(),
            audio: AudioMix::default(),
            export: ExportSettings::default(),
        }
    }
}

/// Crop and canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FrameSettings {
    /// Part of the video kept; `None` keeps all of it.
    pub crop: Option<CropRect>,
    /// Space around the video, in video pixels on each side.
    pub padding: u32,
    /// Colour of that space, `0xRRGGBB`.
    pub background: u32,
    /// Rounding of the video's corners when padded, in video pixels.
    pub radius: u32,
}

impl Default for FrameSettings {
    fn default() -> Self {
        Self {
            crop: None,
            padding: 0,
            background: 0x0020_2A3A,
            radius: 12,
        }
    }
}

/// Where the keys overlay sits.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Anchor {
    /// Bottom centre.
    #[default]
    Bottom,
    /// Bottom left.
    BottomLeft,
    /// Bottom right.
    BottomRight,
    /// Top centre.
    Top,
}

impl Anchor {
    /// Every anchor, in the order the editor cycles them.
    pub const ALL: [Self; 4] = [Self::Bottom, Self::BottomLeft, Self::BottomRight, Self::Top];
}

/// Shape of the webcam bubble.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WebcamShape {
    /// Round.
    #[default]
    Circle,
    /// Rounded rectangle (16:9-ish).
    Rounded,
}

/// The layers drawn over the screen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[allow(clippy::struct_excessive_bools)] // independent layer switches
pub struct Overlays {
    /// Click ripples.
    pub clicks: bool,
    /// Ripple colour, `0xRRGGBB`.
    pub click_color: u32,
    /// The keys overlay.
    pub keys: bool,
    /// Where the keys show.
    pub keys_anchor: Anchor,
    /// Key text size in video pixels.
    pub keys_size: u32,
    /// The webcam bubble.
    pub webcam: bool,
    /// Its shape.
    pub webcam_shape: WebcamShape,
    /// Its size (diameter) in video pixels; 0 uses the recorded size.
    pub webcam_size: u32,
    /// Where it sits (top-left, video pixels); `None` follows where it was while recording.
    pub webcam_at: Option<(i32, i32)>,
    /// Draw a white ring around it.
    pub webcam_border: bool,
    /// Drawings made while recording.
    pub strokes: bool,
    /// How long drawings stay before fading (0 keeps them).
    pub stroke_fade_ms: u64,
}

impl Default for Overlays {
    fn default() -> Self {
        Self {
            clicks: true,
            click_color: 0x004F_A3FF,
            keys: true,
            keys_anchor: Anchor::Bottom,
            keys_size: 28,
            webcam: true,
            webcam_shape: WebcamShape::Circle,
            webcam_size: 0,
            webcam_at: None,
            webcam_border: true,
            strokes: true,
            stroke_fade_ms: 3_000,
        }
    }
}

/// Volume of one audio track.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrackMix {
    /// 0–2 (1 = as recorded).
    pub volume: f32,
    /// Silenced.
    pub muted: bool,
}

impl Default for TrackMix {
    fn default() -> Self {
        Self {
            volume: 1.0,
            muted: false,
        }
    }
}

/// How the audio tracks are mixed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioMix {
    /// System sound.
    pub system: TrackMix,
    /// Microphone.
    pub mic: TrackMix,
    /// Fade in at the start of the video.
    pub fade_in_ms: u64,
    /// Fade out at the end.
    pub fade_out_ms: u64,
}

/// GIF frame rates offered.
pub const GIF_RATES: [u32; 3] = [10, 15, 20];

/// Export choices, remembered with the project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportSettings {
    /// MP4 size.
    pub preset: ExportPreset,
    /// GIF frames per second.
    pub gif_fps: u32,
    /// GIF width in pixels.
    pub gif_width: u32,
}

impl Default for ExportSettings {
    fn default() -> Self {
        Self {
            preset: ExportPreset::Original,
            gif_fps: 15,
            gif_width: 800,
        }
    }
}

impl Project {
    /// A fresh project for a recording: the whole of it, with the layers it recorded.
    pub fn new(timeline: &Timeline) -> Self {
        Self {
            sequence: Sequence::whole(timeline.duration_ms),
            overlays: Overlays {
                clicks: timeline.show_clicks,
                keys: !timeline.keys_pressed.is_empty(),
                webcam: timeline.webcam.is_some(),
                stroke_fade_ms: timeline.stroke_fade_ms,
                ..Overlays::default()
            },
            ..Self::default()
        }
    }

    /// Whether saving the recording means drawing anything over the screen video (else
    /// `screen.mp4` can be used as it is).
    pub fn needs_compositing(&self, timeline: &Timeline) -> bool {
        let o = &self.overlays;
        (o.clicks && !timeline.clicks.is_empty())
            || (o.keys && !timeline.keys_pressed.is_empty())
            || (o.webcam && timeline.webcam.is_some())
            || (o.strokes && !timeline.strokes.is_empty())
            || !self.annotations.is_empty()
            || !self.zooms.is_empty()
            || self.frame.crop.is_some()
            || self.frame.padding > 0
            || !self.sequence.is_whole(timeline.duration_ms)
    }

    /// Serializes for `project.json`.
    ///
    /// # Errors
    /// Never in practice.
    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(self)
    }

    /// Reads a `project.json` (missing fields get defaults).
    ///
    /// # Errors
    /// When the text isn't a project.
    pub fn from_json(text: &str) -> serde_json::Result<Self> {
        serde_json::from_str(text)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::record::timeline::{Click, MouseButton};

    fn timeline() -> Timeline {
        Timeline {
            width: 1280,
            height: 720,
            duration_ms: 9_000,
            ..Timeline::default()
        }
    }

    #[test]
    fn round_trips() {
        let mut project = Project::new(&timeline());
        project.sequence.split(3_000);
        project.frame.padding = 40;
        let text = project.to_json().unwrap();
        assert_eq!(Project::from_json(&text).unwrap(), project);
        assert_eq!(Project::from_json("{}").unwrap().version, VERSION);
    }

    #[test]
    fn a_plain_recording_needs_no_compositing() {
        let mut tl = timeline();
        let project = Project::new(&tl);
        assert!(!project.needs_compositing(&tl));
        tl.clicks.push(Click {
            t: 10,
            x: 1,
            y: 1,
            button: MouseButton::Left,
        });
        assert!(Project::new(&tl).needs_compositing(&tl));
        tl.show_clicks = false;
        assert!(!Project::new(&tl).needs_compositing(&tl));
    }

    #[test]
    fn cuts_and_frames_need_compositing() {
        let tl = timeline();
        let mut project = Project::new(&tl);
        project.sequence.trim_end(5_000);
        assert!(project.needs_compositing(&tl));
        let mut project = Project::new(&tl);
        project.frame.padding = 10;
        assert!(project.needs_compositing(&tl));
    }
}
