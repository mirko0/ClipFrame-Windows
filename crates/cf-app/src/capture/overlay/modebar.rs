//! The mode bar at the bottom centre of the overlay, in groups of tiles (icon and short
//! name): Screenshot or Record, the capture modes, the magnifier, and while recording the
//! sound and frame-rate switches. Hovering a tile shows its key; clicking it does what its
//! key does. Both looks share the layout and differ only in colour (light island or dark
//! dock).
//!
//! Layout uses fixed sizes (no text measuring), so hit-testing works without a canvas.
//! Coordinates are the window's physical pixels; `s` is the monitor's UI scale.

use cf_core::capture_mode::CaptureMode;
use cf_core::config::{FrameRate, Look};
use cf_core::icon::Icon;
use cf_render::{Canvas, Color, RectF, Stroke};

use super::RecordChoices;
use super::keys::Command;
use crate::skin::Palette;

const TILE_W: f32 = 72.0;
const TILE_H: f32 = 54.0;
const GAP: f32 = 2.0;
const PAD: f32 = 6.0;
const BOTTOM: f32 = 28.0;
const KEYCAP: f32 = 18.0;
/// Extra space between groups of tiles.
const GROUP_GAP: f32 = 14.0;
/// The Record tile while recording is chosen.
const RECORD_RED: Color = Color::rgba8(220, 48, 48, 255);

/// One tile: its key (empty: none), short name, what a click does, and icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Item {
    pub key: &'static str,
    pub label: &'static str,
    pub command: Command,
    pub icon: Icon,
}

const fn item(key: &'static str, label: &'static str, command: Command, icon: Icon) -> Item {
    Item {
        key,
        label,
        command,
        icon,
    }
}

const KIND: [Item; 2] = [
    item("S", "Screenshot", Command::SetRecord(false), Icon::Camera),
    item("V", "Record", Command::SetRecord(true), Icon::Record),
];

const MODES: [Item; 6] = [
    item(
        "F",
        "Free",
        Command::SetMode(CaptureMode::FreeSelect),
        Icon::Lasso,
    ),
    item(
        "R",
        "Rectangle",
        Command::SetMode(CaptureMode::Rectangle),
        Icon::Screenshot,
    ),
    item(
        "W",
        "Window",
        Command::SetMode(CaptureMode::Window),
        Icon::Window,
    ),
    item(
        "E",
        "UI element",
        Command::SetMode(CaptureMode::Element),
        Icon::Element,
    ),
    item(
        "C",
        "Web page",
        Command::SetMode(CaptureMode::BrowserContent),
        Icon::Page,
    ),
    item(
        "M",
        "Monitor",
        Command::SetMode(CaptureMode::Monitor),
        Icon::Monitor,
    ),
];

/// A recording covers one monitor, so "All screens" is for screenshots only.
const ALL_SCREENS: Item = item("A", "All screens", Command::CaptureAll, Icon::AllScreens);

const LOUPE: Item = item("Z", "Magnifier", Command::ToggleLoupe, Icon::Loupe);

const RECORDING: [Item; 3] = [
    item("P", "PC sound", Command::ToggleSystemAudio, Icon::Sound),
    item("I", "Microphone", Command::ToggleMicrophone, Icon::Mic),
    item("", "Frame rate", Command::ToggleFrameRate, Icon::Fps60),
];

/// The tiles in groups, left to right.
fn groups(record: bool) -> Vec<Vec<Item>> {
    let mut modes = MODES.to_vec();
    if !record {
        modes.push(ALL_SCREENS);
    }
    let mut out = vec![KIND.to_vec(), modes, vec![LOUPE]];
    if record {
        out.push(RECORDING.to_vec());
    }
    out
}

/// Every tile, left to right; button `n` of [`layout`] is tile `n` here.
pub fn items(record: bool) -> Vec<Item> {
    groups(record).concat()
}

/// What the bar shows.
pub struct BarLook<'a> {
    pub mode: CaptureMode,
    pub loupe_on: bool,
    /// Recording instead of taking a screenshot.
    pub record: bool,
    pub choices: RecordChoices,
    /// The pointer in window pixels.
    pub pointer: Option<(f32, f32)>,
    /// What to do now, shown above the bar.
    pub note: &'a str,
    pub look: Look,
}

