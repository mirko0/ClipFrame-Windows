//! Growing a shape while it is dragged out.

use crate::annotate::area::Area;
use crate::annotate::handles::{snap_line, square};
use crate::annotate::shape::{Shape, Vec2, inset_size};

/// Pen points closer than this to the previous one are skipped.
const PEN_MIN_STEP: f32 = 1.0;
/// Space between a magnify source and its inset.
const INSET_GAP: f32 = 16.0;

/// Grows `shape` to `p`; `constrain` (Shift) keeps lines at 45° steps and boxes square.
pub fn extend(shape: &mut Shape, p: Vec2, canvas: Vec2, constrain: bool) {
    match shape {
        Shape::Pen(points) | Shape::Highlight(points) => {
            if points
                .last()
                .is_none_or(|last| p.minus(*last).length() >= PEN_MIN_STEP)
            {
                points.push(p);
            }
        }
        Shape::Line { from, to } | Shape::Arrow { from, to } => {
            *to = if constrain { snap_line(*from, p) } else { p };
        }
        Shape::Rect { a, b }
        | Shape::Ellipse { a, b }
        | Shape::Blur { a, b }
        | Shape::Redact { a, b }
        | Shape::Spotlight { a, b } => *b = if constrain { square(*a, p) } else { p },
        Shape::Magnify { a, b, at } => {
            *b = if constrain { square(*a, p) } else { p };
            *at = place_inset(*a, *b, canvas);
        }
        Shape::Text { .. } | Shape::Step { .. } => {}
    }
}

/// Where a magnify inset goes: right of its source, else left, kept inside `canvas`
/// (when known).
fn place_inset(a: Vec2, b: Vec2, canvas: Vec2) -> Vec2 {
    let source = Area::from_corners(a, b);
    let size = inset_size(a, b);
    let mut x = source.max.x + INSET_GAP;
    let mut y = source.min.y;
    if canvas.x > 0.0 && x + size.x > canvas.x {
        x = source.min.x - INSET_GAP - size.x;
        if x < 0.0 {
            x = (canvas.x - size.x).max(0.0);
        }
    }
    if canvas.y > 0.0 {
        y = y.min(canvas.y - size.y).max(0.0);
    }
    Vec2::new(x, y)
}
