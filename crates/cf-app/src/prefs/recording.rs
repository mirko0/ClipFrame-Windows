//! The Recording page's settings, bound to `Config::recording`.

use cf_core::config::{AfterRecording, Config, FrameRate, VideoQuality};
use cf_core::record::keys::KeysMode;

use super::model::{Context, Field, Kind, Value, hotkey_owner, pick};

/// One recording setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordField {
    Hotkey,
    PauseHotkey,
    FrameRate,
    Quality,
    Hevc,
    SystemAudio,
    Microphone,
    /// Which microphone; the list comes from the connected devices.
    MicDevice,
    Countdown,
    Cursor,
    AfterStop,
    /// Overlays page: the shortcut for draw mode.
    DrawHotkey,
    ShowClicks,
    Keys,
    Webcam,
    /// Which camera; the list comes from the connected devices.
    Camera,
    DrawingFade,
}

const RATES: [FrameRate; 2] = [FrameRate::Thirty, FrameRate::Sixty];
const RATE_LABELS: [&str; 2] = ["30 fps", "60 fps"];
const QUALITIES: [VideoQuality; 2] = [VideoQuality::Standard, VideoQuality::High];
const QUALITY_LABELS: [&str; 2] = ["Standard", "High"];
const AFTER: [AfterRecording; 2] = [AfterRecording::OpenEditor, AfterRecording::Save];
const AFTER_LABELS: [&str; 2] = ["Open the editor", "Just save"];
const DEFAULT_MIC: &str = "Windows default";
const DEFAULT_CAMERA: &str = "First camera";
const KEYS: [KeysMode; 3] = [KeysMode::Off, KeysMode::Shortcuts, KeysMode::All];
const KEYS_LABELS: [&str; 3] = ["Off", "Shortcuts only", "Everything typed"];
const FADES: [u8; 4] = [0, 3, 5, 10];
const FADE_LABELS: [&str; 4] = ["Never", "After 3 s", "After 5 s", "After 10 s"];

impl RecordField {
    pub const fn kind(self) -> Kind {
        match self {
            Self::Hotkey | Self::PauseHotkey | Self::DrawHotkey => Kind::Hotkey { optional: true },
            Self::FrameRate
            | Self::Quality
            | Self::MicDevice
            | Self::AfterStop
            | Self::Keys
            | Self::Camera
            | Self::DrawingFade => Kind::Choice,
            Self::Hevc
            | Self::SystemAudio
            | Self::Microphone
            | Self::Countdown
            | Self::Cursor
            | Self::ShowClicks
            | Self::Webcam => Kind::Toggle,
        }
    }

    pub fn options(self, ctx: &Context) -> Vec<&str> {
        match self {
            Self::FrameRate => RATE_LABELS.to_vec(),
            Self::Quality => QUALITY_LABELS.to_vec(),
            Self::AfterStop => AFTER_LABELS.to_vec(),
            Self::MicDevice => std::iter::once(DEFAULT_MIC)
                .chain(ctx.microphones.iter().map(|(_, name)| name.as_str()))
                .collect(),
            Self::Keys => KEYS_LABELS.to_vec(),
            Self::DrawingFade => FADE_LABELS.to_vec(),
            Self::Camera => std::iter::once(DEFAULT_CAMERA)
                .chain(ctx.cameras.iter().map(|(_, name)| name.as_str()))
                .collect(),
            _ => Vec::new(),
        }
    }

    pub fn get(self, c: &Config, ctx: &Context) -> Value {
        let r = &c.recording;
        match self {
            Self::Hotkey => Value::Hotkey(r.hotkey),
            Self::PauseHotkey => Value::Hotkey(r.pause_hotkey),
            Self::FrameRate => Value::Choice(position(&RATES, r.frame_rate)),
            Self::Quality => Value::Choice(position(&QUALITIES, r.quality)),
            Self::AfterStop => Value::Choice(position(&AFTER, r.after_stop)),
            Self::MicDevice => {
                Value::Choice(device_index(&ctx.microphones, r.microphone_device.as_ref()))
            }
            Self::Camera => Value::Choice(device_index(&ctx.cameras, r.overlays.camera.as_ref())),
            Self::DrawHotkey => Value::Hotkey(r.draw_hotkey),
            Self::ShowClicks => Value::Bool(r.overlays.show_clicks),
            Self::Webcam => Value::Bool(r.overlays.webcam),
            Self::Keys => Value::Choice(position(&KEYS, r.overlays.keys)),
            Self::DrawingFade => Value::Choice(position(&FADES, r.overlays.drawing_fade_secs)),
            Self::Hevc => Value::Bool(r.hevc),
            Self::SystemAudio => Value::Bool(r.system_audio),
            Self::Microphone => Value::Bool(r.microphone),
            Self::Countdown => Value::Bool(r.countdown),
            Self::Cursor => Value::Bool(r.show_cursor),
        }
    }

