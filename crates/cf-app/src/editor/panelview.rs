//! Drawing the style panel (see [`super::panel`] for its layout and behaviour).

use cf_core::annotate::{Rgba, Style};
use cf_render::{Canvas, Color, LineDash, RectF, Stroke};

use super::panel::{Flag, Item, Label, Placed, Slider, choice_options, selected, slider_range};
use super::render;
use super::skin::Palette;

/// Where and how to draw: the canvas, the look's colours and the UI scale.
pub struct Pen<'a, 'c> {
    pub canvas: &'a Canvas<'c>,
    pub palette: &'a Palette,
    pub s: f32,
}

/// Draws the panel for `style`; `hover` is the item under the pointer.
pub fn paint(pen: &Pen<'_, '_>, placed: &Placed, style: &Style, hover: Option<Item>) {
    let (canvas, palette, s) = (pen.canvas, pen.palette, pen.s);
    canvas.fill_rounded(placed.panel, 12.0 * s, palette.surface);
    let edge = Stroke {
        width: s.max(1.0),
        color: palette.line,
        dash: LineDash::Solid,
    };
    canvas.stroke_rounded(placed.panel, 12.0 * s, &edge);
    for ((x, y), label) in &placed.labels {
        let text = match label {
            Label::Text(t) => (*t).to_owned(),
            Label::Value(kind) => value_label(*kind, style),
        };
        if let Some(block) = canvas.text_sized(&text, 12.0 * s, false) {
            canvas.draw_text(&block, *x, *y, palette.muted);
        }
    }
    for (rect, item) in &placed.items {
        let hovered = hover == Some(*item);
        match item {
            Item::Swatch(color) => swatch(pen, *rect, *color, selected(*item, style)),
            Item::Custom => button(pen, *rect, "Custom…", hovered),
            Item::Eyedropper => button(pen, *rect, "Pick from image", hovered),
            Item::Slider(kind) => slider(pen, *rect, *kind, style),
            Item::Choice(choice, i) => segment(
                pen,
                *rect,
                choice_options(*choice)[*i],
                (selected(*item, style), hovered),
            ),
            Item::Toggle(flag) => {
                let text = if *flag == Flag::Fill {
                    "Fill"
                } else {
                    "Shadow"
                };
                toggle(pen, *rect, text, selected(*item, style));
            }
        }
    }
}

fn value_label(kind: Slider, style: &Style) -> String {
    let (_, _, value) = slider_range(kind, style);
    match kind {
        Slider::Width => format!("Thickness  {value:.0} px"),
        Slider::Opacity => format!("Opacity  {value:.0}%"),
        Slider::Radius => format!("Corners  {value:.0} px"),
    }
}

fn swatch(pen: &Pen<'_, '_>, rect: RectF, color: Rgba, on: bool) {
    let s = pen.s;
    let dot = rect.inflate(-2.0 * s);
    pen.canvas
        .fill_ellipse(dot, render::color(color.with_alpha(0xFF)));
    let ring = Stroke {
        width: if on { 2.0 * s } else { s },
        color: if on {
            pen.palette.ink
        } else {
            pen.palette.line
        },
        dash: LineDash::Solid,
    };
    pen.canvas
        .stroke_ellipse(if on { rect.inflate(-0.5 * s) } else { dot }, &ring);
}

fn button(pen: &Pen<'_, '_>, rect: RectF, text: &str, hovered: bool) {
    let fill = if hovered {
        pen.palette.hover
    } else {
        pen.palette.raised
    };
    pen.canvas.fill_rounded(rect, 6.0 * pen.s, fill);
    centered(pen, rect, text, pen.palette.ink);
}

/// One option of a choice; `look` is (selected, hovered).
fn segment(pen: &Pen<'_, '_>, rect: RectF, text: &str, look: (bool, bool)) {
    let palette = pen.palette;
    let (fill, ink) = match look {
        (true, _) => (palette.soft, palette.soft_ink),
        (false, true) => (palette.hover, palette.ink),
        (false, false) => (palette.raised, palette.ink),
    };
    pen.canvas
        .fill_rounded(rect.inflate(-pen.s), 5.0 * pen.s, fill);
    centered(pen, rect, text, ink);
}

fn toggle(pen: &Pen<'_, '_>, rect: RectF, text: &str, on: bool) {
    let (canvas, palette, s) = (pen.canvas, pen.palette, pen.s);
    let (pill_w, pill_h) = (34.0 * s, 18.0 * s);
    let top = rect.y + (rect.h - pill_h) / 2.0;
    let pill = RectF::new(rect.right() - pill_w, top, pill_w, pill_h);
    let track = if on { palette.accent } else { palette.line };
    canvas.fill_rounded(pill, pill_h / 2.0, track);
    let knob = pill_h - 6.0 * s;
    let knob_x = if on {
        pill.right() - 3.0 * s - knob
    } else {
        pill.x + 3.0 * s
    };
    let knob_color = Color::rgba8(0xFF, 0xFF, 0xFF, 0xFF);
    canvas.fill_ellipse(RectF::new(knob_x, pill.y + 3.0 * s, knob, knob), knob_color);
    if let Some(block) = canvas.text_sized(text, 13.0 * s, false) {
        let text_y = rect.y + (rect.h - block.height) / 2.0;
        canvas.draw_text(&block, rect.x, text_y, palette.ink);
    }
}

fn slider(pen: &Pen<'_, '_>, rect: RectF, kind: Slider, style: &Style) {
    let (canvas, palette, s) = (pen.canvas, pen.palette, pen.s);
    let (min, max, value) = slider_range(kind, style);
    let t = ((value - min) / (max - min)).clamp(0.0, 1.0);
    let track = RectF::new(rect.x, rect.y + rect.h / 2.0 - 2.0 * s, rect.w, 4.0 * s);
    canvas.fill_rounded(track, 2.0 * s, palette.line);
    let done = RectF {
        w: track.w * t,
        ..track
    };
    canvas.fill_rounded(done, 2.0 * s, palette.accent);
    let knob = 14.0 * s;
    let cx = rect.x + rect.w * t;
    let at = RectF::new(
        cx - knob / 2.0,
        rect.y + rect.h / 2.0 - knob / 2.0,
        knob,
        knob,
    );
    canvas.fill_ellipse(at, palette.accent);
    canvas.fill_ellipse(at.inflate(-3.0 * s), palette.surface);
}

fn centered(pen: &Pen<'_, '_>, rect: RectF, text: &str, color: Color) {
    if let Some(block) = pen.canvas.text_sized(text, 12.5 * pen.s, false) {
        let x = rect.x + (rect.w - block.width) / 2.0;
        let y = rect.y + (rect.h - block.height) / 2.0;
        pen.canvas.draw_text(&block, x, y, color);
    }
}
