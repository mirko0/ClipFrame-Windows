//! The mode bar at the bottom centre of the overlay: one tile per capture mode (icon and
//! short name), then the magnifier toggle. Hovering a tile shows its key; clicking it does
//! what its key does. Both looks share the layout and differ only in colour (light island
//! or dark dock).
//!
//! Layout uses fixed sizes (no text measuring), so hit-testing works without a canvas.
//! Coordinates are the window's physical pixels; `s` is the monitor's UI scale.

use cf_core::capture_mode::CaptureMode;
use cf_core::config::Look;
use cf_core::icon::Icon;
use cf_render::{Canvas, Color, RectF, Stroke};

use super::keys::Command;
use crate::skin::Palette;

const TILE_W: f32 = 72.0;
const TILE_H: f32 = 54.0;
const GAP: f32 = 2.0;
const PAD: f32 = 6.0;
const BOTTOM: f32 = 28.0;
const KEYCAP: f32 = 18.0;
/// Extra space before the toggles that follow the modes.
const GROUP_GAP: f32 = 14.0;

/// The tiles, left to right: key, short name, what a click does, and icon.
pub const ITEMS: [(&str, &str, Command, Icon); 8] = [
    (
        "F",
        "Free",
        Command::SetMode(CaptureMode::FreeSelect),
        Icon::Lasso,
    ),
    (
        "R",
        "Rectangle",
        Command::SetMode(CaptureMode::Rectangle),
        Icon::Screenshot,
    ),
    (
        "W",
        "Window",
        Command::SetMode(CaptureMode::Window),
        Icon::Window,
    ),
    (
        "E",
        "UI element",
        Command::SetMode(CaptureMode::Element),
        Icon::Element,
    ),
    (
        "C",
        "Web page",
        Command::SetMode(CaptureMode::BrowserContent),
        Icon::Page,
    ),
    (
        "M",
        "Monitor",
        Command::SetMode(CaptureMode::Monitor),
        Icon::Monitor,
    ),
    ("A", "All screens", Command::CaptureAll, Icon::AllScreens),
    ("Z", "Magnifier", Command::ToggleLoupe, Icon::Loupe),
];

/// Whether a gap separates item `index` from the one before it.
fn starts_group(index: usize) -> bool {
    matches!(ITEMS.get(index), Some((.., Command::ToggleLoupe, _)))
}

/// What the bar shows.
pub struct BarLook<'a> {
    pub mode: CaptureMode,
    pub loupe_on: bool,
    /// The pointer in window pixels.
    pub pointer: Option<(f32, f32)>,
    /// What to do now, shown above the bar.
    pub note: &'a str,
    pub look: Look,
}

/// The bar's panel and its buttons on a `screen`-sized window.
pub fn layout(screen: (f32, f32), s: f32) -> (RectF, Vec<RectF>) {
    let mut x = PAD;
    let mut lefts = Vec::with_capacity(ITEMS.len());
    for index in 0..ITEMS.len() {
        if index > 0 {
            x += GAP + if starts_group(index) { GROUP_GAP } else { 0.0 };
        }
        lefts.push(x);
        x += TILE_W;
    }
    let width = (x + PAD) * s;
    let height = (PAD * 2.0 + TILE_H) * s;
    let panel = RectF::new(
        ((screen.0 - width) / 2.0).round(),
        (screen.1 - BOTTOM * s - height).round(),
        width.round(),
        height.round(),
    );
    let buttons = lefts
        .into_iter()
        .map(|left| {
            RectF::new(
                panel.x + left * s,
                panel.y + PAD * s,
                TILE_W * s,
                TILE_H * s,
            )
        })
        .collect();
    (panel, buttons)
}

fn inside(r: RectF, (x, y): (f32, f32)) -> bool {
    x >= r.x && x < r.right() && y >= r.y && y < r.bottom()
}

/// Where on the bar a point is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spot {
    /// On button `n` of [`ITEMS`].
    Button(usize),
    /// On the bar, between buttons (a click there does nothing).
    Panel,
}

/// Whether `p` is on the bar, and on which button (clicks there never start a selection).
pub fn spot(screen: (f32, f32), s: f32, p: (f32, f32)) -> Option<Spot> {
    let (panel, buttons) = layout(screen, s);
    if !inside(panel, p) {
        return None;
    }
    Some(
        buttons
            .iter()
            .position(|r| inside(*r, p))
            .map_or(Spot::Panel, Spot::Button),
    )
}

/// The button under `p`, by index into [`ITEMS`].
pub fn hit(screen: (f32, f32), s: f32, p: (f32, f32)) -> Option<usize> {
    layout(screen, s).1.iter().position(|r| inside(*r, p))
}