/// The bar's panel and its buttons on a `screen`-sized window.
pub fn layout(screen: (f32, f32), s: f32, record: bool) -> (RectF, Vec<RectF>) {
    let mut x = PAD;
    let mut lefts = Vec::new();
    for (index, group) in groups(record).iter().enumerate() {
        if index > 0 {
            x += GAP + GROUP_GAP;
        }
        for n in 0..group.len() {
            if n > 0 {
                x += GAP;
            }
            lefts.push(x);
            x += TILE_W;
        }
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
    /// On button `n` of [`items`].
    Button(usize),
    /// On the bar, between buttons (a click there does nothing).
    Panel,
}

/// Whether `p` is on the bar, and on which button (clicks there never start a selection).
pub fn spot(screen: (f32, f32), s: f32, record: bool, p: (f32, f32)) -> Option<Spot> {
    let (panel, buttons) = layout(screen, s, record);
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

/// Whether `item` shows as on.
fn is_on(item: &Item, look: &BarLook<'_>) -> bool {
    match item.command {
        Command::SetMode(mode) => mode == look.mode,
        Command::SetRecord(record) => record == look.record,
        Command::ToggleLoupe => look.loupe_on,
        Command::ToggleSystemAudio => look.choices.system_audio,
        Command::ToggleMicrophone => look.choices.microphone,
        _ => false,
    }
}

/// `item` as it looks now: switched-off sound shows crossed out, the frame rate its value.
fn shown(item: Item, choices: RecordChoices) -> Item {
    match item.command {
        Command::ToggleSystemAudio if !choices.system_audio => Item {
            icon: Icon::SoundOff,
            ..item
        },
        Command::ToggleMicrophone if !choices.microphone => Item {
            icon: Icon::MicOff,
            ..item
        },
        Command::ToggleFrameRate => match choices.frame_rate {
            FrameRate::Thirty => Item {
                label: "30 fps",
                icon: Icon::Fps30,
                ..item
            },
            FrameRate::Sixty => Item {
                label: "60 fps",
                icon: Icon::Fps60,
                ..item
            },
        },
        _ => item,
    }
}

/// Draws the bar; `note` (what to do now) goes in a pill above it.
pub fn paint(canvas: &Canvas<'_>, s: f32, look: &BarLook<'_>) {
    let palette = Palette::of(look.look);
    let screen = canvas.size();
    let (panel, buttons) = layout(screen, s, look.record);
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
    let hover = look
        .pointer
        .and_then(|p| buttons.iter().position(|r| inside(*r, p)));
    for (index, (item, rect)) in items(look.record).iter().zip(&buttons).enumerate() {
        let state = (is_on(item, look), hover == Some(index));
        tile(
            canvas,
            *rect,
            &shown(*item, look.choices),
            state,
            (&palette, s),
        );
    }
    paint_note(canvas, panel, look.note, (&palette, s));
}

/// What to do now, in a pill above the bar.
fn paint_note(canvas: &Canvas<'_>, panel: RectF, note: &str, (palette, s): (&Palette, f32)) {
    let Some(block) = canvas.text(note).filter(|_| !note.is_empty()) else {
        return;
    };
    let (pad_x, pad_y) = (12.0 * s, 6.0 * s);
    let size = (block.width + 2.0 * pad_x, block.height + 2.0 * pad_y);
    let at = RectF::new(
        (canvas.size().0 - size.0) / 2.0,
        panel.y - 10.0 * s - size.1,
        size.0,
        size.1,
    );
    canvas.fill_rounded(at, size.1 / 2.0, palette.tip);
    canvas.draw_text(&block, at.x + pad_x, at.y + pad_y, palette.tip_ink);
}

/// One tile: background for its state, icon over its name, and its key while hovered.
fn tile(
    canvas: &Canvas<'_>,
    rect: RectF,
    item: &Item,
    (active, hovered): (bool, bool),
    (palette, s): (&Palette, f32),
) {
    let record = item.command == Command::SetRecord(true);
    let (fill, ink) = match (active, hovered) {
        (true, _) if record => (Some(RECORD_RED), Color::rgba8(255, 255, 255, 255)),
        (true, _) => (Some(palette.active), palette.active_ink),
        (false, true) => (Some(palette.hover), palette.ink),
        _ => (None, palette.ink),
    };
    if let Some(fill) = fill {
        canvas.fill_rounded(rect, 12.0 * s, fill);
    }
    let size = 20.0 * s;
    let glyph = RectF::new(rect.x + (rect.w - size) / 2.0, rect.y + 8.0 * s, size, size);
    canvas.fill_icon(item.icon, active, glyph, ink);
    if let Some(block) = canvas.text_sized(item.label, 11.0 * s, false) {
        let x = rect.x + (rect.w - block.width) / 2.0;
        canvas.draw_text(&block, x, rect.bottom() - block.height - 6.0 * s, ink);
    }
    if hovered && !item.key.is_empty() {
        keycap(canvas, rect, item.key, (palette, s));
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
        for record in [false, true] {
            let (panel, buttons) = layout(screen, 1.0, record);
            assert!((panel.x + panel.w / 2.0 - 960.0).abs() <= 1.0, "centred");
            assert!(panel.bottom() < 1080.0 && panel.y > 900.0, "at the bottom");
            assert_eq!(buttons.len(), items(record).len());
            for (i, r) in buttons.iter().enumerate() {
                assert_eq!(
                    spot(screen, 1.0, record, (r.x + 2.0, r.y + 2.0)),
                    Some(Spot::Button(i))
                );
            }
            assert_eq!(
                spot(screen, 1.0, record, (panel.x + 1.0, panel.y + 1.0)),
                Some(Spot::Panel)
            );
            assert_eq!(spot(screen, 1.0, record, (10.0, 10.0)), None);
            // Fits a 1920-pixel-wide screen at 150 % and a 1366-pixel one at 100 %.
            assert!(layout((1920.0, 1080.0), 1.5, record).0.w <= 1920.0);
            assert!(layout((1366.0, 768.0), 1.0, record).0.w <= 1366.0);
        }
    }

    #[test]
    fn groups_are_set_apart() {
        let (_, buttons) = layout((1920.0, 1080.0), 1.0, true);
        let all = items(true);
        let loupe = all.iter().position(|i| i.command == Command::ToggleLoupe);
        let loupe = loupe.expect("the magnifier has a tile");
        assert!(buttons[loupe].x - buttons[loupe - 1].right() > GAP);
        assert!(
            (buttons[1].x - buttons[0].right() - GAP).abs() < 0.01,
            "same group"
        );
    }

    #[test]
    fn recording_shows_its_switches_and_drops_all_screens() {
        let shot = items(false);
        let record = items(true);
        let has = |list: &[Item], c: Command| list.iter().any(|i| i.command == c);
        assert!(has(&shot, Command::CaptureAll));
        assert!(!has(&record, Command::CaptureAll));
        for c in [
            Command::ToggleSystemAudio,
            Command::ToggleMicrophone,
            Command::ToggleFrameRate,
        ] {
            assert!(has(&record, c) && !has(&shot, c));
        }
        for list in [&shot, &record] {
            assert!(has(list, Command::SetRecord(false)) && has(list, Command::SetRecord(true)));
        }
    }

    #[test]
    fn switches_show_their_state() {
        let off = RecordChoices {
            system_audio: false,
            microphone: false,
            frame_rate: FrameRate::Thirty,
        };
        let icons: Vec<Icon> = RECORDING.iter().map(|i| shown(*i, off).icon).collect();
        assert_eq!(icons, [Icon::SoundOff, Icon::MicOff, Icon::Fps30]);
        assert_eq!(shown(RECORDING[2], off).label, "30 fps");
    }

    /// Renders the bar for screenshots and for recording, in both looks, to PNGs in
    /// `CF_MODEBAR_PREVIEW` (a folder).
    #[test]
    #[ignore = "needs a GPU; writes preview images"]
    fn render_previews() {
        let Ok(dir) = std::env::var("CF_MODEBAR_PREVIEW") else {
            return;
        };
        let gpu = cf_render::Gpu::new().unwrap();
        let (s, size) = (1.5, (1600_u32, 230_u32));
        let choices = RecordChoices {
            system_audio: true,
            microphone: false,
            frame_rate: FrameRate::Sixty,
        };
        let draw = |bar: &BarLook<'_>| {
            let image = cf_render::render_to_image(&gpu, size, |canvas| {
                canvas.clear(Color::rgba8(90, 110, 130, 255));
                paint(canvas, s, bar);
            });
            cf_core::encode::png(&image.unwrap()).unwrap()
        };
        let looks = Look::ALL.into_iter().flat_map(|l| [(l, false), (l, true)]);
        for (look, record) in looks {
            let bar = BarLook {
                mode: CaptureMode::Rectangle,
                loupe_on: false,
                record,
                choices,
                pointer: None,
                note: "Drag to select · Esc cancel",
                look,
            };
            let path = format!("{dir}/modebar-{look:?}-record-{record}.png");
            std::fs::write(path, draw(&bar)).unwrap();
        }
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
            for record in [false, true] {
                assert!(
                    items(record)
                        .iter()
                        .any(|i| i.command == Command::SetMode(mode))
                );
            }
        }
    }
}
