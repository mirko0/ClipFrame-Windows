//! Drawing the parts of annotations that have several looks: arrowheads, text treatments
//! and the soft shadow under a mark (image pixels).

use cf_core::annotate::{Annotation, ArrowHead, Rgba, Shape, TextLook, Vec2};
use cf_render::{Canvas, Color, LineDash, RectF, Stroke};

/// Draws an arrow from `from` to `to` with `head` ends of length `size`.
pub fn arrow(
    canvas: &Canvas<'_>,
    (from, to): (Vec2, Vec2),
    head: ArrowHead,
    size: f32,
    stroke: &Stroke,
) {
    let delta = to.minus(from);
    let length = delta.length();
    if length < f32::EPSILON {
        return;
    }
    let size = size.min(length / if head == ArrowHead::Double { 2.0 } else { 1.0 });
    let dir = Vec2::new(delta.x / length, delta.y / length);
    // End the shaft inside a filled head so its round cap doesn't poke out of the tip.
    let inset = |filled: bool| if filled { size * 0.6 } else { 0.0 };
    let tip_filled = matches!(head, ArrowHead::Filled | ArrowHead::Double);
    let tail_filled = head == ArrowHead::Double;
    let start = Vec2::new(
        from.x + dir.x * inset(tail_filled),
        from.y + dir.y * inset(tail_filled),
    );
    let end = Vec2::new(
        to.x - dir.x * inset(tip_filled),
        to.y - dir.y * inset(tip_filled),
    );
    canvas.stroke_line(xy(start), xy(end), stroke);
    match head {
        ArrowHead::Filled => tip(canvas, (to, dir), size, stroke, true),
        ArrowHead::Open => tip(canvas, (to, dir), size, stroke, false),
        ArrowHead::Double => {
            tip(canvas, (to, dir), size, stroke, true);
            tip(
                canvas,
                (from, Vec2::new(-dir.x, -dir.y)),
                size,
                stroke,
                true,
            );
        }
        ArrowHead::None => {}
    }
}

/// One arrowhead pointing along `dir` with its point at `at`.
/// One arrowhead with its point at `at`, pointing along `dir`.
fn tip(canvas: &Canvas<'_>, (at, dir): (Vec2, Vec2), size: f32, stroke: &Stroke, filled: bool) {
    let normal = Vec2::new(-dir.y, dir.x);
    let base = Vec2::new(at.x - dir.x * size, at.y - dir.y * size);
    let half = size * 0.55;
    let left = (base.x + normal.x * half, base.y + normal.y * half);
    let right = (base.x - normal.x * half, base.y - normal.y * half);
    if filled {
        canvas.fill_polygon(&[xy(at), left, right], stroke.color);
    } else {
        let solid = Stroke {
            dash: LineDash::Solid,
            ..*stroke
        };
        canvas.stroke_polyline(&[left, xy(at), right], &solid);
    }
}

/// Draws text at `at` (top-left) in `color`, with `look`'s outline or box.
pub fn text(canvas: &Canvas<'_>, (at, text, size): (Vec2, &str, f32), look: TextLook, color: Rgba) {
    let Some(block) = canvas.text_sized(text, size, true) else {
        return;
    };
    let fill = to_color(color);
    match look {
        TextLook::Plain => canvas.draw_text(&block, at.x, at.y, fill),
        TextLook::Outline => {
            let edge = if color.is_light() {
                Color::rgba8(0x10, 0x10, 0x10, color.a)
            } else {
                Color::rgba8(0xFF, 0xFF, 0xFF, color.a)
            };
            let w = (size / 14.0).max(1.5);
            for (dx, dy) in OUTLINE_OFFSETS {
                canvas.draw_text(&block, at.x + dx * w, at.y + dy * w, edge);
            }
            canvas.draw_text(&block, at.x, at.y, fill);
        }
        TextLook::Box => {
            let pad = box_padding(size);
            let area = RectF::new(
                at.x - pad.0,
                at.y - pad.1,
                block.width + 2.0 * pad.0,
                block.height + 2.0 * pad.1,
            );
            canvas.fill_rounded(area, size * 0.22, fill);
            let ink = if color.is_light() {
                Color::rgba8(0x10, 0x10, 0x10, 0xFF)
            } else {
                Color::rgba8(0xFF, 0xFF, 0xFF, 0xFF)
            };
            canvas.draw_text(&block, at.x, at.y, ink);
        }
    }
}

/// Space around boxed text (horizontal, vertical), part of its frame and hit area.
pub fn box_padding(size: f32) -> (f32, f32) {
    (size * 0.4, size * 0.2)
}

/// Eight directions, for an outline drawn from offset copies.
const OUTLINE_OFFSETS: [(f32, f32); 8] = [
    (-1.0, 0.0),
    (1.0, 0.0),
    (0.0, -1.0),
    (0.0, 1.0),
    (-0.7, -0.7),
    (0.7, -0.7),
    (-0.7, 0.7),
    (0.7, 0.7),
];

/// A copy of `item` to draw underneath it as its shadow: dark, slightly lower, two passes
/// (returned with their offsets and opacities). Effects that need the image get none.
pub fn shadow_passes(item: &Annotation) -> Vec<Annotation> {
    if !item.style.shadow
        || matches!(
            item.shape,
            Shape::Blur { .. }
                | Shape::Redact { .. }
                | Shape::Spotlight { .. }
                | Shape::Magnify { .. }
        )
    {
        return Vec::new();
    }
    let drop = (item.style.width * 0.5).max(2.0);
    [(1.0, 70_u8, 1.0), (2.0, 35, 3.0)]
        .into_iter()
        .map(|(step, alpha, grow)| {
            let mut pass = item.clone();
            pass.shape.translate(Vec2::new(0.0, drop * step));
            pass.style.shadow = false;
            pass.style.width += grow;
            let a = u8::try_from(u16::from(alpha) * u16::from(item.style.color.a) / 255)
                .unwrap_or(alpha);
            pass.style.color = Rgba::new(0, 0, 0, a);
            pass
        })
        .collect()
}

pub fn to_color(c: Rgba) -> Color {
    Color::rgba8(c.r, c.g, c.b, c.a)
}

const fn xy(p: Vec2) -> (f32, f32) {
    (p.x, p.y)
}

#[cfg(test)]
mod tests {
    use cf_core::annotate::Style;

    use super::*;

    #[test]
    fn only_marks_with_a_shadow_get_one() {
        let mut item = Annotation {
            shape: Shape::Rect {
                a: Vec2::new(0.0, 0.0),
                b: Vec2::new(10.0, 10.0),
            },
            style: Style::default(),
        };
        assert_eq!(shadow_passes(&item), Vec::new());
        item.style.shadow = true;
        let passes = shadow_passes(&item);
        assert_eq!(passes.len(), 2);
        assert!(
            passes
                .iter()
                .all(|p| !p.style.shadow && p.style.color.r == 0)
        );
        item.shape = Shape::Blur {
            a: Vec2::new(0.0, 0.0),
            b: Vec2::new(10.0, 10.0),
        };
        assert_eq!(
            shadow_passes(&item),
            Vec::new(),
            "image effects cast no shadow"
        );
    }
}