/// Draws the bar; `note` (what to do now) goes in a pill above it.
pub fn paint(canvas: &Canvas<'_>, s: f32, look: &BarLook<'_>) {
    let palette = Palette::of(look.look);
    let screen = canvas.size();
    let (panel, buttons) = layout(screen, s);
    let radius = if look.look == Look::Islands {
        16.0
    } else {
        10.0
    } * s;
    canvas.fill_rounded(
        panel,
        radius,
        Color {
            a: 0.96,
            ..palette.surface
        },
    );
    canvas.stroke_rounded(panel, radius, &line(palette.line, s));
    let hover = look.pointer.and_then(|p| hit(screen, s, p));
    for (index, (item, rect)) in ITEMS.iter().zip(&buttons).enumerate() {
        let active = item.2 == Command::SetMode(look.mode)
            || (item.2 == Command::ToggleLoupe && look.loupe_on);
        let state = (active, hover == Some(index));
        tile(canvas, *rect, item, state, (&palette, s));
    }
    let note = look.note;
    if let Some(block) = canvas.text(note).filter(|_| !note.is_empty()) {
        let (pad_x, pad_y) = (12.0 * s, 6.0 * s);
        let size = (block.width + 2.0 * pad_x, block.height + 2.0 * pad_y);
        let at = RectF::new(
            (screen.0 - size.0) / 2.0,
            panel.y - 10.0 * s - size.1,
            size.0,
            size.1,
        );
        canvas.fill_rounded(at, size.1 / 2.0, palette.tip);
        canvas.draw_text(&block, at.x + pad_x, at.y + pad_y, palette.tip_ink);
    }
}

/// One tile: background for its state, icon over its name, and its key while hovered.
fn tile(
    canvas: &Canvas<'_>,
    rect: RectF,
    &(letter, label, _, icon): &(&str, &str, Command, Icon),
    (active, hovered): (bool, bool),
    (palette, s): (&Palette, f32),
) {
    let (fill, ink) = match (active, hovered) {
        (true, _) => (Some(palette.active), palette.active_ink),
        (false, true) => (Some(palette.hover), palette.ink),
        _ => (None, palette.ink),
    };
    if let Some(fill) = fill {
        canvas.fill_rounded(rect, 12.0 * s, fill);
    }
    let size = 20.0 * s;
    let glyph = RectF::new(rect.x + (rect.w - size) / 2.0, rect.y + 8.0 * s, size, size);
    canvas.fill_icon(icon, active, glyph, ink);
    if let Some(block) = canvas.text_sized(label, 11.0 * s, false) {
        let x = rect.x + (rect.w - block.width) / 2.0;
        canvas.draw_text(&block, x, rect.bottom() - block.height - 6.0 * s, ink);
    }
    if hovered {
        keycap(canvas, rect, letter, (palette, s));
    }
}

/// The tile's key in a small cap at its top-right corner.
fn keycap(canvas: &Canvas<'_>, rect: RectF, letter: &str, (palette, s): (&Palette, f32)) {
    let side = KEYCAP * s;
    let cap = RectF::new(
        (rect.right() - side - 3.0 * s).round(),
        (rect.y + 3.0 * s).round(),
        side.round(),
        side.round(),
    );
    canvas.fill_rounded(cap, 4.0 * s, palette.ink);
    if let Some(block) = canvas.text_sized(letter, 10.5 * s, true) {
        let x = cap.x + (cap.w - block.width) / 2.0;
        let y = cap.y + (cap.h - block.height) / 2.0;
        canvas.draw_text(&block, x, y, palette.surface);
    }
}

fn line(color: Color, s: f32) -> Stroke {
    Stroke {
        width: s.max(1.0),
        color,
        dash: cf_render::LineDash::Solid,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_sits_at_the_bottom_centre_and_buttons_are_hit() {
        let screen = (1920.0, 1080.0);
        let (panel, buttons) = layout(screen, 1.0);
        assert!((panel.x + panel.w / 2.0 - 960.0).abs() <= 1.0, "centred");
        assert!(panel.bottom() < 1080.0 && panel.y > 900.0, "at the bottom");
        assert_eq!(buttons.len(), ITEMS.len());
        for (i, r) in buttons.iter().enumerate() {
            assert_eq!(hit(screen, 1.0, (r.x + 2.0, r.y + 2.0)), Some(i));
        }
        assert_eq!(hit(screen, 1.0, (10.0, 10.0)), None);
        assert_eq!(
            spot(screen, 1.0, (panel.x + 1.0, panel.y + 1.0)),
            Some(Spot::Panel)
        );
        let first = buttons[0];
        assert_eq!(
            spot(screen, 1.0, (first.x + 1.0, first.y + 1.0)),
            Some(Spot::Button(0))
        );
        assert_eq!(spot(screen, 1.0, (10.0, 10.0)), None);
        // Fits a 1920-pixel-wide screen at 150 % and a 1366-pixel one at 100 %.
        assert!(layout((1920.0, 1080.0), 1.5).0.w <= 1920.0);
        assert!(layout((1366.0, 768.0), 1.0).0.w <= 1366.0);
        let magnifier = buttons[ITEMS.len() - 1];
        assert!(
            magnifier.x - buttons[ITEMS.len() - 2].right() > GAP,
            "set apart"
        );
    }

    #[test]
    fn every_mode_key_has_a_button() {
        for mode in [
            CaptureMode::FreeSelect,
            CaptureMode::Rectangle,
            CaptureMode::Window,
            CaptureMode::Element,
            CaptureMode::BrowserContent,
            CaptureMode::Monitor,
        ] {
            assert!(
                ITEMS
                    .iter()
                    .any(|(_, _, c, _)| *c == Command::SetMode(mode))
            );
        }
    }
}
