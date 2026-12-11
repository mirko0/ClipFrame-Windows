//! How annotations look: colour, stroke, arrowheads, corners, shadow and text treatment.

use serde::{Deserialize, Serialize};

/// A straight-alpha colour; alpha is the annotation's opacity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rgba {
    /// Red.
    pub r: u8,
    /// Green.
    pub g: u8,
    /// Blue.
    pub b: u8,
    /// Opacity.
    pub a: u8,
}

impl Rgba {
    /// Creates a colour.
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// The same colour with opacity `a`.
    #[must_use]
    pub const fn with_alpha(self, a: u8) -> Self {
        Self { a, ..self }
    }

    /// Whether two colours are the same hue, ignoring opacity.
    pub const fn same_rgb(self, other: Self) -> bool {
        self.r == other.r && self.g == other.g && self.b == other.b
    }

    /// Whether dark ink reads better on this colour than white.
    pub fn is_light(self) -> bool {
        let luma =
            0.299 * f32::from(self.r) + 0.587 * f32::from(self.g) + 0.114 * f32::from(self.b);
        luma > 150.0
    }
}

/// Stroke pattern.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Dash {
    /// Continuous.
    #[default]
    Solid,
    /// Long dashes.
    Dashed,
    /// Dots.
    Dotted,
}

impl Dash {
    /// The next pattern (for a toggle button).
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Solid => Self::Dashed,
            Self::Dashed => Self::Dotted,
            Self::Dotted => Self::Solid,
        }
    }
}

/// The ends of an arrow.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArrowHead {
    /// A filled triangle at the tip.
    #[default]
    Filled,
    /// Two strokes at the tip.
    Open,
    /// Filled heads at both ends.
    Double,
    /// No head (a plain line).
    None,
}

/// How text stands out from the image under it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextLook {
    /// Coloured letters only.
    #[default]
    Plain,
    /// Coloured letters with a contrasting outline.
    Outline,
    /// Letters on a box filled with the colour (a callout).
    Box,
}

/// How an annotation is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Style {
    /// Stroke (and fill) colour.
    pub color: Rgba,
    /// Stroke width in image pixels.
    pub width: f32,
    /// Stroke pattern.
    pub dash: Dash,
    /// Rectangles and ellipses are filled instead of outlined.
    pub filled: bool,
    /// Arrow ends.
    pub head: ArrowHead,
    /// Corner radius of rectangles, in image pixels.
    pub radius: f32,
    /// A soft shadow under the mark, lifting it off the image.
    pub shadow: bool,
    /// Text treatment.
    pub text: TextLook,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            color: Rgba::new(0xE5, 0x39, 0x35, 0xFF),
            width: 4.0,
            dash: Dash::Solid,
            filled: false,
            head: ArrowHead::Filled,
            radius: 0.0,
            shadow: false,
            text: TextLook::Plain,
        }
    }
}

/// Thinnest and thickest strokes.
pub const WIDTH_RANGE: (f32, f32) = (1.0, 24.0);
/// Largest corner radius.
pub const MAX_RADIUS: f32 = 48.0;

impl Style {
    /// Default size of new text for this style (grows with the stroke width).
    pub fn text_size(&self) -> f32 {
        12.0 + self.width * 4.0
    }

    /// Radius of a step-counter badge.
    pub fn step_radius(&self) -> f32 {
        10.0 + self.width * 2.0
    }

    /// Length of an arrow head.
    pub fn arrow_head(&self) -> f32 {
        8.0 + self.width * 3.0
    }

    /// Width of a highlighter stroke.
    pub fn highlight_width(&self) -> f32 {
        8.0 + self.width * 4.0
    }

    /// Standard deviation of a blur.
    pub fn blur_sigma(&self) -> f32 {
        4.0 + self.width * 2.0
    }

    /// Edge length of a pixelation block, in whole pixels.
    pub fn pixel_block(&self) -> f32 {
        (6.0 + self.width * 2.5).round()
    }

    /// The same style with values kept in their allowed ranges.
    #[must_use]
    pub fn clamped(self) -> Self {
        Self {
            width: self.width.clamp(WIDTH_RANGE.0, WIDTH_RANGE.1),
            radius: self.radius.clamp(0.0, MAX_RADIUS),
            ..self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dash_cycles() {
        assert_eq!(Dash::Solid.next().next().next(), Dash::Solid);
    }

    #[test]
    fn old_saved_styles_load_with_new_fields_defaulted() {
        let json =
            r#"{"color":{"r":1,"g":2,"b":3,"a":255},"width":2.0,"dash":"Solid","filled":false}"#;
        let style: Style = serde_json::from_str(json).unwrap_or_default();
        assert_eq!(style.head, ArrowHead::Filled);
        assert!((style.width - 2.0).abs() < f32::EPSILON);
        assert!(!style.shadow);
    }

    #[test]
    fn values_are_clamped_and_light_colours_detected() {
        let wild = Style {
            width: 400.0,
            radius: -3.0,
            ..Style::default()
        }
        .clamped();
        assert!((wild.width - WIDTH_RANGE.1).abs() < f32::EPSILON);
        assert!(wild.radius.abs() < f32::EPSILON);
        assert!(Rgba::new(0xFD, 0xD8, 0x35, 255).is_light());
        assert!(!Rgba::new(0x10, 0x10, 0x10, 255).is_light());
    }
}
