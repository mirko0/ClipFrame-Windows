//! Sizes and positions of the composed video: crop, canvas padding, export size presets,
//! and where the webcam bubble and the keys sit.

use serde::{Deserialize, Serialize};

use super::project::{Anchor, FrameSettings};

/// A rectangle of the recorded video, in its pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CropRect {
    /// Left edge.
    pub x: u32,
    /// Top edge.
    pub y: u32,
    /// Width.
    pub w: u32,
    /// Height.
    pub h: u32,
}

/// Output size choices for MP4 export.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ExportPreset {
    /// The composed size.
    #[default]
    Original,
    /// At most 1080 pixels high.
    P1080,
    /// At most 720 pixels high.
    P720,
    /// At most 480 pixels high, at a low bitrate.
    Small,
}

impl ExportPreset {
    /// Every preset, in menu order.
    pub const ALL: [Self; 4] = [Self::Original, Self::P1080, Self::P720, Self::Small];

    /// Label for menus.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Original => "Original",
            Self::P1080 => "1080p",
            Self::P720 => "720p",
            Self::Small => "Small file",
        }
    }

    const fn max_height(self) -> Option<u32> {
        match self {
            Self::Original => None,
            Self::P1080 => Some(1080),
            Self::P720 => Some(720),
            Self::Small => Some(480),
        }
    }

    /// Whether it trades quality for size.
    pub const fn is_small(self) -> bool {
        matches!(self, Self::Small)
    }
}

/// The crop, clamped to the video and at least 16 pixels each way (whole video when unset).
pub fn crop_of(video: (u32, u32), crop: Option<CropRect>) -> CropRect {
    let whole = CropRect {
        x: 0,
        y: 0,
        w: video.0,
        h: video.1,
    };
    let Some(c) = crop else { return whole };
    let x = c.x.min(video.0.saturating_sub(16));
    let y = c.y.min(video.1.saturating_sub(16));
    CropRect {
        x,
        y,
        w: c.w.clamp(16.min(video.0), video.0 - x),
        h: c.h.clamp(16.min(video.1), video.1 - y),
    }
}

/// Size of the composed canvas (the crop plus padding).
pub fn canvas_size(video: (u32, u32), frame: &FrameSettings) -> (u32, u32) {
    let crop = crop_of(video, frame.crop);
    (crop.w + 2 * frame.padding, crop.h + 2 * frame.padding)
}

/// Encoded size for `canvas` with `preset`: scaled down (never up) to the preset's height,
/// aspect kept, both sides even.
pub fn output_size(canvas: (u32, u32), preset: ExportPreset) -> (u32, u32) {
    let (w, h) = canvas;
    let (w, h) = match preset.max_height() {
        Some(max) if h > max => {
            let scaled = u64::from(w) * u64::from(max) / u64::from(h.max(1));
            (u32::try_from(scaled).unwrap_or(w), max)
        }
        _ => (w, h),
    };
    (even(w), even(h))
}

/// Rounds up to an even number (encoders need even sizes), at least 2.
pub const fn even(v: u32) -> u32 {
    let v = if v < 2 { 2 } else { v };
    v + (v & 1)
}

/// Scale and offset that fit `inner` centred inside `outer`, keeping its aspect.
pub fn fit(inner: (f32, f32), outer: (f32, f32)) -> (f32, (f32, f32)) {
    let scale = (outer.0 / inner.0.max(1.0)).min(outer.1 / inner.1.max(1.0));
    let offset = (
        (outer.0 - inner.0 * scale) / 2.0,
        (outer.1 - inner.1 * scale) / 2.0,
    );
    (scale, offset)
}

/// The webcam bubble's box (x, y, w, h) in video pixels: `at` is its top-left, `size` its
/// height; a circle is square, the rounded shape 4:3. Kept inside the video.
#[allow(clippy::cast_precision_loss)] // pixel sizes
pub fn webcam_box(at: (i32, i32), size: u32, round: bool, video: (u32, u32)) -> [f32; 4] {
    let h = (size as f32).min(video.1 as f32);
    let w = if round {
        h
    } else {
        (h * 4.0 / 3.0).min(video.0 as f32)
    };
    let x = (at.0 as f32).clamp(0.0, (video.0 as f32 - w).max(0.0));
    let y = (at.1 as f32).clamp(0.0, (video.1 as f32 - h).max(0.0));
    [x, y, w, h]
}

