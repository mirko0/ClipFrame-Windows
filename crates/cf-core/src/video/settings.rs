//! The editor's side panel as data: each setting of a [`Project`] with its label, how it
//! shows, and what clicking it does (toggle, or step through its values).

use super::layout::ExportPreset;
use super::project::{Anchor, GIF_RATES, Project, WebcamShape};
use super::zoom::{MAX_SCALE, MIN_SCALE};

/// Panel sections, in order.
pub const SECTIONS: [(&str, &[Setting]); 5] = [
    (
        "Layers",
        &[
            Setting::Clicks,
            Setting::Keys,
            Setting::KeysPlace,
            Setting::Strokes,
            Setting::Webcam,
            Setting::WebcamShape,
        ],
    ),
    (
        "Frame",
        &[Setting::Padding, Setting::Radius, Setting::Background],
    ),
    (
        "Sound",
        &[
            Setting::SystemVolume,
            Setting::MicVolume,
            Setting::FadeIn,
            Setting::FadeOut,
        ],
    ),
    ("Zoom", &[Setting::ZoomScale]),
    (
        "Export",
        &[Setting::Preset, Setting::GifRate, Setting::GifWidth],
    ),
];

/// One panel setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Setting {
    /// Click ripples.
    Clicks,
    /// The keys overlay.
    Keys,
    /// Where the keys show.
    KeysPlace,
    /// Drawings made while recording.
    Strokes,
    /// The webcam bubble.
    Webcam,
    /// The bubble's shape.
    WebcamShape,
    /// Space around the recording.
    Padding,
    /// Corner radius of the padded recording.
    Radius,
    /// Colour behind the padded recording.
    Background,
    /// Volume of the computer sound.
    SystemVolume,
    /// Volume of the microphone.
    MicVolume,
    /// Fade-in length.
    FadeIn,
    /// Fade-out length.
    FadeOut,
    /// Scale of the selected zoom.
    ZoomScale,
    /// MP4 export size.
    Preset,
    /// GIF frame rate.
    GifRate,
    /// GIF width.
    GifWidth,
}

/// How a setting shows.
#[derive(Debug, Clone, PartialEq)]
pub enum Control {
    /// On or off.
    Toggle(bool),
    /// A value stepped with ‹ and ›.
    Stepper(String),
    /// A colour (`0xRRGGBB`), stepped through [`BACKGROUNDS`].
    Swatch(u32),
}

/// Background colours offered behind a padded recording.
pub const BACKGROUNDS: [u32; 6] = [
    0x0020_2A3A,
    0x00F4_F1EC,
    0x0011_1111,
    0x003B_82F6,
    0x0010_B981,
    0x00F5_9E0B,
];
const PADDINGS: [u32; 5] = [0, 24, 48, 96, 160];
const RADII: [u32; 4] = [0, 8, 12, 24];
const VOLUMES: [f32; 9] = [0.0, 0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0];
const FADES: [u64; 4] = [0, 500, 1000, 2000];
const GIF_WIDTHS: [u32; 4] = [480, 640, 800, 1024];
const ZOOM_STEP: f32 = 0.25;

