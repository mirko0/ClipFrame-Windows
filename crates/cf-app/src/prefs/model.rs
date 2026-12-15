//! What the settings window and first-run setup show: pages of rows, each bound to one
//! setting. Pure (no drawing), so the bindings are unit-tested.

use std::path::{Path, PathBuf};

use cf_core::capture_mode::CaptureMode;
use cf_core::config::{Config, KeepGpuReady, Look};
use cf_core::hotkey::Hotkey;

pub use super::recording::RecordField;

/// One setting the user can change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    CaptureHotkey,
    /// Win+Shift+S opens ClipFrame instead of the Snipping Tool.
    ReplaceSnipping,
    RepeatHotkey,
    StartMode,
    ShowMagnifier,
    IncludeCursor,
    Delay,
    AutoSave,
    SaveDir,
    FileName,
    DateFolders,
    DeleteAfter,
    KeepRecent,
    CopyOnCapture,
    OpenEditor,
    UpdateOnEdit,
    Toast,
    SpotlightDim,
    /// Not stored in the config: the per-user Run key.
    StartWithWindows,
    KeepGpu,
    /// Floating Islands or Studio Dock, for the editor, capture bar and Settings.
    Look,
    /// A setting on the Recording page.
    Recording(RecordField),
}

/// How a field is edited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Toggle,
    /// One of the options [`Field::options`] lists.
    Choice,
    Hotkey {
        optional: bool,
    },
    Text,
    Folder,
}

/// A field's current value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Bool(bool),
    Choice(usize),
    Hotkey(Option<Hotkey>),
    Text(String),
}

/// Facts outside the config that some fields show.
#[derive(Debug, Clone)]
pub struct Context {
    /// Whether ClipFrame starts with Windows.
    pub startup: bool,
    /// The captures folder used when none is configured.
    pub default_dir: PathBuf,
    /// Connected microphones: id and name.
    pub microphones: Vec<(String, String)>,
    /// Connected cameras: id and name.
    pub cameras: Vec<(String, String)>,
}

pub struct Row {
    pub field: Field,
    pub label: &'static str,
    pub hint: &'static str,
}

pub struct Page {
    pub title: &'static str,
    /// Shown under the title; `{hotkey}` becomes the capture shortcut.
    pub intro: &'static str,
    pub rows: &'static [Row],
}

const MODES: [CaptureMode; 7] = [
    CaptureMode::FreeSelect,
    CaptureMode::Rectangle,
    CaptureMode::Window,
    CaptureMode::Element,
    CaptureMode::BrowserContent,
    CaptureMode::Monitor,
    CaptureMode::AllMonitors,
];
const MODE_LABELS: [&str; 7] = [
    "Free select",
    "Rectangle",
    "Window",
    "UI element",
    "Browser page",
    "Monitor",
    "All monitors",
];
const DELAYS: [u8; 4] = [0, 3, 5, 10];
const DELAY_LABELS: [&str; 4] = ["Off", "3 seconds", "5 seconds", "10 seconds"];
const DELETE_DAYS: [u16; 4] = [0, 7, 30, 90];
const DELETE_LABELS: [&str; 4] = ["Never", "After 7 days", "After 30 days", "After 90 days"];
const RECENT: [u16; 4] = [0, 10, 20, 50];
const RECENT_LABELS: [&str; 4] = ["Off", "10", "20", "50"];
const DIMS: [u8; 3] = [35, 55, 75];
const DIM_LABELS: [&str; 3] = ["Light", "Medium", "Strong"];
const GPU: [KeepGpuReady; 3] = [
    KeepGpuReady::Never,
    KeepGpuReady::FiveMinutes,
    KeepGpuReady::Always,
];
const LOOK_LABELS: [&str; 2] = [Look::ALL[0].name(), Look::ALL[1].name()];
const GPU_LABELS: [&str; 3] = ["Release right away", "Keep for 5 minutes", "Always keep"];

