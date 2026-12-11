//! Reshaping a selected shape by its handles: the two ends of a line or arrow, the corners
//! and edge midpoints of a box. Shift constrains lines to 45° steps and boxes to squares,
//! both while drawing and while reshaping.

use super::area::Area;
use super::shape::{Shape, Vec2};

/// The points a shape can be reshaped by, in image pixels. Boxes list their corners and
/// edge midpoints clockwise from the top-left; lines and arrows their start and end.
pub fn handles(shape: &Shape) -> Vec<Vec2> {
    match shape {
        Shape::Line { from, to } | Shape::Arrow { from, to } => vec![*from, *to],
        Shape::Rect { a, b }
        | Shape::Ellipse { a, b }
        | Shape::Blur { a, b }
        | Shape::Redact { a, b }
        | Shape::Spotlight { a, b } => box_handles(Area::from_corners(*a, *b)),
        _ => Vec::new(),
    }
}

fn box_handles(r: Area) -> Vec<Vec2> {
    let (mid_x, mid_y) = (
        f32::midpoint(r.min.x, r.max.x),
        f32::midpoint(r.min.y, r.max.y),
    );
    vec![
        r.min,
        Vec2::new(mid_x, r.min.y),
        Vec2::new(r.max.x, r.min.y),
        Vec2::new(r.max.x, mid_y),
        r.max,
        Vec2::new(mid_x, r.max.y),
        Vec2::new(r.min.x, r.max.y),
        Vec2::new(r.min.x, mid_y),
    ]
}

/// `shape` with handle `index` dragged to `p`; `constrain` (Shift held) keeps lines at
/// 45° steps and corner drags square. Unknown handles leave the shape as it is.
pub fn drag(shape: &Shape, index: usize, p: Vec2, constrain: bool) -> Shape {
    let mut out = shape.clone();
    match &mut out {
        Shape::Line { from, to } | Shape::Arrow { from, to } => match index {
            0 => *from = if constrain { snap_line(*to, p) } else { p },
            1 => *to = if constrain { snap_line(*from, p) } else { p },
            _ => {}
        },
        Shape::Rect { a, b }
        | Shape::Ellipse { a, b }
        | Shape::Blur { a, b }
        | Shape::Redact { a, b }
        | Shape::Spotlight { a, b } => {
            let (min, max) = drag_box(Area::from_corners(*a, *b), index, p, constrain);
            (*a, *b) = (min, max);
        }
        _ => {}
    }
    out
}

/// New corners after dragging box handle `index` (see [`handles`]) to `p`.
fn drag_box(r: Area, index: usize, p: Vec2, constrain: bool) -> (Vec2, Vec2) {
    let (mut min, mut max) = (r.min, r.max);
    // Corners: the opposite corner stays; with `constrain` the result is square.
    let corner = |anchor: Vec2| if constrain { square(anchor, p) } else { p };
    match index {
        0 => min = corner(r.max),
        2 => (max.x, min.y) = xy(corner(Vec2::new(r.min.x, r.max.y))),
        4 => max = corner(r.min),
        6 => (min.x, max.y) = xy(corner(Vec2::new(r.max.x, r.min.y))),
        1 => min.y = p.y,
        3 => max.x = p.x,
        5 => max.y = p.y,
        7 => min.x = p.x,
        _ => {}
    }
    (min, max)
}

const fn xy(p: Vec2) -> (f32, f32) {
    (p.x, p.y)
}

/// `p` moved onto the nearest 45° ray from `anchor`, keeping its distance along that ray.
pub fn snap_line(anchor: Vec2, p: Vec2) -> Vec2 {
    let d = p.minus(anchor);
    let step = std::f32::consts::FRAC_PI_4;
    let angle = (d.y.atan2(d.x) / step).round() * step;
    let (dir_x, dir_y) = (angle.cos(), angle.sin());
    let along = d.x * dir_x + d.y * dir_y;
    Vec2::new(anchor.x + dir_x * along, anchor.y + dir_y * along)
}

/// `p` moved so the box from `anchor` to it is square (the larger side wins).
pub fn square(anchor: Vec2, p: Vec2) -> Vec2 {
    let d = p.minus(anchor);
    let side = d.x.abs().max(d.y.abs());
    Vec2::new(anchor.x + side.copysign(d.x), anchor.y + side.copysign(d.y))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f32, y: f32) -> Vec2 {
        Vec2::new(x, y)
    }

    fn close(a: Vec2, b: Vec2) -> bool {
        (a.x - b.x).abs() < 0.01 && (a.y - b.y).abs() < 0.01
    }

    #[test]
    fn arrow_ends_move_and_snap_to_45_degrees() {
        let arrow = Shape::Arrow {
            from: v(0.0, 0.0),
            to: v(100.0, 0.0),
        };
        assert_eq!(handles(&arrow), vec![v(0.0, 0.0), v(100.0, 0.0)]);
        let Shape::Arrow { to, .. } = drag(&arrow, 1, v(50.0, 60.0), false) else {
            unreachable!()
        };
        assert_eq!(to, v(50.0, 60.0));
        let Shape::Arrow { to, .. } = drag(&arrow, 1, v(100.0, 90.0), true) else {
            unreachable!()
        };
        assert!(close(to, v(95.0, 95.0)), "{to:?}");
        let Shape::Arrow { from, .. } = drag(&arrow, 0, v(-10.0, 3.0), true) else {
            unreachable!()
        };
        assert!(close(from, v(-10.0, 0.0)), "{from:?}");
    }

    #[test]
    fn box_corners_and_edges_reshape() {
        let rect = Shape::Rect {
            a: v(10.0, 10.0),
            b: v(50.0, 30.0),
        };
        let points = handles(&rect);
        assert_eq!(points.len(), 8);
        assert_eq!(points[4], v(50.0, 30.0));
        let Shape::Rect { a, b } = drag(&rect, 4, v(80.0, 40.0), false) else {
            unreachable!()
        };
        assert_eq!((a, b), (v(10.0, 10.0), v(80.0, 40.0)));
        let Shape::Rect { a, b } = drag(&rect, 1, v(999.0, 0.0), false) else {
            unreachable!()
        };
        assert_eq!(
            (a, b),
            (v(10.0, 0.0), v(50.0, 30.0)),
            "top edge moves only y"
        );
        let Shape::Rect { a, b } = drag(&rect, 4, v(80.0, 40.0), true) else {
            unreachable!()
        };
        assert_eq!((a, b), (v(10.0, 10.0), v(80.0, 80.0)), "Shift: square");
        let Shape::Rect { a, b } = drag(&rect, 0, v(0.0, 0.0), false) else {
            unreachable!()
        };
        assert_eq!((a, b), (v(0.0, 0.0), v(50.0, 30.0)));
    }

    #[test]
    fn shapes_without_handles_are_left_alone() {
        let step = Shape::Step { at: v(1.0, 1.0) };
        assert_eq!(handles(&step), Vec::new());
        assert_eq!(drag(&step, 0, v(9.0, 9.0), false), step);
    }

    #[test]
    fn square_keeps_the_drag_direction() {
        assert_eq!(square(v(0.0, 0.0), v(-10.0, 4.0)), v(-10.0, 10.0));
        assert_eq!(square(v(0.0, 0.0), v(3.0, -8.0)), v(8.0, -8.0));
    }
}
