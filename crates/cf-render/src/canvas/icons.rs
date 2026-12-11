//! Fluent UI System Icons drawn as filled vector paths, built once per surface and cached.

use cf_core::icon::{self, Icon};
use cf_core::vector::{self, Seg};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_BEZIER_SEGMENT, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN,
    D2D1_FILL_MODE_WINDING,
};
use windows::Win32::Graphics::Direct2D::{ID2D1GeometrySink, ID2D1PathGeometry};
use windows_numerics::{Matrix3x2, Vector2};

use super::{Canvas, Color, RectF};

/// Cache key: the icon and whether its filled form was asked for.
type Key = (Icon, bool);

/// Geometries built so far for one surface (a few dozen at most).
#[derive(Debug, Default)]
pub struct IconCache {
    built: std::cell::RefCell<Vec<(Key, ID2D1PathGeometry)>>,
}

// SAFETY (every method): as for the `Canvas` impl in the parent module.
impl Canvas<'_> {
    /// Fills `icon` (its filled form when `filled`) scaled to fit the square `rect`.
    /// Does nothing if the geometry cannot be built.
    pub fn fill_icon(&self, icon: Icon, filled: bool, rect: RectF, color: Color) {
        let Some(path) = self.icon_geometry((icon, filled)) else {
            return;
        };
        let scale = rect.w.min(rect.h) / icon::SIZE;
        let mut before = Matrix3x2::default();
        // SAFETY: see above; `before` is a valid out-pointer.
        unsafe { self.dc.GetTransform(&raw mut before) };
        let placed = then(&before, scale, (rect.x, rect.y));
        self.set_color(color);
        // SAFETY: see above; the old transform is restored before returning.
        unsafe {
            self.dc.SetTransform(&raw const placed);
            self.dc.FillGeometry(&path, &self.kit.brush, None);
            self.dc.SetTransform(&raw const before);
        }
    }

    fn icon_geometry(&self, key: Key) -> Option<ID2D1PathGeometry> {
        let cache = &self.kit.icons.built;
        if let Some((_, path)) = cache.borrow().iter().find(|(k, _)| *k == key) {
            return Some(path.clone());
        }
        let segs = vector::parse(key.0.path(key.1)).ok()?;
        let path = self.build(&segs)?;
        cache.borrow_mut().push((key, path.clone()));
        Some(path)
    }

    fn build(&self, segs: &[Seg]) -> Option<ID2D1PathGeometry> {
        // SAFETY: a fresh geometry is opened, filled and closed before use.
        unsafe {
            let path = self.gpu.factory.CreatePathGeometry().ok()?;
            let sink = path.Open().ok()?;
            sink.SetFillMode(D2D1_FILL_MODE_WINDING);
            write(&sink, segs);
            sink.Close().ok()?;
            Some(path.into())
        }
    }
}

/// Feeds `segs` into an open sink. A segment after a close starts a new figure where the
/// last one began, as SVG does.
fn write(sink: &ID2D1GeometrySink, segs: &[Seg]) {
    let mut open = false;
    let mut start = (0.0, 0.0);
    for seg in segs {
        // SAFETY: the sink is open; figures are begun before segments are added and
        // ended exactly once.
        unsafe {
            match *seg {
                Seg::Move(p) => {
                    if open {
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    }
                    sink.BeginFigure(vector(p), D2D1_FIGURE_BEGIN_FILLED);
                    (open, start) = (true, p);
                }
                Seg::Line(p) => {
                    begin_if_closed(sink, &mut open, start);
                    sink.AddLine(vector(p));
                }
                Seg::Cubic(a, b, p) => {
                    begin_if_closed(sink, &mut open, start);
                    let curve = D2D1_BEZIER_SEGMENT {
                        point1: vector(a),
                        point2: vector(b),
                        point3: vector(p),
                    };
                    sink.AddBezier(&raw const curve);
                }
                Seg::Close => {
                    if open {
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        open = false;
                    }
                }
            }
        }
    }
    if open {
        // SAFETY: as above.
        unsafe { sink.EndFigure(D2D1_FIGURE_END_OPEN) };
    }
}

fn begin_if_closed(sink: &ID2D1GeometrySink, open: &mut bool, start: (f32, f32)) {
    if !*open {
        // SAFETY: the sink is open and no figure is in progress.
        unsafe { sink.BeginFigure(vector(start), D2D1_FIGURE_BEGIN_FILLED) };
        *open = true;
    }
}

/// `point * scale + offset`, then `outer`.
fn then(outer: &Matrix3x2, scale: f32, offset: (f32, f32)) -> Matrix3x2 {
    Matrix3x2 {
        M11: scale * outer.M11,
        M12: scale * outer.M12,
        M21: scale * outer.M21,
        M22: scale * outer.M22,
        M31: offset.0 * outer.M11 + offset.1 * outer.M21 + outer.M31,
        M32: offset.0 * outer.M12 + offset.1 * outer.M22 + outer.M32,
    }
}

const fn vector(p: (f32, f32)) -> Vector2 {
    Vector2 { X: p.0, Y: p.1 }
}
