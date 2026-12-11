//! Floating Islands: the image sits on a light canvas with the controls on white islands —
//! undo and zoom top left, the output actions top right, the tools in a labelled dock at
//! the bottom and the current tool's options and presets on an island just above it.

use cf_core::annotate::Tool;
use cf_core::config::Look;
use cf_render::RectF;

use super::presetbar;
use super::toolbar::{
    Button, COPY, EXTRAS, HISTORY, Item, Kind, Layout, SAVE, TOOLS, options, tool_item,
};

/// Space between islands and the window edge, at 100 %.
const MARGIN: f32 = 12.0;
/// Space inside an island around its buttons.
const PAD: f32 = 6.0;
const BUTTON: f32 = 38.0;
const TILE_W: f32 = 58.0;
const TILE_H: f32 = 56.0;
/// A tool button when the window is too narrow for labelled tiles.
const SMALL: f32 = 40.0;
const GAP: f32 = 2.0;
/// Between groups, with a divider in the middle.
const GROUP_GAP: f32 = 13.0;
/// Width of Save and Copy.
const WIDE: f32 = 84.0;
/// Width of the zoom read-out.
const ZOOM_W: f32 = 52.0;
/// Between the dock and the options island.
const LIFT: f32 = 10.0;
/// Room for preset chips on the options island.
const PRESETS_W: f32 = 560.0;
/// Space kept between the image and the islands.
const CLEAR: f32 = 8.0;

/// Lays out Floating Islands for a `window` at scale `s`.
pub fn layout(s: f32, window: (f32, f32), tool: Tool) -> Layout {
    let mut out = Layout::new(Look::Islands);
    top_islands(&mut out, s, window.0);
    let dock_top = dock(&mut out, s, window);
    let options_bottom = dock_top - LIFT * s;
    options_island(&mut out, s, window.0, options_bottom, tool);
    let top = (MARGIN + BUTTON + 2.0 * PAD + CLEAR) * s;
    let bottom = options_bottom - (BUTTON + 2.0 * PAD + CLEAR) * s;
    let side = MARGIN * s;
    out.image = RectF::new(side, top, window.0 - 2.0 * side, (bottom - top).max(1.0));
    out
}

/// Undo, redo and zoom on the left; extras, Save and Copy on the right.
fn top_islands(out: &mut Layout, s: f32, width: f32) {
    let (edge, pad, button) = (MARGIN * s, PAD * s, BUTTON * s);
    let y = edge + pad;
    let mut x = edge + pad;
    for item in HISTORY {
        push(out, RectF::new(x, y, button, button), item, Kind::Icon);
        x += button + GAP * s;
    }
    out.dividers
        .push(divider(x - GAP * s + GROUP_GAP * s / 2.0, y + 8.0 * s, s));
    x += GROUP_GAP * s - GAP * s;
    out.zoom = RectF::new(x, y, ZOOM_W * s, button);
    x += ZOOM_W * s;
    out.surfaces
        .push(RectF::new(edge, edge, x + pad - edge, button + 2.0 * pad));
    let right = right_items();
    let inner: f32 = right.iter().map(|(w, ..)| w * s).sum::<f32>()
        + (GROUP_GAP - GAP) * s
        + gaps(right.len(), s);
    let island = RectF::new(
        width - edge - inner - 2.0 * pad,
        edge,
        inner + 2.0 * pad,
        button + 2.0 * pad,
    );
    out.surfaces.push(island);
    let mut x = island.x + pad;
    for (index, (w, item, kind)) in right.into_iter().enumerate() {
        if index == EXTRAS.len() {
            out.dividers
                .push(divider(x - GAP * s + GROUP_GAP * s / 2.0, y + 8.0 * s, s));
            x += (GROUP_GAP - GAP) * s;
        }
        push(out, RectF::new(x, y, w * s, button), item, kind);
        x += (w + GAP) * s;
    }
    out.status = RectF::new(width / 2.0, edge, 0.0, button + 2.0 * pad);
}

fn right_items() -> Vec<(f32, Item, Kind)> {
    let mut items: Vec<_> = EXTRAS.iter().map(|i| (BUTTON, *i, Kind::Icon)).collect();
    items.push((WIDE, SAVE, Kind::Labelled));
    items.push((WIDE, COPY, Kind::Primary));
    items
}