impl Field {
    pub const fn kind(self) -> Kind {
        match self {
            Self::CaptureHotkey => Kind::Hotkey { optional: false },
            Self::RepeatHotkey => Kind::Hotkey { optional: true },
            Self::StartMode
            | Self::Delay
            | Self::KeepRecent
            | Self::DeleteAfter
            | Self::SpotlightDim
            | Self::KeepGpu
            | Self::Look => Kind::Choice,
            Self::Recording(field) => field.kind(),
            Self::SaveDir => Kind::Folder,
            Self::FileName => Kind::Text,
            Self::IncludeCursor
            | Self::AutoSave
            | Self::DateFolders
            | Self::CopyOnCapture
            | Self::OpenEditor
            | Self::UpdateOnEdit
            | Self::Toast
            | Self::ReplaceSnipping
            | Self::ShowMagnifier
            | Self::StartWithWindows => Kind::Toggle,
        }
    }

    /// The options of a choice (empty for other kinds).
    pub fn options(self, ctx: &Context) -> Vec<&str> {
        match self {
            Self::StartMode => MODE_LABELS.to_vec(),
            Self::Delay => DELAY_LABELS.to_vec(),
            Self::KeepRecent => RECENT_LABELS.to_vec(),
            Self::DeleteAfter => DELETE_LABELS.to_vec(),
            Self::SpotlightDim => DIM_LABELS.to_vec(),
            Self::KeepGpu => GPU_LABELS.to_vec(),
            Self::Look => LOOK_LABELS.to_vec(),
            Self::Recording(field) => field.options(ctx),
            _ => Vec::new(),
        }
    }

    pub fn get(self, c: &Config, ctx: &Context) -> Value {
        match self {
            Self::Recording(field) => field.get(c, ctx),
            Self::CaptureHotkey => Value::Hotkey(Some(c.hotkeys.capture)),
            Self::RepeatHotkey => Value::Hotkey(c.hotkeys.repeat_last),
            Self::StartMode => Value::Choice(
                MODES
                    .iter()
                    .position(|m| *m == c.capture.default_mode)
                    .unwrap_or(0),
            ),
            Self::Delay => Value::Choice(nearest(&DELAYS, c.capture.delay_secs)),
            Self::KeepRecent => Value::Choice(nearest(&RECENT, c.history.keep)),
            Self::DeleteAfter => Value::Choice(nearest(&DELETE_DAYS, c.output.delete_after_days)),
            Self::ReplaceSnipping => Value::Bool(c.hotkeys.replace_snipping_tool),
            Self::SpotlightDim => Value::Choice(nearest(&DIMS, c.editor.spotlight_dim)),
            Self::KeepGpu => Value::Choice(
                GPU.iter()
                    .position(|g| *g == c.performance.keep_gpu_ready)
                    .unwrap_or(1),
            ),
            Self::Look => Value::Choice(
                Look::ALL
                    .iter()
                    .position(|l| *l == c.appearance.look)
                    .unwrap_or(0),
            ),
            Self::SaveDir => Value::Text(
                c.output
                    .captures_dir(&ctx.default_dir)
                    .display()
                    .to_string(),
            ),
            Self::FileName => Value::Text(c.output.file_name.clone()),
            Self::IncludeCursor => Value::Bool(c.capture.include_cursor),
            Self::ShowMagnifier => Value::Bool(c.capture.show_magnifier),
            Self::AutoSave => Value::Bool(c.output.auto_save),
            Self::DateFolders => Value::Bool(c.output.date_folders),
            Self::CopyOnCapture => Value::Bool(c.clipboard.copy_on_capture),
            Self::OpenEditor => Value::Bool(c.editor.open_after_capture),
            Self::UpdateOnEdit => Value::Bool(c.clipboard.update_on_edit),
            Self::Toast => Value::Bool(c.notifications.toast),
            Self::StartWithWindows => Value::Bool(ctx.startup),
        }
    }

