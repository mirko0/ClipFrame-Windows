//! Screen recording settings.

use serde::{Deserialize, Serialize};

use crate::hotkey::{Hotkey, Key, Modifiers};
use crate::record::keys::KeysMode;

const ALT_SHIFT: Modifiers = Modifiers {
    ctrl: false,
    alt: true,
    shift: true,
    win: false,
};

/// `Alt+Shift+R`: start a recording, or stop the running one.
pub const DEFAULT_RECORD_HOTKEY: Hotkey = Hotkey::const_new(ALT_SHIFT, Key::Letter('R'));
/// `Alt+Shift+P`: pause or resume (only registered while recording).
pub const DEFAULT_PAUSE_HOTKEY: Hotkey = Hotkey::const_new(ALT_SHIFT, Key::Letter('P'));
/// `Alt+Shift+D`: draw on screen or stop drawing (only registered while recording).
pub const DEFAULT_DRAW_HOTKEY: Hotkey = Hotkey::const_new(ALT_SHIFT, Key::Letter('D'));

/// Frames per second.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FrameRate {
    /// 30 fps: smaller files, enough for most screen content.
    Thirty,
    /// 60 fps: smooth scrolling and animations.
    #[default]
    Sixty,
}

impl FrameRate {
    /// Frames per second.
    pub const fn fps(self) -> u32 {
        match self {
            Self::Thirty => 30,
            Self::Sixty => 60,
        }
    }

    /// The other rate (the capture overlay switches between the two).
    #[must_use]
    pub const fn other(self) -> Self {
        match self {
            Self::Thirty => Self::Sixty,
            Self::Sixty => Self::Thirty,
        }
    }
}

/// Video quality (bitrate).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum VideoQuality {
    /// Sharp text at a moderate size.
    #[default]
    Standard,
    /// About twice the bitrate, for fast-moving content.
    High,
}

/// What happens when a recording stops.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AfterRecording {
    /// Open the video editor.
    #[default]
    OpenEditor,
    /// Save the MP4 and show a notification.
    Save,
}

/// Screen recording.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[allow(clippy::struct_excessive_bools)] // independent on/off settings
pub struct RecordingConfig {
    /// Frames per second.
    pub frame_rate: FrameRate,
    /// Bitrate level.
    pub quality: VideoQuality,
    /// Encode HEVC (smaller files; not every player supports it) instead of H.264.
    pub hevc: bool,
    /// Record what the computer plays.
    pub system_audio: bool,
    /// Record the microphone.
    pub microphone: bool,
    /// Microphone device id; `None` uses the Windows default.
    pub microphone_device: Option<String>,
    /// Count down 3-2-1 before recording starts.
    pub countdown: bool,
    /// Draw the mouse pointer into the video.
    pub show_cursor: bool,
    /// What happens after stopping.
    pub after_stop: AfterRecording,
    /// Start or stop recording.
    pub hotkey: Option<Hotkey>,
    /// Pause or resume while recording.
    pub pause_hotkey: Option<Hotkey>,
    /// Start or stop drawing on screen while recording.
    pub draw_hotkey: Option<Hotkey>,
    /// Layers recorded beside the video (clicks, keys, webcam, drawings).
    pub overlays: OverlayConfig,
}

/// What is recorded beside the screen, for the editor to draw on top of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OverlayConfig {
    /// Show mouse clicks as ripples.
    pub show_clicks: bool,
    /// Which key presses are logged and shown.
    pub keys: KeysMode,
    /// Record the webcam in a round bubble.
    pub webcam: bool,
    /// Camera id; `None` uses the first camera.
    pub camera: Option<String>,
    /// Seconds a drawing stays before it fades; 0 keeps drawings.
    pub drawing_fade_secs: u8,
}

impl Default for OverlayConfig {
    fn default() -> Self {
        Self {
            show_clicks: true,
            keys: KeysMode::Shortcuts,
            webcam: false,
            camera: None,
            drawing_fade_secs: 3,
        }
    }
}

impl OverlayConfig {
    /// How long drawings stay, in milliseconds (0: they stay).
    pub fn drawing_fade_ms(&self) -> u64 {
        u64::from(self.drawing_fade_secs) * 1000
    }
}

impl Default for RecordingConfig {
    fn default() -> Self {
        Self {
            frame_rate: FrameRate::default(),
            quality: VideoQuality::default(),
            hevc: false,
            system_audio: true,
            microphone: false,
            microphone_device: None,
            countdown: true,
            show_cursor: true,
            after_stop: AfterRecording::default(),
            hotkey: Some(DEFAULT_RECORD_HOTKEY),
            pause_hotkey: Some(DEFAULT_PAUSE_HOTKEY),
            draw_hotkey: Some(DEFAULT_DRAW_HOTKEY),
            overlays: OverlayConfig::default(),
        }
    }
}