    pub fn set(self, c: &mut Config, value: Value, ctx: &Context) -> Result<(), &'static str> {
        match (self, value) {
            (Self::Hotkey | Self::PauseHotkey | Self::DrawHotkey, Value::Hotkey(key)) => {
                if let Some(message) = key.and_then(|k| hotkey_owner(c, k, Field::Recording(self)))
                {
                    return Err(message);
                }
                let slot = match self {
                    Self::Hotkey => &mut c.recording.hotkey,
                    Self::PauseHotkey => &mut c.recording.pause_hotkey,
                    _ => &mut c.recording.draw_hotkey,
                };
                *slot = key;
            }
            (Self::FrameRate, Value::Choice(i)) => c.recording.frame_rate = *pick(&RATES, i),
            (Self::Quality, Value::Choice(i)) => c.recording.quality = *pick(&QUALITIES, i),
            (Self::AfterStop, Value::Choice(i)) => c.recording.after_stop = *pick(&AFTER, i),
            (Self::MicDevice, Value::Choice(i)) => {
                c.recording.microphone_device = device_id(&ctx.microphones, i);
            }
            (Self::Camera, Value::Choice(i)) => {
                c.recording.overlays.camera = device_id(&ctx.cameras, i);
            }
            (Self::Keys, Value::Choice(i)) => c.recording.overlays.keys = *pick(&KEYS, i),
            (Self::DrawingFade, Value::Choice(i)) => {
                c.recording.overlays.drawing_fade_secs = *pick(&FADES, i);
            }
            (Self::ShowClicks, Value::Bool(b)) => c.recording.overlays.show_clicks = b,
            (Self::Webcam, Value::Bool(b)) => c.recording.overlays.webcam = b,
            (Self::Hevc, Value::Bool(b)) => c.recording.hevc = b,
            (Self::SystemAudio, Value::Bool(b)) => c.recording.system_audio = b,
            (Self::Microphone, Value::Bool(b)) => c.recording.microphone = b,
            (Self::Countdown, Value::Bool(b)) => c.recording.countdown = b,
            (Self::Cursor, Value::Bool(b)) => c.recording.show_cursor = b,
            _ => return Err("Unexpected value for this setting."),
        }
        Ok(())
    }
}

/// The connected microphones, id and name (empty when Windows can't list them).
pub fn connected_microphones() -> Vec<(String, String)> {
    cf_platform::audio::microphones()
        .inspect_err(|err| tracing::warn!("cannot list microphones: {err}"))
        .unwrap_or_default()
        .into_iter()
        .map(|device| (device.id, device.name))
        .collect()
}

/// The connected cameras, id and name (empty when Windows can't list them).
pub fn connected_cameras() -> Vec<(String, String)> {
    cf_render::video::cameras()
        .inspect_err(|err| tracing::warn!("cannot list cameras: {err}"))
        .unwrap_or_default()
        .into_iter()
        .map(|camera| (camera.id, camera.name))
        .collect()
}

/// The choice index of device `id` among `devices` (0 is the default device).
fn device_index(devices: &[(String, String)], id: Option<&String>) -> usize {
    id.map_or(0, |id| {
        devices
            .iter()
            .position(|(known, _)| known == id)
            .map_or(0, |i| i + 1)
    })
}

/// The device id of choice `index` (`None` for the default device).
fn device_id(devices: &[(String, String)], index: usize) -> Option<String> {
    index
        .checked_sub(1)
        .and_then(|i| devices.get(i))
        .map(|(id, _)| id.clone())
}