    /// Stores `value`. `StartWithWindows` isn't part of the config; the caller applies it.
    ///
    /// # Errors
    /// A message for the user when the value can't be used.
    pub fn set(self, c: &mut Config, value: Value, ctx: &Context) -> Result<(), &'static str> {
        match (self, value) {
            (Self::Recording(field), value) => return field.set(c, value, ctx),
            (Self::CaptureHotkey, Value::Hotkey(Some(key))) => {
                if let Some(message) = hotkey_owner(c, key, self) {
                    return Err(message);
                }
                c.hotkeys.capture = key;
            }
            (Self::CaptureHotkey, Value::Hotkey(None)) => {
                return Err("The capture shortcut can't be empty.");
            }
            (Self::RepeatHotkey, Value::Hotkey(key)) => {
                if let Some(message) = key.and_then(|k| hotkey_owner(c, k, self)) {
                    return Err(message);
                }
                c.hotkeys.repeat_last = key;
            }
            (Self::StartMode, Value::Choice(i)) => c.capture.default_mode = *pick(&MODES, i),
            (Self::Delay, Value::Choice(i)) => c.capture.delay_secs = *pick(&DELAYS, i),
            (Self::KeepRecent, Value::Choice(i)) => c.history.keep = *pick(&RECENT, i),
            (Self::DeleteAfter, Value::Choice(i)) => {
                c.output.delete_after_days = *pick(&DELETE_DAYS, i);
            }
            (Self::ReplaceSnipping, Value::Bool(b)) => c.hotkeys.replace_snipping_tool = b,
            (Self::SpotlightDim, Value::Choice(i)) => c.editor.spotlight_dim = *pick(&DIMS, i),
            (Self::KeepGpu, Value::Choice(i)) => c.performance.keep_gpu_ready = *pick(&GPU, i),
            (Self::Look, Value::Choice(i)) => c.appearance.look = *pick(&Look::ALL, i),
            (Self::SaveDir, Value::Text(path)) => {
                let path = PathBuf::from(path.trim());
                c.output.save_dir = (path != ctx.default_dir).then_some(path);
            }
            (Self::FileName, Value::Text(text)) => c.output.file_name = text,
            (Self::IncludeCursor, Value::Bool(b)) => c.capture.include_cursor = b,
            (Self::ShowMagnifier, Value::Bool(b)) => c.capture.show_magnifier = b,
            (Self::AutoSave, Value::Bool(b)) => c.output.auto_save = b,
            (Self::DateFolders, Value::Bool(b)) => c.output.date_folders = b,
            (Self::CopyOnCapture, Value::Bool(b)) => c.clipboard.copy_on_capture = b,
            (Self::OpenEditor, Value::Bool(b)) => c.editor.open_after_capture = b,
            (Self::UpdateOnEdit, Value::Bool(b)) => c.clipboard.update_on_edit = b,
            (Self::Toast, Value::Bool(b)) => c.notifications.toast = b,
            (Self::StartWithWindows, Value::Bool(_)) => {}
            _ => return Err("Unexpected value for this setting."),
        }
        Ok(())
    }
}

fn nearest<T: Copy + Into<i64>>(options: &[T], value: T) -> usize {
    let value: i64 = value.into();
    options
        .iter()
        .enumerate()
        .min_by_key(|(_, o)| ((**o).into() - value).abs())
        .map_or(0, |(i, _)| i)
}

/// Why `key` can't be used for `field`: the message naming the setting that already has it.
pub fn hotkey_owner(c: &Config, key: Hotkey, field: Field) -> Option<&'static str> {
    let taken = [
        (
            Field::CaptureHotkey,
            Some(c.hotkeys.capture),
            "That shortcut is already used for capturing.",
        ),
        (
            Field::RepeatHotkey,
            c.hotkeys.repeat_last,
            "That shortcut is already used for “Repeat last region”.",
        ),
        (
            Field::Recording(RecordField::Hotkey),
            c.recording.hotkey,
            "That shortcut is already used for recording.",
        ),
        (
            Field::Recording(RecordField::PauseHotkey),
            c.recording.pause_hotkey,
            "That shortcut is already used for pausing a recording.",
        ),
        (
            Field::Recording(RecordField::DrawHotkey),
            c.recording.draw_hotkey,
            "That shortcut is already used for drawing on a recording.",
        ),
    ];
    taken
        .iter()
        .find(|(owner, used, _)| *owner != field && *used == Some(key))
        .map(|(_, _, message)| *message)
}

pub fn pick<T>(options: &[T], index: usize) -> &T {
    &options[index.min(options.len() - 1)]
}

/// The captures folder a path text stands for (for the folder picker's starting point).
pub fn folder_of(text: &str, default_dir: &Path) -> PathBuf {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        default_dir.to_path_buf()
    } else {
        PathBuf::from(trimmed)
    }
}

