//! Drawing the style panel (see [`super::panel`] for its layout and behaviour).

use cf_core::annotate::{Rgba, Style};
use cf_render::{Canvas, Color, LineDash, RectF, Stroke};

use super::icons::ink;
use super::panel::{Flag, Item, Label, Placed, Slider, choice_options, selected, slider_range};
use super::render;
use super::toolbar::{self, muted};

/// Draws the panel for `style`; `hover` is the item under the pointer.
pub fn paint(canvas: &Canvas<'_>, placed: &Placed, style: &Style, hover: Option<Item>, s: f32) {
    canvas.fill_rounded(placed.panel, 10.0 * s, Color::rgba8(0x1A, 0x1A, 0x20, 0xF8));
    let edge = Stroke {
        width: s.max(1.0),
        color: Color::rgba8(0x3A, 0x3A, 0x44, 0xFF),
        dash: LineDash::Solid,
    };
    canvas.stroke_rounded(placed.panel, 10.0 * s, &edge);
    for ((x, y), label) in &placed.labels {
        let text = match label {
            Label::Text(t) => (*t).to_owned(),
            Label::Value(kind) => value_label(*kind, style),
        };
        if let Some(block) = canvas.text_sized(&text, 12.0 * s, false) {
            canvas.draw_text(&block, *x, *y, muted());
        }
    }
    for (rect, item) in &placed.items {
        let hovered = hover == Some(*item);
        match item {
            Item::Swatch(color) => swatch(canvas, *rect, *color, selected(*item, style), s),
            Item::Custom => button(canvas, *rect, "Custom…", hovered, s),
            Item::Eyedropper => button(canvas, *rect, "Pick from image", hovered, s),
            Item::Slider(kind) => slider(canvas, *rect, *kind, style, s),
            Item::Choice(choice, i) => segment(
                canvas,
                *rect,
                choice_options(*choice)[*i],
                (selected(*item, style), hovered),
                s,
            ),
            Item::Toggle(flag) => {
                let text = if *flag == Flag::Fill {
                    "Fill"
                } else {
                    "Shadow"
                };
                toggle(canvas, *rect, text, selected(*item, style), s);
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

fn swatch(canvas: &Canvas<'_>, rect: RectF, color: Rgba, on: bool, s: f32) {
    let dot = rect.inflate(-2.0 * s);
    canvas.fill_ellipse(dot, render::color(color.with_alpha(0xFF)));
    let ring = Stroke {
        width: if on { 2.0 * s } else { s },
        color: if on {
            Color::rgba8(0xFF, 0xFF, 0xFF, 0xFF)
        } else {
            Color::rgba8(0x50, 0x50, 0x5A, 0xFF)
        },
        dash: LineDash::Solid,
    };
    canvas.stroke_ellipse(if on { rect.inflate(-0.5 * s) } else { dot }, &ring);
}

fn button(canvas: &Canvas<'_>, rect: RectF, text: &str, hovered: bool, s: f32) {
    let fill = if hovered {
        toolbar::hovered()
    } else {
        Color::rgba8(0x30, 0x30, 0x38, 0xFF)
    };
    canvas.fill_rounded(rect, 6.0 * s, fill);
    centered(canvas, rect, text, ink(), s);
}

/// One option of a choice; `look` is (selected, hovered).
fn segment(canvas: &Canvas<'_>, rect: RectF, text: &str, look: (bool, bool), s: f32) {
    let (on, hovered) = look;
    let fill = match (on, hovered) {
        (true, _) => Color::rgba8(0x2F, 0x4F, 0x7A, 0xFF),
        (false, true) => toolbar::hovered(),
        (false, false) => Color::rgba8(0x30, 0x30, 0x38, 0xFF),
    };
    canvas.fill_rounded(rect.inflate(-s), 5.0 * s, fill);
    centered(canvas, rect, text, ink(), s);
}

fn toggle(canvas: &Canvas<'_>, rect: RectF, text: &str, on: bool, s: f32) {
    let (w, h) = (34.0 * s, 18.0 * s);
    let pill = RectF::new(rect.right() - w, rect.y + (rect.h - h) / 2.0, w, h);
    let track = if on {
        Color::rgba8(0x4F, 0xA3, 0xFF, 0xFF)
    } else {
        Color::rgba8(0x44, 0x44, 0x4E, 0xFF)
    };
    canvas.fill_rounded(pill, h / 2.0, track);
    let knob = h - 6.0 * s;
    let x = if on {
        pill.right() - 3.0 * s - knob
    } else {
        pill.x + 3.0 * s
    };
    canvas.fill_ellipse(RectF::new(x, pill.y + 3.0 * s, knob, knob), ink());
    if let Some(block) = canvas.text_sized(text, 13.0 * s, false) {
        canvas.draw_text(
            &block,
            rect.x,
            rect.y + (rect.h - block.height) / 2.0,
            ink(),
        );
    }
}

fn slider(canvas: &Canvas<'_>, rect: RectF, kind: Slider, style: &Style, s: f32) {
    let (min, max, value) = slider_range(kind, style);
    let t = ((value - min) / (max - min)).clamp(0.0, 1.0);
    let track = RectF::new(rect.x, rect.y + rect.h / 2.0 - 2.0 * s, rect.w, 4.0 * s);
    canvas.fill_rounded(track, 2.0 * s, Color::rgba8(0x44, 0x44, 0x4E, 0xFF));
    let done = RectF {
        w: track.w * t,
        ..track
    };
    canvas.fill_rounded(done, 2.0 * s, Color::rgba8(0x4F, 0xA3, 0xFF, 0xFF));
    let knob = 14.0 * s;
    let cx = rect.x + rect.w * t;
    canvas.fill_ellipse(
        RectF::new(
            cx - knob / 2.0,
            rect.y + rect.h / 2.0 - knob / 2.0,
            knob,
            knob,
        ),
        ink(),
    );
}

fn centered(canvas: &Canvas<'_>, rect: RectF, text: &str, color: Color, s: f32) {
    if let Some(block) = canvas.text_sized(text, 12.5 * s, false) {
        let x = rect.x + (rect.w - block.width) / 2.0;
        let y = rect.y + (rect.h - block.height) / 2.0;
        canvas.draw_text(&block, x, y, color);
    }
}