/// The tool dock, centred at the bottom; returns its top. Uses labelled tiles when they
/// fit, smaller icon buttons otherwise, and wraps whole groups onto more rows if needed.
fn dock(out: &mut Layout, s: f32, (width, height): (f32, f32)) -> f32 {
    let room = width - 2.0 * (MARGIN + PAD) * s;
    let tiles = tools_width(TILE_W, s) <= room;
    let (tile_w, tile_h, kind) = if tiles {
        (TILE_W, TILE_H, Kind::Tile)
    } else {
        (SMALL, SMALL, Kind::Icon)
    };
    let rows = rows(&group_widths(tile_w, s), room, GROUP_GAP * s);
    let row_w = rows.iter().map(|r| r.1).fold(0.0, f32::max);
    #[allow(clippy::cast_precision_loss)] // a few rows
    let tall = rows.len() as f32 * (tile_h + GAP) * s - GAP * s;
    let island = RectF::new(
        (width - row_w) / 2.0 - PAD * s,
        height - MARGIN * s - tall - 2.0 * PAD * s,
        row_w + 2.0 * PAD * s,
        tall + 2.0 * PAD * s,
    );
    out.surfaces.push(island);
    for (index, (groups, row_width)) in rows.iter().enumerate() {
        #[allow(clippy::cast_precision_loss)]
        let top = island.y + PAD * s + index as f32 * (tile_h + GAP) * s;
        let left = (width - row_width) / 2.0;
        place_row(out, groups, (left, top), (tile_w * s, tile_h * s, kind), s);
    }
    island.y
}

fn place_row(
    out: &mut Layout,
    groups: &[usize],
    (mut x, y): (f32, f32),
    size: (f32, f32, Kind),
    s: f32,
) {
    let (wide, tall, kind) = size;
    for (n, &group) in groups.iter().enumerate() {
        if n > 0 {
            let line_top = y + (tall - 22.0 * s) / 2.0;
            out.dividers
                .push(divider(x - GROUP_GAP * s / 2.0, line_top, s));
        }
        for item in TOOLS[group] {
            push(out, RectF::new(x, y, wide, tall), tool_item(item), kind);
            x += wide + GAP * s;
        }
        x += (GROUP_GAP - GAP) * s;
    }
}

/// Width of each tool group at button width `w`.
fn group_widths(w: f32, s: f32) -> Vec<f32> {
    TOOLS
        .iter()
        .map(|group| {
            #[allow(clippy::cast_precision_loss)] // a few buttons
            let n = group.len() as f32;
            n * w * s + gaps(group.len(), s)
        })
        .collect()
}

/// Groups by row (indices and row width), filling each row up to `room`.
fn rows(widths: &[f32], room: f32, between: f32) -> Vec<(Vec<usize>, f32)> {
    let mut rows: Vec<(Vec<usize>, f32)> = Vec::new();
    for (index, &w) in widths.iter().enumerate() {
        match rows.last_mut() {
            Some((groups, used)) if *used + between + w <= room => {
                groups.push(index);
                *used += between + w;
            }
            _ => rows.push((vec![index], w)),
        }
    }
    rows
}

fn tools_width(w: f32, s: f32) -> f32 {
    let widths = group_widths(w, s);
    #[allow(clippy::cast_precision_loss)] // a few groups
    let between = (widths.len() - 1) as f32 * GROUP_GAP * s;
    widths.iter().sum::<f32>() + between
}

/// The current tool's options and presets, centred just above the dock.
fn options_island(out: &mut Layout, s: f32, width: f32, bottom: f32, tool: Tool) {
    let items: Vec<Item> = options(tool).collect();
    let presets = presetbar::shown(tool);
    if items.is_empty() && !presets {
        return;
    }
    let b = BUTTON * s;
    #[allow(clippy::cast_precision_loss)] // two buttons at most
    let buttons_w = items.len() as f32 * b + gaps(items.len(), s);
    let limit = width - 2.0 * (MARGIN + PAD) * s;
    let presets_w = if presets {
        (PRESETS_W * s).min(limit - buttons_w - GROUP_GAP * s)
    } else {
        0.0
    };
    let between = if items.is_empty() || !presets {
        0.0
    } else {
        GROUP_GAP * s
    };
    let inner = buttons_w + between + presets_w;
    let island = RectF::new(
        (width - inner) / 2.0 - PAD * s,
        bottom - b - 2.0 * PAD * s,
        inner + 2.0 * PAD * s,
        b + 2.0 * PAD * s,
    );
    out.surfaces.push(island);
    let (mut x, y) = (island.x + PAD * s, island.y + PAD * s);
    for item in items {
        push(out, RectF::new(x, y, b, b), item, Kind::Icon);
        x += b + GAP * s;
    }
    if presets {
        if between > 0.0 {
            out.dividers
                .push(divider(x - GAP * s + between / 2.0, y + 8.0 * s, s));
        }
        out.presets = Some(RectF::new(x - GAP * s + between, y, presets_w, b));
    }
}

