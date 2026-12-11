//! The colours of the two looks (Floating Islands and Studio Dock), shared by the editor,
//! the capture bar and Settings. The editor's layouts live in `editor::dock` and
//! `editor::rail`; everything else is shared.

use cf_core::config::Look;
use cf_render::Color;

/// Colours of one look.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    /// Behind the image.
    pub canvas: Color,
    /// Bars (Studio) or islands (Islands).
    pub surface: Color,
    /// Preset chips and other boxes on a surface.
    pub raised: Color,
    /// Dividers and borders.
    pub line: Color,
    /// Icons and text.
    pub ink: Color,
    /// Secondary text.
    pub muted: Color,
    /// Under a hovered button.
    pub hover: Color,
    /// Under the current tool, and its icon.
    pub active: Color,
    pub active_ink: Color,
    /// Under an open option (colour, style), and its icon.
    pub soft: Color,
    pub soft_ink: Color,
    /// The main action (Copy), sliders, switches and handles.
    pub accent: Color,
    pub accent_ink: Color,
    /// Tooltips and the "Copied" note.
    pub tip: Color,
    pub tip_ink: Color,
    /// The tick of a done action.
    pub ok: Color,
    /// Under the islands; transparent for Studio.
    pub shadow: Color,
    /// Rounding of surfaces at 100 %.
    pub radius: f32,
}

impl Palette {
    /// The colours of `look`.
    pub const fn of(look: Look) -> Self {
        match look {
            Look::Islands => ISLANDS,
            Look::Studio => STUDIO,
        }
    }
}

const fn rgb(hex: u32) -> Color {
    rgba(hex, 0xFF)
}

#[allow(clippy::cast_possible_truncation)] // masked bytes
const fn rgba(hex: u32, alpha: u8) -> Color {
    Color::rgba8((hex >> 16) as u8, (hex >> 8) as u8, hex as u8, alpha)
}

#[allow(clippy::unreadable_literal)] // colours as written in the design: 0xRRGGBB
const ISLANDS: Palette = Palette {
    canvas: rgb(0xEEF0F5),
    surface: rgb(0xFFFFFF),
    raised: rgb(0xF1F2F6),
    line: rgb(0xE3E5EC),
    ink: rgb(0x2A2D36),
    muted: rgb(0x5A6070),
    hover: rgb(0xF1F2F6),
    active: rgb(0x5B4BFF),
    active_ink: rgb(0xFFFFFF),
    soft: rgb(0xEEEBFF),
    soft_ink: rgb(0x4636E0),
    accent: rgb(0x5B4BFF),
    accent_ink: rgb(0xFFFFFF),
    tip: rgb(0x15171C),
    tip_ink: rgb(0xFFFFFF),
    ok: rgb(0x3DD68C),
    shadow: rgba(0x15171C, 0x14),
    radius: 16.0,
};

#[allow(clippy::unreadable_literal)]
const STUDIO: Palette = Palette {
    canvas: rgb(0x0B0B0D),
    surface: rgb(0x18181B),
    raised: rgb(0x222226),
    line: rgb(0x2E2E33),
    ink: rgb(0xD4D4D8),
    muted: rgb(0xA1A1AA),
    hover: rgb(0x27272A),
    active: rgba(0xFF8A3D, 0x29),
    active_ink: rgb(0xFF8A3D),
    soft: rgba(0xFF8A3D, 0x29),
    soft_ink: rgb(0xFF8A3D),
    accent: rgb(0xFF8A3D),
    accent_ink: rgb(0x111113),
    tip: rgb(0x27272A),
    tip_ink: rgb(0xFAFAFA),
    ok: rgb(0x4CC38A),
    shadow: rgba(0, 0),
    radius: 0.0,
};
