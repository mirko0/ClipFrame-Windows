//! User configuration, stored as JSON.
//!
//! Every section uses `#[serde(default)]`, so a config file written by an older version (or
//! edited by hand with fields missing) still loads, with missing values taken from defaults.

mod recording;
mod store;

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub use recording::{
    AfterRecording, DEFAULT_DRAW_HOTKEY, DEFAULT_PAUSE_HOTKEY, DEFAULT_RECORD_HOTKEY, FrameRate,
    OverlayConfig, RecordingConfig, VideoQuality,
};
pub use store::{ConfigError, LoadOutcome, load_or_create, save};

use crate::capture_mode::CaptureMode;
use crate::hotkey::{DEFAULT_CAPTURE_HOTKEY, Hotkey};
use crate::naming::{DEFAULT_TEMPLATE, Naming};

/// Schema version written by this build.
pub const CURRENT_VERSION: u32 = 1;

/// The complete user configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Schema version, for future migrations.
    pub version: u32,
    /// Global hotkeys.
    pub hotkeys: HotkeyConfig,
    /// Capture behaviour.
    pub capture: CaptureConfig,
    /// Where and how captures are saved.
    pub output: OutputConfig,
    /// Clipboard behaviour.
    pub clipboard: ClipboardConfig,
    /// Resource-usage trade-offs.
    pub performance: PerformanceConfig,
    /// The annotation editor.
    pub editor: EditorConfig,
    /// Notifications after a capture.
    pub notifications: NotificationsConfig,
    /// Recent captures kept for reopening.
    pub history: HistoryConfig,
    /// Automatic updates (installed copies only).
    pub updates: UpdatesConfig,
    /// How the editor, capture bar and settings look.
    pub appearance: AppearanceConfig,
    /// Screen recording.
    pub recording: RecordingConfig,
}

/// How ClipFrame's windows look.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceConfig {
    /// The visual style of the editor, capture bar and settings.
    pub look: Look,
}

/// A visual style. Both share every tool, shortcut and icon; only layout and colours differ.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Look {
    /// Light and friendly: the capture on a soft canvas, tools in a labelled dock below it.
    #[default]
    Islands,
    /// Dark and compact: tools in a rail on the left, options in a strip on top.
    Studio,
}

impl Look {
    /// Both looks, in the order Settings lists them.
    pub const ALL: [Self; 2] = [Self::Islands, Self::Studio];

    /// The name Settings shows.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Islands => "Floating Islands",
            Self::Studio => "Studio Dock",
        }
    }
}

/// Automatic updates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdatesConfig {
    /// Check for a newer version when ClipFrame starts.
    pub check: bool,
    /// The GitHub repository releases come from; no checks while it's unset.
    pub repo: Option<String>,
}

/// Where official releases are published.
pub const RELEASES_REPO: &str = "https://github.com/mirko0/ClipFrame-Windows";

impl Default for UpdatesConfig {
    fn default() -> Self {
        Self {
            check: true,
            repo: Some(RELEASES_REPO.to_owned()),
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: CURRENT_VERSION,
            hotkeys: HotkeyConfig::default(),
            capture: CaptureConfig::default(),
            output: OutputConfig::default(),
            clipboard: ClipboardConfig::default(),
            performance: PerformanceConfig::default(),
            editor: EditorConfig::default(),
            notifications: NotificationsConfig::default(),
            history: HistoryConfig::default(),
            updates: UpdatesConfig::default(),
            appearance: AppearanceConfig::default(),
            recording: RecordingConfig::default(),
        }
    }
}

/// Notifications after a capture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationsConfig {
    /// Show a toast when a capture is saved or copied and the editor doesn't open.
    pub toast: bool,
}

impl Default for NotificationsConfig {
    fn default() -> Self {
        Self { toast: true }
    }
}

/// Recent captures, kept on disk (never in memory) for the tray's "Recent" menu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HistoryConfig {
    /// How many recent captures to keep; 0 turns history off.
    pub keep: u16,
}

impl Default for HistoryConfig {
    fn default() -> Self {
        Self { keep: 20 }
    }
}

/// Global hotkeys.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HotkeyConfig {
    /// Opens the capture overlay.
    pub capture: Hotkey,
    /// Captures the previously selected region again; disabled when `None`.
    pub repeat_last: Option<Hotkey>,
    /// Win+Shift+S opens ClipFrame instead of the Windows Snipping Tool.
    pub replace_snipping_tool: bool,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            capture: DEFAULT_CAPTURE_HOTKEY,
            repeat_last: None,
            replace_snipping_tool: false,
        }
    }
}

/// Longest allowed capture delay.
pub const MAX_DELAY_SECS: u8 = 30;

/// Capture behaviour.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CaptureConfig {
    /// Mode the overlay starts in when opened with the capture hotkey.
    pub default_mode: CaptureMode,
    /// Draw the mouse cursor into the capture.
    pub include_cursor: bool,
    /// Keep the selection adjustable after the mouse is released; capture with Enter or a
    /// double-click. When off, releasing the mouse captures immediately.
    pub confirm_with_enter: bool,
    /// Seconds to wait between the hotkey and freezing the screen (0–30).
    pub delay_secs: u8,
    /// Show the magnifier (zoomed pixels, position and colour) while selecting.
    pub show_magnifier: bool,
}

impl Default for CaptureConfig {
    fn default() -> Self {
        Self {
            default_mode: CaptureMode::default(),
            include_cursor: false,
            confirm_with_enter: false,
            delay_secs: 0,
            show_magnifier: true,
        }
    }
}

impl CaptureConfig {
    /// The delay, clamped to [`MAX_DELAY_SECS`].
    pub fn delay(&self) -> std::time::Duration {
        std::time::Duration::from_secs(u64::from(self.delay_secs.min(MAX_DELAY_SECS)))
    }
}

