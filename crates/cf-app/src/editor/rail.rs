//! Studio Dock: a dark workspace that never wraps its controls. Tools stand in a rail on
//! the left; a strip along the top shows the tool's name, its options, undo and the output
//! actions; presets sit in a strip under it and a status bar runs along the bottom.

use cf_core::annotate::Tool;
use cf_core::config::Look;
use cf_render::RectF;

use super::presetbar;
use super::toolbar::{
    Button, COPY, EXTRAS, HISTORY, Item, Kind, Layout, SAVE, TOOLS, options, tool_item,
};

/// Rail column width at 100 % (one column of buttons with its padding).
const COLUMN: f32 = 44.0;
/// Padding of the rail around its columns.
const RAIL_PAD: f32 = 8.0;
const STRIP: f32 = 46.0;
const STATUS: f32 = 28.0;
const BUTTON_W: f32 = 36.0;
const BUTTON_H: f32 = 34.0;
const GAP: f32 = 2.0;
const GROUP_GAP: f32 = 13.0;
/// Room for the tool's name in the top strip.
const TITLE: f32 = 96.0;
/// Width of Save and Copy.
const WIDE: f32 = 80.0;
/// The space left of the preset chips, for the "Presets" label.
const LABEL: f32 = 78.0;
const ZOOM_W: f32 = 64.0;
/// Space between the strip's edges and its buttons.
const INSET: f32 = 14.0;

/// Lays out Studio Dock for a `window` at scale `s`.
pub fn layout(s: f32, (width, height): (f32, f32), tool: Tool) -> Layout {
    let mut out = Layout::new(Look::Studio);
    let bottom = height - STATUS * s;
    let rail = rail(&mut out, s, bottom);
    strip(&mut out, s, (rail, width), tool);
    let shelf = RectF::new(rail, STRIP * s, width - rail, presetbar::HEIGHT * s);
    out.surfaces.push(shelf);
    out.shelf = Some(shelf);
    if presetbar::shown(tool) {
        let x = rail + LABEL * s;
        out.presets = Some(RectF::new(
            x,
            shelf.y,
            (width - x - INSET * s).max(0.0),
            shelf.h,
        ));
    }
    out.status = RectF::new(0.0, bottom, width, STATUS * s);
    out.surfaces.push(out.status);
    out.zoom = RectF::new(width - ZOOM_W * s, bottom, ZOOM_W * s, STATUS * s);
    let top = shelf.bottom();
    out.image = RectF::new(rail, top, width - rail, (bottom - top).max(1.0));
    out
}

/// The tool rail down the left, in as many columns as its height needs; returns its width.
fn rail(out: &mut Layout, s: f32, bottom: f32) -> f32 {
    let room = bottom - 2.0 * RAIL_PAD * s;
    let columns = columns(s, room);
    #[allow(clippy::cast_precision_loss)] // one or two columns
    let width = columns.len() as f32 * COLUMN * s + RAIL_PAD * s;
    out.surfaces.push(RectF::new(0.0, 0.0, width, bottom));
    for (index, groups) in columns.iter().enumerate() {
        #[allow(clippy::cast_precision_loss)]
        let x = RAIL_PAD * s + index as f32 * COLUMN * s;
        let mut y = RAIL_PAD * s;
        for (n, &group) in groups.iter().enumerate() {
            if n > 0 {
                let line = RectF::new(x + 7.0 * s, y - GROUP_GAP * s / 2.0, 22.0 * s, s.max(1.0));
                out.dividers.push(line);
            }
            for item in TOOLS[group] {
                let rect = RectF::new(x, y, BUTTON_W * s, BUTTON_H * s);
                out.buttons
                    .push(Button::new(rect, tool_item(item), Kind::Icon));
                y += (BUTTON_H + GAP) * s;
            }
            y += (GROUP_GAP - GAP) * s;
        }
    }
    width
}

/// Tool groups by column, filling each column down to `room`.
fn columns(s: f32, room: f32) -> Vec<Vec<usize>> {
    let mut columns: Vec<(Vec<usize>, f32)> = Vec::new();
    for (index, group) in TOOLS.iter().enumerate() {
        #[allow(clippy::cast_precision_loss)] // a few tools
        let tall = group.len() as f32 * (BUTTON_H + GAP) * s - GAP * s;
        match columns.last_mut() {
            Some((groups, used)) if *used + GROUP_GAP * s + tall <= room => {
                groups.push(index);
                *used += GROUP_GAP * s + tall;
            }
            _ => columns.push((vec![index], tall)),
        }
    }
    columns.into_iter().map(|(groups, _)| groups).collect()
}

