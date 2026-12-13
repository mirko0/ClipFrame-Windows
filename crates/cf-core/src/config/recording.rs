//! Screen recording settings.

use serde::{Deserialize, Serialize};

use crate::hotkey::{Hotkey, Key, Modifiers};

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

/// Frames per second.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FrameRate {
    /// 30 fps: smaller files, enough for most screen content.
    #[default]
    Thirty,
    /// 60 fps: smooth scrolling and animations.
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
        }
    }
}
