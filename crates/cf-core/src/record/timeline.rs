//! `timeline.json`: everything about a recording besides its video and audio files —
//! pointer movement, clicks, keys, drawings, the webcam bubble and pauses. The editor reads
//! it to draw those layers (so they stay editable) and to suggest zooms.
//!
//! Times are milliseconds of the recording (paused time left out); positions are pixels of
//! the screen video.

use serde::{Deserialize, Serialize};

use super::keys::KeysMode;

/// File name inside the project folder.
pub const FILE_NAME: &str = "timeline.json";
/// Current format version.
pub const VERSION: u32 = 1;

/// The recording's log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Timeline {
    /// Format version ([`VERSION`]).
    pub version: u32,
    /// ClipFrame version that recorded it.
    pub app_version: String,
    /// Screen video size.
    pub width: u32,
    /// Screen video height.
    pub height: u32,
    /// Frame rate the video was recorded at.
    pub fps: u32,
    /// Length of the recording.
    pub duration_ms: u64,
    /// Where pauses joined the recording.
    pub pauses_ms: Vec<u64>,
    /// Which audio tracks exist.
    pub system_audio: bool,
    /// `mic.m4a` exists.
    pub microphone: bool,
    /// What the user chose to show (the editor's starting point).
    pub show_clicks: bool,
    /// Which keys were logged.
    pub keys: KeysMode,
    /// How long drawings stay before fading; 0 keeps them.
    pub stroke_fade_ms: u64,
    /// Pointer positions, in time order.
    pub cursor: Vec<CursorSample>,
    /// Mouse clicks.
    pub clicks: Vec<Click>,
    /// Keys for the overlay.
    pub keys_pressed: Vec<KeyPress>,
    /// Drawings.
    pub strokes: Vec<Stroke>,
    /// The webcam bubble, when the webcam was on.
    pub webcam: Option<Webcam>,
}

impl Default for Timeline {
    fn default() -> Self {
        Self {
            version: VERSION,
            app_version: String::new(),
            width: 0,
            height: 0,
            fps: 30,
            duration_ms: 0,
            pauses_ms: Vec::new(),
            system_audio: false,
            microphone: false,
            show_clicks: true,
            keys: KeysMode::default(),
            stroke_fade_ms: 3_000,
            cursor: Vec::new(),
            clicks: Vec::new(),
            keys_pressed: Vec::new(),
            strokes: Vec::new(),
            webcam: None,
        }
    }
}

/// Where the pointer was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CursorSample {
    /// Time (ms).
    pub t: u64,
    /// Horizontal position.
    pub x: i32,
    /// Vertical position.
    pub y: i32,
}

/// A mouse button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MouseButton {
    /// Left button.
    Left,
    /// Right button.
    Right,
    /// Middle button.
    Middle,
}

/// A button going down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Click {
    /// Time (ms).
    pub t: u64,
    /// Horizontal position.
    pub x: i32,
    /// Vertical position.
    pub y: i32,
    /// Which button.
    pub button: MouseButton,
}

/// A key press, spelled for the overlay.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyPress {
    /// Time (ms).
    pub t: u64,
    /// Text shown.
    pub label: String,
}

/// A point of a stroke.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StrokePoint {
    /// Time (ms).
    pub t: u64,
    /// Horizontal position.
    pub x: f32,
    /// Vertical position.
    pub y: f32,
}

/// A pen line drawn while recording.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stroke {
    /// `0xRRGGBB`.
    pub color: u32,
    /// Line width in video pixels.
    pub width: f32,
    /// The line, in drawing order.
    pub points: Vec<StrokePoint>,
}

impl Stroke {
    /// When the stroke was finished.
    pub fn end(&self) -> u64 {
        self.points.last().map_or(0, |p| p.t)
    }

    /// How visible the stroke is at `t` (0 before it starts and after it faded).
    pub fn opacity_at(&self, t: u64, fade_after: u64) -> f32 {
        let Some(first) = self.points.first() else {
            return 0.0;
        };
        if t < first.t {
            return 0.0;
        }
        if fade_after == 0 {
            return 1.0;
        }
        let since = t.saturating_sub(self.end());
        if since <= fade_after {
            1.0
        } else {
            #[allow(clippy::cast_precision_loss)] // at most FADE
            let left = FADE.saturating_sub(since - fade_after) as f32 / FADE as f32;
            left
        }
    }
}

/// How long a stroke takes to fade out.
const FADE: u64 = 400;

/// The webcam bubble.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Webcam {
    /// File in the project folder.
    pub file: String,
    /// Bubble diameter in screen-video pixels.
    pub size: u32,
    /// Where the bubble's top-left was, from the given time on.
    pub positions: Vec<CursorSample>,
    /// When the bubble was hidden and shown again (`[from, to]`).
    pub hidden: Vec<[u64; 2]>,
}

impl Timeline {
    /// The pointer position at `t` (the latest sample before it).
    pub fn cursor_at(&self, t: u64) -> Option<(i32, i32)> {
        let index = self.cursor.partition_point(|s| s.t <= t);
        index
            .checked_sub(1)
            .map(|i| (self.cursor[i].x, self.cursor[i].y))
    }

    /// Serializes for `timeline.json`.
    ///
    /// # Errors
    /// Never in practice (all fields serialize).
    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string(self)
    }

    /// Reads a `timeline.json`; unknown fields are ignored, missing ones get defaults.
    ///
    /// # Errors
    /// When the text isn't a timeline.
    pub fn from_json(text: &str) -> serde_json::Result<Self> {
        serde_json::from_str(text)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn round_trips_and_tolerates_missing_fields() {
        let mut timeline = Timeline {
            width: 1280,
            height: 720,
            ..Timeline::default()
        };
        timeline.clicks.push(Click {
            t: 5,
            x: 1,
            y: 2,
            button: MouseButton::Left,
        });
        timeline.keys_pressed.push(KeyPress {
            t: 9,
            label: "Ctrl+S".into(),
        });
        let text = timeline.to_json().unwrap();
        assert_eq!(Timeline::from_json(&text).unwrap(), timeline);
        let old = Timeline::from_json(r#"{"width": 10, "future": 1}"#).unwrap();
        assert_eq!((old.width, old.version, old.fps), (10, VERSION, 30));
    }

    #[test]
    fn cursor_is_looked_up_by_time() {
        let timeline = Timeline {
            cursor: vec![
                CursorSample { t: 10, x: 1, y: 1 },
                CursorSample { t: 20, x: 2, y: 2 },
            ],
            ..Timeline::default()
        };
        assert_eq!(timeline.cursor_at(5), None);
        assert_eq!(timeline.cursor_at(10), Some((1, 1)));
        assert_eq!(timeline.cursor_at(19), Some((1, 1)));
        assert_eq!(timeline.cursor_at(500), Some((2, 2)));
    }

    #[test]
    fn strokes_fade_after_the_delay() {
        let stroke = Stroke {
            color: 0x00FF_0000,
            width: 4.0,
            points: vec![
                StrokePoint {
                    t: 100,
                    x: 0.0,
                    y: 0.0,
                },
                StrokePoint {
                    t: 300,
                    x: 5.0,
                    y: 5.0,
                },
            ],
        };
        let near = |t, fade, expected: f32| (stroke.opacity_at(t, fade) - expected).abs() < 1e-6;
        assert!(near(50, 1_000, 0.0));
        assert!(near(200, 1_000, 1.0));
        assert!(near(1_300, 1_000, 1.0));
        assert!(near(1_500, 1_000, 0.5));
        assert!(near(2_000, 1_000, 0.0));
        assert!(near(99_000, 0, 1.0));
    }
}