pub use super::pages::{FIRST_SETTINGS, HOME, SETTINGS, SETUP};

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn ctx() -> Context {
        Context {
            startup: false,
            default_dir: PathBuf::from(r"C:\Pictures\ClipFrame"),
            microphones: Vec::new(),
            cameras: Vec::new(),
        }
    }

    #[test]
    fn every_row_round_trips_its_own_value() {
        let ctx = ctx();
        for page in SETTINGS.iter().chain(SETUP.iter()) {
            for row in page.rows {
                let mut config = Config::default();
                let value = row.field.get(&config, &ctx);
                row.field.set(&mut config, value.clone(), &ctx).unwrap();
                assert_eq!(row.field.get(&config, &ctx), value, "{:?}", row.field);
            }
        }
    }

    #[test]
    fn choices_map_to_config_values() {
        let (ctx, mut c) = (ctx(), Config::default());
        Field::Delay.set(&mut c, Value::Choice(3), &ctx).unwrap();
        assert_eq!(c.capture.delay_secs, 10);
        c.capture.delay_secs = 4; // hand-edited: shown as the nearest option
        assert_eq!(Field::Delay.get(&c, &ctx), Value::Choice(1));
        Field::StartMode
            .set(&mut c, Value::Choice(99), &ctx)
            .unwrap();
        assert_eq!(c.capture.default_mode, CaptureMode::AllMonitors);
    }

    #[test]
    fn clean_up_and_snipping_settings_map_to_the_config() {
        let (ctx, mut c) = (ctx(), Config::default());
        assert_eq!(
            Field::DeleteAfter.get(&c, &ctx),
            Value::Choice(0),
            "never by default"
        );
        Field::DeleteAfter
            .set(&mut c, Value::Choice(2), &ctx)
            .unwrap();
        assert_eq!(c.output.delete_after_days, 30);
        Field::ReplaceSnipping
            .set(&mut c, Value::Bool(true), &ctx)
            .unwrap();
        assert!(c.hotkeys.replace_snipping_tool);
        assert_eq!(SETTINGS[HOME].title, "Home");
        assert_eq!(SETTINGS[HOME].rows.len(), 0);
    }

    #[test]
    fn the_look_defaults_to_floating_islands_and_switches() {
        let (ctx, mut c) = (ctx(), Config::default());
        assert_eq!(Field::Look.get(&c, &ctx), Value::Choice(0));
        assert_eq!(Field::Look.kind(), Kind::Choice);
        assert_eq!(
            Field::Look.options(&ctx),
            vec!["Floating Islands", "Studio Dock"]
        );
        Field::Look.set(&mut c, Value::Choice(1), &ctx).unwrap();
        assert_eq!(c.appearance.look, Look::Studio);
    }

    #[test]
    fn hotkeys_cannot_collide_or_be_empty() {
        let (ctx, mut c) = (ctx(), Config::default());
        let capture = c.hotkeys.capture;
        assert!(
            Field::RepeatHotkey
                .set(&mut c, Value::Hotkey(Some(capture)), &ctx)
                .is_err()
        );
        assert!(
            Field::CaptureHotkey
                .set(&mut c, Value::Hotkey(None), &ctx)
                .is_err()
        );
        let other: Hotkey = "Ctrl+Shift+R".parse().unwrap();
        Field::RepeatHotkey
            .set(&mut c, Value::Hotkey(Some(other)), &ctx)
            .unwrap();
        assert!(
            Field::CaptureHotkey
                .set(&mut c, Value::Hotkey(Some(other)), &ctx)
                .is_err()
        );
        Field::RepeatHotkey
            .set(&mut c, Value::Hotkey(None), &ctx)
            .unwrap();
        assert_eq!(c.hotkeys.repeat_last, None);
    }

    #[test]
    fn the_default_folder_is_stored_as_none() {
        let (ctx, mut c) = (ctx(), Config::default());
        Field::SaveDir
            .set(&mut c, Value::Text(r"D:\Shots ".into()), &ctx)
            .unwrap();
        assert_eq!(c.output.save_dir, Some(PathBuf::from(r"D:\Shots")));
        let default = ctx.default_dir.display().to_string();
        Field::SaveDir
            .set(&mut c, Value::Text(default), &ctx)
            .unwrap();
        assert_eq!(c.output.save_dir, None);
    }
}