impl Setting {
    /// Label in the panel.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Clicks => "Clicks",
            Self::Keys => "Keys",
            Self::KeysPlace => "Keys position",
            Self::Strokes => "Drawings",
            Self::Webcam => "Webcam",
            Self::WebcamShape => "Webcam shape",
            Self::Padding => "Padding",
            Self::Radius => "Corners",
            Self::Background => "Background",
            Self::SystemVolume => "Computer sound",
            Self::MicVolume => "Microphone",
            Self::FadeIn => "Fade in",
            Self::FadeOut => "Fade out",
            Self::ZoomScale => "Zoom",
            Self::Preset => "MP4 size",
            Self::GifRate => "GIF frame rate",
            Self::GifWidth => "GIF width",
        }
    }

    /// How the setting shows for `project`; `zoom` is the selected zoom, if any.
    pub fn control(self, project: &Project, zoom: Option<usize>) -> Control {
        let (o, f, a, e) = (
            &project.overlays,
            &project.frame,
            &project.audio,
            &project.export,
        );
        match self {
            Self::Clicks => Control::Toggle(o.clicks),
            Self::Keys => Control::Toggle(o.keys),
            Self::Strokes => Control::Toggle(o.strokes),
            Self::Webcam => Control::Toggle(o.webcam),
            Self::KeysPlace => Control::Stepper(anchor_label(o.keys_anchor).into()),
            Self::WebcamShape => Control::Stepper(
                match o.webcam_shape {
                    WebcamShape::Circle => "Circle",
                    WebcamShape::Rounded => "Rounded",
                }
                .into(),
            ),
            Self::Padding => Control::Stepper(px(f.padding)),
            Self::Radius => Control::Stepper(px(f.radius)),
            Self::Background => Control::Swatch(f.background),
            Self::SystemVolume => Control::Stepper(volume(a.system.volume, a.system.muted)),
            Self::MicVolume => Control::Stepper(volume(a.mic.volume, a.mic.muted)),
            Self::FadeIn => Control::Stepper(seconds(a.fade_in_ms)),
            Self::FadeOut => Control::Stepper(seconds(a.fade_out_ms)),
            Self::ZoomScale => Control::Stepper(
                zoom.and_then(|i| project.zooms.get(i))
                    .map_or_else(|| "Select a zoom".into(), |z| format!("{:.2}×", z.scale)),
            ),
            Self::Preset => Control::Stepper(e.preset.label().into()),
            Self::GifRate => Control::Stepper(format!("{} fps", e.gif_fps)),
            Self::GifWidth => Control::Stepper(px(e.gif_width)),
        }
    }

    /// Clicks the setting: toggles it, or steps it by `dir` (−1 or +1, wrapping for lists
    /// without an order).
    pub fn apply(self, project: &mut Project, zoom: Option<usize>, dir: i32) {
        let o = &mut project.overlays;
        match self {
            Self::Clicks => o.clicks = !o.clicks,
            Self::Keys => o.keys = !o.keys,
            Self::Strokes => o.strokes = !o.strokes,
            Self::Webcam => o.webcam = !o.webcam,
            Self::KeysPlace => o.keys_anchor = cycle(&Anchor::ALL, o.keys_anchor, dir),
            Self::WebcamShape => {
                let shapes = [WebcamShape::Circle, WebcamShape::Rounded];
                o.webcam_shape = cycle(&shapes, o.webcam_shape, dir);
            }
            Self::Background => {
                let f = &mut project.frame;
                f.background = cycle(&BACKGROUNDS, f.background, dir);
            }
            Self::Padding => project.frame.padding = step(&PADDINGS, project.frame.padding, dir),
            Self::Radius => project.frame.radius = step(&RADII, project.frame.radius, dir),
            Self::SystemVolume => {
                project.audio.system.volume = step(&VOLUMES, project.audio.system.volume, dir);
            }
            Self::MicVolume => {
                project.audio.mic.volume = step(&VOLUMES, project.audio.mic.volume, dir);
            }
            Self::FadeIn => project.audio.fade_in_ms = step(&FADES, project.audio.fade_in_ms, dir),
            Self::FadeOut => {
                project.audio.fade_out_ms = step(&FADES, project.audio.fade_out_ms, dir);
            }
            Self::ZoomScale => {
                if let Some(z) = zoom.and_then(|i| project.zooms.get_mut(i)) {
                    #[allow(clippy::cast_precision_loss)] // −1 or +1
                    let next = z.scale + ZOOM_STEP * dir as f32;
                    z.scale = next.clamp(MIN_SCALE, MAX_SCALE);
                }
            }
            Self::Preset => {
                let e = &mut project.export;
                e.preset = cycle(&ExportPreset::ALL, e.preset, dir);
            }
            Self::GifRate => project.export.gif_fps = step(&GIF_RATES, project.export.gif_fps, dir),
            Self::GifWidth => {
                project.export.gif_width = step(&GIF_WIDTHS, project.export.gif_width, dir);
            }
        }
    }
}

/// Short label of a keys position.
pub const fn anchor_label(anchor: Anchor) -> &'static str {
    match anchor {
        Anchor::Bottom => "Bottom",
        Anchor::BottomLeft => "Bottom left",
        Anchor::BottomRight => "Bottom right",
        Anchor::Top => "Top",
    }
}