/// The top strip: tool name and options on the left, history, extras, Save and Copy on the
/// right.
fn strip(out: &mut Layout, s: f32, (left, width): (f32, f32), tool: Tool) {
    let strip = RectF::new(left, 0.0, width - left, STRIP * s);
    out.surfaces.push(strip);
    let y = (STRIP - BUTTON_H) / 2.0 * s;
    out.title = Some(RectF::new(left + INSET * s, 0.0, TITLE * s, STRIP * s));
    let mut x = left + (INSET + TITLE) * s;
    for item in options(tool) {
        push(
            out,
            RectF::new(x, y, BUTTON_W * s, BUTTON_H * s),
            item,
            Kind::Icon,
        );
        x += (BUTTON_W + GAP) * s;
    }
    let mut x = width - INSET * s;
    for (index, group) in right_groups().iter().enumerate() {
        if index > 0 {
            x -= (GROUP_GAP - GAP) * s;
            let line = RectF::new(
                x + (GROUP_GAP / 2.0 - 0.5) * s,
                y + 6.0 * s,
                s.max(1.0),
                22.0 * s,
            );
            out.dividers.push(line);
        }
        for &(w, item, kind) in group.iter().rev() {
            x -= w * s;
            push(out, RectF::new(x, y, w * s, BUTTON_H * s), item, kind);
            x -= GAP * s;
        }
    }
}

/// The right side of the strip, left to right within each group, last group first.
fn right_groups() -> [Vec<(f32, Item, Kind)>; 3] {
    [
        vec![(WIDE, SAVE, Kind::Labelled), (WIDE, COPY, Kind::Primary)],
        EXTRAS.iter().map(|i| (BUTTON_W, *i, Kind::Icon)).collect(),
        HISTORY.iter().map(|i| (BUTTON_W, *i, Kind::Icon)).collect(),
    ]
}

fn push(out: &mut Layout, rect: RectF, item: Item, kind: Kind) {
    out.buttons.push(Button::new(rect, item, kind));
}

/// What to do with `tool`, for the status bar.
pub const fn hint(tool: Tool) -> &'static str {
    match tool {
        Tool::Select => "Click a shape to change it · drag to move",
        Tool::Pen | Tool::Highlighter => "Drag to draw",
        Tool::Line | Tool::Arrow => "Drag to draw · Shift snaps to 45°",
        Tool::Rect | Tool::Ellipse => "Drag to draw · Shift makes a square or circle",
        Tool::Text => "Click to type · Enter finishes, Shift+Enter adds a line",
        Tool::Step => "Click to place the next number",
        Tool::Redact | Tool::Blur => "Drag over what to hide",
        Tool::Spotlight => "Drag around what matters · the rest dims",
        Tool::Magnify => "Drag around what to enlarge",
        Tool::Crop => "Drag to crop · Delete resets",
    }
}

/// The narrowest and shortest window that fits every control.
pub fn smallest(s: f32) -> (f32, f32) {
    let right = (2.0 * WIDE + 5.0 * BUTTON_W + 2.0 * GROUP_GAP + 6.0 * GAP) * s;
    // Short windows put the tools in two rail columns.
    let left = (2.0 * COLUMN + RAIL_PAD + INSET + TITLE + 2.0 * (BUTTON_W + GAP) + INSET) * s;
    // Two columns of seven tools (two groups each) must fit.
    let tallest = (7.0 * (BUTTON_H + GAP) - GAP + GROUP_GAP + 2.0 * RAIL_PAD + 4.0) * s;
    let height = ((STRIP + presetbar::HEIGHT + 120.0) * s).max(tallest) + STATUS * s;
    (left + right + 24.0 * s, height)
}

/// The width at which every built-in preset fits beside the label.
pub fn full_width(s: f32) -> f32 {
    smallest(s).0.max((COLUMN + RAIL_PAD + LABEL + 640.0) * s)
}

#[cfg(test)]
mod tests {
    use super::super::command::Command;
    use super::*;

    fn overlap(a: RectF, b: RectF) -> bool {
        a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
    }

    #[test]
    fn controls_stay_on_their_bars_and_never_overlap() {
        let s = 1.5;
        let (w, h) = smallest(s);
        for window in [(w, h), (1800.0, 1000.0)] {
            let out = layout(s, window, Tool::Rect);
            let pairs = out
                .buttons
                .iter()
                .enumerate()
                .flat_map(|(i, a)| out.buttons[i + 1..].iter().map(move |b| (a, b)));
            for (a, b) in pairs {
                assert!(!overlap(a.rect, b.rect), "{:?} {:?}", a.command, b.command);
            }
            for a in &out.buttons {
                assert!(!overlap(a.rect, out.image));
                assert!(a.rect.x >= 0.0 && a.rect.right() <= window.0 + 0.01);
            }
        }
    }

    #[test]
    fn short_windows_get_a_second_rail_column() {
        let s = 1.0;
        let one = layout(s, (1200.0, 900.0), Tool::Rect);
        let two = layout(s, (1200.0, 420.0), Tool::Rect);
        assert!(two.image.x > one.image.x, "the rail grew");
        let crop = two
            .buttons
            .iter()
            .find(|b| b.command == Command::Tool(Tool::Crop));
        assert!(crop.is_some_and(|b| b.rect.bottom() <= 420.0 - STATUS));
    }

    #[test]
    fn copy_is_the_last_and_main_action() {
        let out = layout(1.0, (1400.0, 900.0), Tool::Arrow);
        let last = out
            .buttons
            .iter()
            .max_by(|a, b| a.rect.x.total_cmp(&b.rect.x))
            .map(|b| (b.command, b.kind));
        assert_eq!(last, Some((Command::Copy, Kind::Primary)));
    }
}