/// Where captures are saved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OutputConfig {
    /// Save every capture to disk automatically.
    pub auto_save: bool,
    /// Folder for saved captures; `None` uses the platform default (`Pictures\ClipFrame`).
    pub save_dir: Option<PathBuf>,
    /// File name template: `{date}` `{time}` `{year}` `{month}` `{day}` `{hour}` `{minute}`
    /// `{second}` `{app}` `{title}` `{n}` (see [`crate::naming`]).
    pub file_name: String,
    /// Save into a `YYYY-MM` subfolder per month.
    pub date_folders: bool,
    /// Delete saved captures older than this many days; 0 keeps them forever.
    pub delete_after_days: u16,
}

impl Default for OutputConfig {
    fn default() -> Self {
        Self {
            auto_save: true,
            save_dir: None,
            file_name: DEFAULT_TEMPLATE.to_owned(),
            date_folders: false,
            delete_after_days: 0,
        }
    }
}

/// How long the GPU device stays initialised after the last capture window closes.
///
/// Keeping it costs some memory but makes the next capture appear faster.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum KeepGpuReady {
    /// Release it immediately (lowest memory).
    Never,
    /// Release it after five idle minutes.
    #[default]
    FiveMinutes,
    /// Never release it (fastest capture).
    Always,
}

impl KeepGpuReady {
    /// Idle time before release; `None` means never release.
    pub const fn idle_timeout(self) -> Option<std::time::Duration> {
        match self {
            Self::Never => Some(std::time::Duration::ZERO),
            Self::FiveMinutes => Some(std::time::Duration::from_secs(300)),
            Self::Always => None,
        }
    }
}

/// Resource-usage trade-offs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PerformanceConfig {
    /// See [`KeepGpuReady`].
    pub keep_gpu_ready: KeepGpuReady,
}

impl OutputConfig {
    /// The folder captures are saved to, falling back to `default_dir`.
    pub fn captures_dir(&self, default_dir: &Path) -> PathBuf {
        self.save_dir
            .clone()
            .unwrap_or_else(|| default_dir.to_path_buf())
    }

    /// How saved files are named.
    pub fn naming(&self) -> Naming {
        Naming {
            template: self.file_name.clone(),
            date_folders: self.date_folders,
        }
    }
}

/// The annotation editor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorConfig {
    /// Open the editor after every interactive capture (the capture is still saved and
    /// copied immediately).
    pub open_after_capture: bool,
    /// How dark the spotlight layer makes everything outside its holes, in percent
    /// (clamped to 10–90).
    pub spotlight_dim: u8,
    /// Style presets the user saved (built-in ones are not stored).
    pub presets: Vec<crate::annotate::presets::Preset>,
    /// Colours used lately in the editor, newest first.
    pub recent_colors: Vec<crate::annotate::Rgba>,
}

impl Default for EditorConfig {
    fn default() -> Self {
        Self {
            open_after_capture: true,
            spotlight_dim: 55,
            presets: Vec::new(),
            recent_colors: Vec::new(),
        }
    }
}

impl EditorConfig {
    /// The spotlight dim as an opacity in `0.1..=0.9`.
    pub fn spotlight_opacity(&self) -> f32 {
        f32::from(self.spotlight_dim.clamp(10, 90)) / 100.0
    }
}

/// Clipboard behaviour.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[allow(clippy::struct_field_names)]
pub struct ClipboardConfig {
    /// Copy the image to the clipboard as soon as it is captured.
    pub copy_on_capture: bool,
    /// Re-copy the image to the clipboard after each edit in the editor.
    pub update_on_edit: bool,
}

impl Default for ClipboardConfig {
    fn default() -> Self {
        Self {
            copy_on_capture: true,
            update_on_edit: true,
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn default_round_trips_through_json() {
        let json = serde_json::to_string_pretty(&Config::default()).unwrap();
        assert_eq!(
            serde_json::from_str::<Config>(&json).unwrap(),
            Config::default()
        );
    }

    #[test]
    fn missing_fields_take_defaults() {
        let config: Config =
            serde_json::from_str(r#"{ "clipboard": { "update_on_edit": false } }"#).unwrap();
        assert!(config.clipboard.copy_on_capture);
        assert!(!config.clipboard.update_on_edit);
        assert_eq!(config.hotkeys.capture, DEFAULT_CAPTURE_HOTKEY);
    }

    #[test]
    fn the_look_defaults_to_islands_and_is_stored_by_name() {
        assert_eq!(Config::default().appearance.look, Look::Islands);
        let config: Config =
            serde_json::from_str(r#"{ "appearance": { "look": "studio" } }"#).unwrap();
        assert_eq!(config.appearance.look, Look::Studio);
        let json = serde_json::to_string(&config).unwrap();
        assert!(json.contains(r#""look":"studio""#), "{json}");
    }

    #[test]
    fn unknown_fields_are_ignored() {
        let config: Config = serde_json::from_str(r#"{ "from_the_future": 42 }"#).unwrap();
        assert_eq!(config, Config::default());
    }

    #[test]
    fn hotkeys_and_modes_are_human_readable() {
        let json = serde_json::to_string(&Config::default()).unwrap();
        assert!(json.contains(r#""capture":"Alt+Shift+S""#));
        assert!(json.contains(r#""default_mode":"free-select""#));
    }

    #[test]
    fn captures_dir_prefers_configured_folder() {
        let default = Path::new(r"C:\Pictures\ClipFrame");
        let mut output = OutputConfig::default();
        assert_eq!(output.captures_dir(default), default);
        output.save_dir = Some(PathBuf::from(r"D:\Shots"));
        assert_eq!(output.captures_dir(default), Path::new(r"D:\Shots"));
    }
}