fn px(v: u32) -> String {
    if v == 0 {
        "None".into()
    } else {
        format!("{v} px")
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0–200 %
fn volume(v: f32, muted: bool) -> String {
    if muted || v <= 0.0 {
        "Muted".into()
    } else {
        format!("{} %", (v * 100.0).round() as u32)
    }
}

#[allow(clippy::cast_precision_loss)] // short fades
fn seconds(ms: u64) -> String {
    if ms == 0 {
        "Off".into()
    } else {
        format!("{:.1} s", ms as f32 / 1000.0)
    }
}

/// The next value in a list that wraps around.
fn cycle<T: PartialEq + Copy>(options: &[T], value: T, dir: i32) -> T {
    let len = options.len();
    let at = options.iter().position(|o| *o == value).unwrap_or(0);
    let next = if dir < 0 { at + len - 1 } else { at + 1 } % len;
    options[next % len]
}

/// The next value up or down an ordered list (stops at the ends); a value not in the list
/// moves to its nearest neighbour in that direction.
fn step<T: PartialOrd + Copy>(options: &[T], value: T, dir: i32) -> T {
    if dir < 0 {
        options
            .iter()
            .rev()
            .find(|o| **o < value)
            .copied()
            .unwrap_or(options[0])
    } else {
        options
            .iter()
            .find(|o| **o > value)
            .copied()
            .unwrap_or(options[options.len() - 1])
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::float_cmp)]

    use super::*;
    use crate::video::{Zoom, ZoomTarget};

    #[test]
    fn toggles_and_steppers_change_the_project() {
        let mut p = Project::default();
        Setting::Clicks.apply(&mut p, None, 1);
        assert_eq!(
            Setting::Clicks.control(&p, None),
            Control::Toggle(!Project::default().overlays.clicks)
        );
        Setting::Padding.apply(&mut p, None, 1);
        assert_eq!(p.frame.padding, 24);
        Setting::Padding.apply(&mut p, None, -1);
        Setting::Padding.apply(&mut p, None, -1);
        assert_eq!(p.frame.padding, 0);
        assert_eq!(
            Setting::Padding.control(&p, None),
            Control::Stepper("None".into())
        );
        Setting::SystemVolume.apply(&mut p, None, 1);
        assert_eq!(p.audio.system.volume, 1.25);
        assert_eq!(
            Setting::SystemVolume.control(&p, None),
            Control::Stepper("125 %".into())
        );
        Setting::FadeIn.apply(&mut p, None, 1);
        assert_eq!(
            Setting::FadeIn.control(&p, None),
            Control::Stepper("0.5 s".into())
        );
    }

    #[test]
    fn lists_wrap_and_ordered_values_stop_at_the_ends() {
        assert_eq!(cycle(&Anchor::ALL, Anchor::Bottom, -1), Anchor::Top);
        assert_eq!(cycle(&Anchor::ALL, Anchor::Top, 1), Anchor::Bottom);
        assert_eq!(step(&PADDINGS, 160, 1), 160);
        assert_eq!(step(&PADDINGS, 30, 1), 48);
        assert_eq!(step(&PADDINGS, 30, -1), 24);
        let mut p = Project::default();
        Setting::Preset.apply(&mut p, None, -1);
        assert_eq!(p.export.preset, ExportPreset::Small);
    }

    #[test]
    fn zoom_scale_needs_a_selected_zoom() {
        let mut p = Project::default();
        p.zooms.push(Zoom {
            start: 0,
            end: 1000,
            scale: 2.0,
            target: ZoomTarget::Cursor,
        });
        Setting::ZoomScale.apply(&mut p, None, 1);
        assert_eq!(p.zooms[0].scale, 2.0);
        Setting::ZoomScale.apply(&mut p, Some(0), 1);
        assert_eq!(p.zooms[0].scale, 2.25);
        assert_eq!(
            Setting::ZoomScale.control(&p, Some(0)),
            Control::Stepper("2.25×".into())
        );
        assert_eq!(
            Setting::ZoomScale.control(&p, None),
            Control::Stepper("Select a zoom".into())
        );
    }
}