fn position<T: PartialEq + Copy>(options: &[T], value: T) -> usize {
    options.iter().position(|o| *o == value).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::path::PathBuf;

    use super::*;

    fn ctx() -> Context {
        Context {
            startup: false,
            default_dir: PathBuf::from(r"C:\Pictures\ClipFrame"),
            microphones: vec![
                ("id-a".into(), "Headset".into()),
                ("id-b".into(), "Webcam".into()),
            ],
            cameras: vec![("cam-1".into(), "Built-in".into())],
        }
    }

    #[test]
    fn microphones_are_chosen_by_id() {
        let (ctx, mut c) = (ctx(), Config::default());
        let mic = RecordField::MicDevice;
        assert_eq!(
            mic.options(&ctx),
            vec!["Windows default", "Headset", "Webcam"]
        );
        assert_eq!(mic.get(&c, &ctx), Value::Choice(0));
        mic.set(&mut c, Value::Choice(2), &ctx).unwrap();
        assert_eq!(c.recording.microphone_device.as_deref(), Some("id-b"));
        assert_eq!(mic.get(&c, &ctx), Value::Choice(2));
        c.recording.microphone_device = Some("unplugged".into());
        assert_eq!(mic.get(&c, &ctx), Value::Choice(0));
        mic.set(&mut c, Value::Choice(0), &ctx).unwrap();
        assert_eq!(c.recording.microphone_device, None);
    }

    #[test]
    fn recording_shortcuts_cannot_take_other_shortcuts() {
        let (ctx, mut c) = (ctx(), Config::default());
        let capture = c.hotkeys.capture;
        assert!(
            RecordField::Hotkey
                .set(&mut c, Value::Hotkey(Some(capture)), &ctx)
                .is_err()
        );
        let record = c.recording.hotkey;
        assert!(
            RecordField::PauseHotkey
                .set(&mut c, Value::Hotkey(record), &ctx)
                .is_err()
        );
        assert!(
            Field::CaptureHotkey
                .set(&mut c, Value::Hotkey(record), &ctx)
                .is_err()
        );
        RecordField::Hotkey
            .set(&mut c, Value::Hotkey(None), &ctx)
            .unwrap();
        assert_eq!(c.recording.hotkey, None);
        Field::CaptureHotkey
            .set(&mut c, Value::Hotkey(record), &ctx)
            .unwrap();
    }

    #[test]
    fn choices_map_to_recording_settings() {
        let (ctx, mut c) = (ctx(), Config::default());
        RecordField::FrameRate
            .set(&mut c, Value::Choice(1), &ctx)
            .unwrap();
        assert_eq!(c.recording.frame_rate, FrameRate::Sixty);
        RecordField::AfterStop
            .set(&mut c, Value::Choice(1), &ctx)
            .unwrap();
        assert_eq!(c.recording.after_stop, AfterRecording::Save);
        assert_eq!(RecordField::Quality.get(&c, &ctx), Value::Choice(0));
    }

    #[test]
    fn overlay_settings_map_to_the_config() {
        let (ctx, mut c) = (ctx(), Config::default());
        RecordField::Keys
            .set(&mut c, Value::Choice(2), &ctx)
            .unwrap();
        assert_eq!(c.recording.overlays.keys, KeysMode::All);
        RecordField::DrawingFade
            .set(&mut c, Value::Choice(0), &ctx)
            .unwrap();
        assert_eq!(c.recording.overlays.drawing_fade_ms(), 0);
        RecordField::Camera
            .set(&mut c, Value::Choice(1), &ctx)
            .unwrap();
        assert_eq!(c.recording.overlays.camera.as_deref(), Some("cam-1"));
        assert_eq!(RecordField::Camera.get(&c, &ctx), Value::Choice(1));
        let record = c.recording.hotkey;
        assert!(
            RecordField::DrawHotkey
                .set(&mut c, Value::Hotkey(record), &ctx)
                .is_err()
        );
    }
}

#[cfg(test)]
mod preview {
    #![allow(clippy::unwrap_used)]

    use super::super::model::SETTINGS;
    use super::super::view::{self, Mode, RowLook};
    use super::*;

    /// Renders the recording pages to PNGs in `CF_PREFS_PREVIEW` (a folder).
    #[test]
    #[ignore = "needs a GPU; writes preview images"]
    fn render_recording_pages() {
        let Ok(dir) = std::env::var("CF_PREFS_PREVIEW") else {
            return;
        };
        let gpu = cf_render::Gpu::new().unwrap();
        let ctx = Context {
            startup: false,
            default_dir: "C:\\x".into(),
            microphones: connected_microphones(),
            cameras: connected_cameras(),
        };
        for page in [4, 5, 6] {
            let image = cf_render::render_to_image(&gpu, (880, 640), |canvas| {
                paint_page(canvas, page, &ctx);
            })
            .unwrap();
            let png = cf_core::encode::png(&image).unwrap();
            std::fs::write(format!("{dir}/prefs-{page}.png"), png).unwrap();
        }
    }

    fn paint_page(canvas: &cf_render::Canvas<'_>, page: usize, ctx: &Context) {
        let (s, config) = (1.0, Config::default());
        let targets = view::layout(Mode::Settings, &SETTINGS, page, s, 0);
        canvas.clear(view::background());
        view::sidebar(canvas, &SETTINGS, &targets, (page, None, s));
        view::heading(canvas, Mode::Settings, SETTINGS[page].title, "", s);
        for (index, row) in SETTINGS[page].rows.iter().enumerate() {
            let control = view::control_rect(&targets, index).unwrap();
            let (value, options) = (row.field.get(&config, ctx), row.field.options(ctx));
            let look = RowLook {
                label: row.label,
                hint: row.hint,
                kind: row.field.kind(),
                options: &options,
                value: &value,
                editing: None,
                hovered: false,
            };
            view::row(canvas, Mode::Settings, control, &look, s);
        }
    }
}