fn push(out: &mut Layout, rect: RectF, item: Item, kind: Kind) {
    out.buttons.push(Button::new(rect, item, kind));
}

/// A vertical divider line centred on `x`, from `y` down.
fn divider(x: f32, y: f32, s: f32) -> RectF {
    RectF::new(x - 0.5 * s, y, s.max(1.0), 22.0 * s)
}

fn gaps(count: usize, s: f32) -> f32 {
    #[allow(clippy::cast_precision_loss)] // a few buttons
    let n = count.saturating_sub(1) as f32;
    n * GAP * s
}

/// The narrowest and shortest window that fits every island.
pub fn smallest(s: f32) -> (f32, f32) {
    let widest_group = group_widths(SMALL, s).into_iter().fold(0.0, f32::max);
    let top = (2.0 * (BUTTON + GAP) + GROUP_GAP + ZOOM_W) * s
        + (4.0 * BUTTON + 2.0 * WIDE + GROUP_GAP + 4.0 * GAP) * s
        + 4.0 * PAD * s;
    let width = widest_group.max(top) + (2.0 * MARGIN + 2.0 * PAD + 16.0) * s;
    let height = (2.0 * MARGIN + 3.0 * (BUTTON + 2.0 * PAD) + LIFT + 2.0 * CLEAR + 120.0) * s;
    (width, height)
}

/// The width at which the dock shows labelled tiles.
pub fn full_width(s: f32) -> f32 {
    tools_width(TILE_W, s) + 2.0 * (MARGIN + PAD) * s
}

#[cfg(test)]
mod tests {
    use super::super::command::Command;
    use super::super::toolbar::inside;
    use super::*;

    fn overlap(a: RectF, b: RectF) -> bool {
        a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
    }

    #[test]
    fn wide_windows_get_labelled_tiles_and_nothing_overlaps() {
        let s = 1.5;
        let window = (1700.0, 1000.0);
        let out = layout(s, window, Tool::Rect);
        let tiles = out.buttons.iter().filter(|b| b.kind == Kind::Tile).count();
        assert_eq!(tiles, 14, "every tool is a labelled tile");
        for pair in out.buttons.windows(2) {
            assert!(!overlap(pair[0].rect, pair[1].rect));
        }
        for button in &out.buttons {
            assert!(
                out.surfaces
                    .iter()
                    .any(|r| inside(*r, (button.rect.x + 1.0, button.rect.y + 1.0)))
            );
            assert!(!overlap(button.rect, out.image), "{:?}", button.command);
            assert!(button.rect.right() <= window.0 && button.rect.bottom() <= window.1);
        }
        let copy = out.buttons.iter().find(|b| b.command == Command::Copy);
        assert_eq!(copy.map(|b| b.kind), Some(Kind::Primary));
        assert!(out.presets.is_some(), "rectangles have presets");
    }

    #[test]
    fn narrow_windows_shrink_then_wrap_the_dock() {
        let s = 2.0;
        let (w, h) = smallest(s);
        let out = layout(s, (w, h.max(900.0)), Tool::Rect);
        assert!(
            out.buttons
                .iter()
                .all(|b| b.rect.x >= 0.0 && b.rect.right() <= w)
        );
        assert!(out.buttons.iter().all(|b| b.kind != Kind::Tile));
        assert!(out.image.h > 0.0 && out.image.w > 0.0);
    }

    #[test]
    fn the_image_area_stays_put_when_the_tool_changes() {
        let a = layout(1.0, (1400.0, 900.0), Tool::Rect).image;
        let b = layout(1.0, (1400.0, 900.0), Tool::Select).image;
        assert_eq!(a, b);
    }
}