/// Where a keys box of `size` sits in a frame of `frame` size (both video pixels), with a
/// margin of 4 % of the frame height: its top-left corner.
pub fn keys_origin(anchor: Anchor, size: (f32, f32), frame: (f32, f32)) -> (f32, f32) {
    let margin = frame.1 * 0.04;
    let centre_x = (frame.0 - size.0) / 2.0;
    let bottom = frame.1 - margin - size.1;
    match anchor {
        Anchor::Bottom => (centre_x, bottom),
        Anchor::BottomLeft => (margin, bottom),
        Anchor::BottomRight => (frame.0 - margin - size.0, bottom),
        Anchor::Top => (centre_x, margin),
    }
}

/// MP4 bitrate for an export of `size` at `fps`.
pub fn export_bitrate(size: (u32, u32), fps: u32, preset: ExportPreset) -> u32 {
    let pixels = u64::from(size.0) * u64::from(size.1) * u64::from(fps.max(1));
    // About 0.1 bit per pixel per frame for screen content (0.05 for small files).
    let bits = if preset.is_small() {
        pixels / 20
    } else {
        pixels / 10
    };
    u32::try_from(bits.clamp(1_000_000, 60_000_000)).unwrap_or(60_000_000)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::float_cmp)] // exact values are expected

    use super::*;

    #[test]
    fn crops_are_kept_inside_the_video() {
        let c = crop_of(
            (100, 80),
            Some(CropRect {
                x: 90,
                y: 0,
                w: 50,
                h: 2,
            }),
        );
        assert_eq!(
            c,
            CropRect {
                x: 84,
                y: 0,
                w: 16,
                h: 16
            }
        );
        assert_eq!(crop_of((100, 80), None).w, 100);
    }

    #[test]
    fn padding_grows_the_canvas() {
        let frame = FrameSettings {
            padding: 20,
            ..FrameSettings::default()
        };
        assert_eq!(canvas_size((1280, 720), &frame), (1320, 760));
    }

    #[test]
    fn presets_scale_down_but_never_up() {
        assert_eq!(output_size((3840, 2160), ExportPreset::P1080), (1920, 1080));
        assert_eq!(output_size((1280, 720), ExportPreset::P1080), (1280, 720));
        assert_eq!(
            output_size((1001, 701), ExportPreset::Original),
            (1002, 702)
        );
        assert_eq!(output_size((1920, 1080), ExportPreset::Small), (854, 480));
    }

    #[test]
    fn fitting_letterboxes() {
        let (scale, offset) = fit((200.0, 100.0), (100.0, 100.0));
        assert!((scale - 0.5).abs() < f32::EPSILON);
        assert_eq!(offset, (0.0, 25.0));
    }

    #[test]
    fn the_bubble_stays_inside() {
        assert_eq!(
            webcam_box((1900, -5), 200, true, (1920, 1080)),
            [1720.0, 0.0, 200.0, 200.0]
        );
        let wide = webcam_box((0, 0), 300, false, (1920, 1080));
        assert!((wide[2] - 400.0).abs() < f32::EPSILON);
    }

    #[test]
    fn keys_sit_at_their_anchor() {
        let frame = (1000.0, 500.0);
        assert_eq!(
            keys_origin(Anchor::Bottom, (100.0, 40.0), frame),
            (450.0, 440.0)
        );
        assert_eq!(
            keys_origin(Anchor::Top, (100.0, 40.0), frame),
            (450.0, 20.0)
        );
        assert_eq!(
            keys_origin(Anchor::BottomLeft, (100.0, 40.0), frame).0,
            20.0
        );
    }

    #[test]
    fn small_files_get_half_the_bitrate() {
        let normal = export_bitrate((1920, 1080), 30, ExportPreset::Original);
        let small = export_bitrate((1920, 1080), 30, ExportPreset::Small);
        assert!(small < normal);
        assert!(export_bitrate((2, 2), 1, ExportPreset::Original) >= 1_000_000);
    }
}
