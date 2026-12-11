//! SVG path data (the `d` attribute) turned into moves, straight lines and cubic curves, so a
//! renderer only needs those three. Used for the UI icons.
//!
//! Every command is supported: `M L H V C S Q T A Z`, absolute and relative, with implicit
//! repeats and the compact number forms icon files use (`.5.5`, `-.63`, arc flags without
//! separators). Quadratic curves and arcs are converted to cubic curves.

use std::f64::consts::PI;

/// A point.
pub type Point = (f32, f32);

/// One piece of a path, in absolute coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Seg {
    /// Starts a new figure.
    Move(Point),
    /// A straight line to the point.
    Line(Point),
    /// A cubic Bézier curve: two control points, then the end.
    Cubic(Point, Point, Point),
    /// Closes the current figure.
    Close,
}

/// Why path data could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PathError {
    /// A character that isn't a command, number or separator, at this byte offset.
    #[error("unexpected character at byte {0}")]
    Unexpected(usize),
    /// A command needs more numbers than follow it, at this byte offset.
    #[error("missing number at byte {0}")]
    MissingNumber(usize),
}

/// Parses SVG path data.
///
/// # Errors
/// When the data has an unknown command or a command without its numbers.
pub fn parse(d: &str) -> Result<Vec<Seg>, PathError> {
    let mut reader = Reader {
        bytes: d.as_bytes(),
        at: 0,
    };
    let mut pen = Pen::default();
    let mut command = None;
    loop {
        reader.skip_separators();
        let Some(next) = reader.peek() else {
            break;
        };
        if next.is_ascii_alphabetic() {
            reader.at += 1;
            command = Some(next);
        } else if command.is_none() {
            return Err(PathError::Unexpected(reader.at));
        }
        let Some(current) = command else {
            break;
        };
        pen.step(current, &mut reader)?;
        command = match current {
            b'M' => Some(b'L'),
            b'm' => Some(b'l'),
            b'Z' | b'z' => None,
            other => Some(other),
        };
    }
    Ok(pen.out)
}

/// Where parsing is in the text.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn skip_separators(&mut self) {
        while self
            .peek()
            .is_some_and(|b| b.is_ascii_whitespace() || b == b',')
        {
            self.at += 1;
        }
    }

    /// A number such as `-12`, `.5`, `1.5e-3`.
    fn number(&mut self) -> Result<f64, PathError> {
        self.skip_separators();
        let start = self.at;
        if matches!(self.peek(), Some(b'+' | b'-')) {
            self.at += 1;
        }
        self.digits();
        if self.peek() == Some(b'.') {
            self.at += 1;
            self.digits();
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.at += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.at += 1;
            }
            self.digits();
        }
        std::str::from_utf8(&self.bytes[start..self.at])
            .ok()
            .and_then(|text| text.parse().ok())
            .ok_or(PathError::MissingNumber(start))
    }

    fn digits(&mut self) {
        while self.peek().is_some_and(|b| b.is_ascii_digit()) {
            self.at += 1;
        }
    }

    /// An arc flag: one `0` or `1`, which may run straight into the next number.
    fn flag(&mut self) -> Result<bool, PathError> {
        self.skip_separators();
        let flag = match self.peek() {
            Some(b'0') => false,
            Some(b'1') => true,
            _ => return Err(PathError::MissingNumber(self.at)),
        };
        self.at += 1;
        Ok(flag)
    }

    fn pair(&mut self) -> Result<(f64, f64), PathError> {
        Ok((self.number()?, self.number()?))
    }
}

/// Drawing state: where the pen is and what it has drawn.
#[derive(Default)]
struct Pen {
    at: (f64, f64),
    start: (f64, f64),
    /// The last curve's second control point, for `S` and `T` (quadratic control for `T`).
    last_control: Option<(char, (f64, f64))>,
    out: Vec<Seg>,
}

impl Pen {
    /// Runs one instance of `command` (its numbers are read from `r`).
    fn step(&mut self, command: u8, r: &mut Reader<'_>) -> Result<(), PathError> {
        let relative = command.is_ascii_lowercase();
        let base = if relative { self.at } else { (0.0, 0.0) };
        let shift = |p: (f64, f64)| (p.0 + base.0, p.1 + base.1);
        let previous = self.last_control.take();
        match command.to_ascii_uppercase() {
            b'M' => {
                let to = shift(r.pair()?);
                self.out.push(Seg::Move(point(to)));
                (self.at, self.start) = (to, to);
            }
            b'L' => self.line(shift(r.pair()?)),
            b'H' => self.line((r.number()? + base.0, self.at.1)),
            b'V' => self.line((self.at.0, r.number()? + base.1)),
            b'C' => {
                let (c1, c2, to) = (shift(r.pair()?), shift(r.pair()?), shift(r.pair()?));
                self.cubic(c1, c2, to);
            }
            b'S' => {
                let c1 = reflect(previous, 'C', self.at);
                let (c2, to) = (shift(r.pair()?), shift(r.pair()?));
                self.cubic(c1, c2, to);
            }
            b'Q' => {
                let (control, to) = (shift(r.pair()?), shift(r.pair()?));
                self.quad(control, to);
            }
            b'T' => {
                let control = reflect(previous, 'Q', self.at);
                self.quad(control, shift(r.pair()?));
            }
            b'A' => self.arc_command(r, base)?,
            b'Z' => {
                self.out.push(Seg::Close);
                self.at = self.start;
            }
            _ => return Err(PathError::Unexpected(r.at.saturating_sub(1))),
        }
        Ok(())
    }

    fn arc_command(&mut self, r: &mut Reader<'_>, base: (f64, f64)) -> Result<(), PathError> {
        let radii = r.pair()?;
        let rotation = r.number()?;
        let (large, sweep) = (r.flag()?, r.flag()?);
        let to = r.pair()?;
        let arc = Arc {
            radii,
            rotation_deg: rotation,
            large,
            sweep,
            to: (to.0 + base.0, to.1 + base.1),
        };
        self.arc(&arc);
        Ok(())
    }

    fn line(&mut self, to: (f64, f64)) {
        self.out.push(Seg::Line(point(to)));
        self.at = to;
    }

    fn cubic(&mut self, c1: (f64, f64), c2: (f64, f64), to: (f64, f64)) {
        self.out.push(Seg::Cubic(point(c1), point(c2), point(to)));
        self.last_control = Some(('C', c2));
        self.at = to;
    }

    /// A quadratic curve, raised to the equal cubic.
    fn quad(&mut self, control: (f64, f64), to: (f64, f64)) {
        let from = self.at;
        let c1 = lerp(from, control, 2.0 / 3.0);
        let c2 = lerp(to, control, 2.0 / 3.0);
        self.out.push(Seg::Cubic(point(c1), point(c2), point(to)));
        self.last_control = Some(('Q', control));
        self.at = to;
    }

    /// An elliptical arc as cubic curves of at most 90° each (SVG 1.1 appendix F.6).
    fn arc(&mut self, arc: &Arc) {
        let from = self.at;
        self.at = arc.to;
        if from == arc.to {
            return;
        }
        let Some(centre) = arc.centre_form(from) else {
            self.out.push(Seg::Line(point(arc.to)));
            return;
        };
        let pieces = (centre.sweep.abs() / (PI / 2.0)).ceil().max(1.0);
        let step = centre.sweep / pieces;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 1–4 pieces
        for i in 0..pieces as u32 {
            let start = centre.start + step * f64::from(i);
            self.out.push(centre.piece(start, step));
        }
        // End exactly on the requested point (rounding).
        if let Some(Seg::Cubic(_, _, end)) = self.out.last_mut() {
            *end = point(arc.to);
        }
    }
}

/// An `A` command.
struct Arc {
    radii: (f64, f64),
    rotation_deg: f64,
    large: bool,
    sweep: bool,
    to: (f64, f64),
}

/// An arc in centre form.
struct CentreArc {
    centre: (f64, f64),
    radii: (f64, f64),
    /// Rotation's cosine and sine.
    rotation: (f64, f64),
    /// Start angle and signed sweep, in radians.
    start: f64,
    sweep: f64,
}

impl Arc {
    /// Converts endpoint form to centre form; `None` when a radius is zero (a straight line).
    fn centre_form(&self, from: (f64, f64)) -> Option<CentreArc> {
        let (mut rx, mut ry) = (self.radii.0.abs(), self.radii.1.abs());
        if rx == 0.0 || ry == 0.0 {
            return None;
        }
        let (sin, cos) = self.rotation_deg.to_radians().sin_cos();
        let (dx, dy) = ((from.0 - self.to.0) / 2.0, (from.1 - self.to.1) / 2.0);
        let (x1, y1) = (cos * dx + sin * dy, -sin * dx + cos * dy);
        // Radii too small to reach: scale them up (F.6.6).
        let fit = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
        if fit > 1.0 {
            (rx, ry) = (rx * fit.sqrt(), ry * fit.sqrt());
        }
        let numerator = (rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1).max(0.0);
        let denominator = rx * rx * y1 * y1 + ry * ry * x1 * x1;
        let mut factor = (numerator / denominator).sqrt();
        if self.large == self.sweep {
            factor = -factor;
        }
        let (cx1, cy1) = (factor * rx * y1 / ry, -factor * ry * x1 / rx);
        let centre = (
            cos * cx1 - sin * cy1 + from.0.midpoint(self.to.0),
            sin * cx1 + cos * cy1 + from.1.midpoint(self.to.1),
        );
        let start = angle((1.0, 0.0), ((x1 - cx1) / rx, (y1 - cy1) / ry));
        let mut sweep = angle(
            ((x1 - cx1) / rx, (y1 - cy1) / ry),
            ((-x1 - cx1) / rx, (-y1 - cy1) / ry),
        );
        if !self.sweep && sweep > 0.0 {
            sweep -= 2.0 * PI;
        } else if self.sweep && sweep < 0.0 {
            sweep += 2.0 * PI;
        }
        Some(CentreArc {
            centre,
            radii: (rx, ry),
            rotation: (cos, sin),
            start,
            sweep,
        })
    }
}

impl CentreArc {
    /// The point at angle `t` on the ellipse.
    fn at(&self, t: f64) -> (f64, f64) {
        let (cos, sin) = self.rotation;
        let (x, y) = (self.radii.0 * t.cos(), self.radii.1 * t.sin());
        (
            self.centre.0 + cos * x - sin * y,
            self.centre.1 + sin * x + cos * y,
        )
    }

    /// The derivative direction at angle `t`.
    fn tangent(&self, t: f64) -> (f64, f64) {
        let (cos, sin) = self.rotation;
        let (x, y) = (-self.radii.0 * t.sin(), self.radii.1 * t.cos());
        (cos * x - sin * y, sin * x + cos * y)
    }

    /// One cubic covering `step` radians from `start` (at most 90°).
    fn piece(&self, start: f64, step: f64) -> Seg {
        let alpha = 4.0 / 3.0 * (step / 4.0).tan();
        let (p0, p3) = (self.at(start), self.at(start + step));
        let (d0, d3) = (self.tangent(start), self.tangent(start + step));
        let c1 = (p0.0 + alpha * d0.0, p0.1 + alpha * d0.1);
        let c2 = (p3.0 - alpha * d3.0, p3.1 - alpha * d3.1);
        Seg::Cubic(point(c1), point(c2), point(p3))
    }
}

/// Signed angle from `u` to `v`.
fn angle(u: (f64, f64), v: (f64, f64)) -> f64 {
    let cross = u.0 * v.1 - u.1 * v.0;
    let dot = u.0 * v.0 + u.1 * v.1;
    cross.atan2(dot)
}

/// The previous curve's control point mirrored through `at`, when it was of `kind`.
fn reflect(previous: Option<(char, (f64, f64))>, kind: char, at: (f64, f64)) -> (f64, f64) {
    match previous {
        Some((k, c)) if k == kind => (2.0 * at.0 - c.0, 2.0 * at.1 - c.1),
        _ => at,
    }
}

fn lerp(a: (f64, f64), b: (f64, f64), t: f64) -> (f64, f64) {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

#[allow(clippy::cast_possible_truncation)] // icon coordinates are small
const fn point(p: (f64, f64)) -> Point {
    (p.0 as f32, p.1 as f32)
}

/// The smallest box around every point of `segs` (control points included).
pub fn bounds(segs: &[Seg]) -> Option<(Point, Point)> {
    let mut points = segs.iter().flat_map(|seg| match *seg {
        Seg::Move(p) | Seg::Line(p) => vec![p],
        Seg::Cubic(a, b, c) => vec![a, b, c],
        Seg::Close => Vec::new(),
    });
    let first = points.next()?;
    Some(points.fold((first, first), |(min, max), p| {
        (
            (min.0.min(p.0), min.1.min(p.1)),
            (max.0.max(p.0), max.1.max(p.1)),
        )
    }))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::float_cmp)]

    use super::*;

    fn close(a: Point, b: Point) -> bool {
        (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3
    }

    #[test]
    fn lines_with_implicit_repeats_and_relative_moves() {
        let segs = parse("M1 2 3 4l1-1h2v.5z m1,1").unwrap();
        assert_eq!(
            segs,
            vec![
                Seg::Move((1.0, 2.0)),
                Seg::Line((3.0, 4.0)),
                Seg::Line((4.0, 3.0)),
                Seg::Line((6.0, 3.0)),
                Seg::Line((6.0, 3.5)),
                Seg::Close,
                Seg::Move((2.0, 3.0)),
            ]
        );
    }

    #[test]
    fn compact_numbers_split_where_a_new_number_starts() {
        let segs = parse("M.5.5L-.63.25e1").unwrap();
        assert_eq!(segs, vec![Seg::Move((0.5, 0.5)), Seg::Line((-0.63, 2.5))]);
    }

    #[test]
    fn arc_flags_may_run_into_the_next_number() {
        let joined = parse("M0 0a1 1 0 011 1").unwrap();
        let spaced = parse("M0 0 a1 1 0 0 1 1 1").unwrap();
        assert_eq!(joined, spaced);
        let Some(Seg::Cubic(_, _, end)) = joined.last() else {
            panic!("an arc becomes curves");
        };
        assert!(close(*end, (1.0, 1.0)));
    }

    #[test]
    fn a_half_circle_arc_stays_on_its_circle() {
        let segs = parse("M0 0A5 5 0 0 1 10 0").unwrap();
        assert_eq!(segs.len(), 3, "move and two quarter curves");
        for seg in &segs[1..] {
            let Seg::Cubic(_, _, p) = seg else {
                panic!("curve expected");
            };
            let r = ((p.0 - 5.0).powi(2) + p.1.powi(2)).sqrt();
            assert!((r - 5.0).abs() < 1e-3, "on the circle: {p:?}");
        }
        // Sweep flag 1 from (0,0) to (10,0) goes through y < 0 (clockwise on screen).
        let Seg::Cubic(_, _, middle) = segs[1] else {
            panic!("curve expected");
        };
        assert!(close(middle, (5.0, -5.0)), "{middle:?}");
    }

    #[test]
    fn smooth_and_quadratic_curves_become_cubics() {
        let segs = parse("M0 0Q5 10 10 0T20 0").unwrap();
        let Seg::Cubic(c1, _, to) = segs[1] else {
            panic!("curve expected");
        };
        assert!(close(c1, (10.0 / 3.0, 20.0 / 3.0)));
        assert!(close(to, (10.0, 0.0)));
        let Seg::Cubic(reflected, _, _) = segs[2] else {
            panic!("curve expected");
        };
        // T mirrors the control (5,10) through (10,0) to (15,-10); its 2/3 point:
        assert!(close(reflected, (10.0 + 5.0 * 2.0 / 3.0, -20.0 / 3.0)));
        let s = parse("M0 0C0 1 1 1 1 0S2-1 2 0").unwrap();
        let Seg::Cubic(c1, _, _) = s[2] else {
            panic!("curve expected");
        };
        assert!(close(c1, (1.0, -1.0)));
    }

    #[test]
    fn bad_data_is_an_error() {
        assert_eq!(parse("1 2"), Err(PathError::Unexpected(0)));
        assert!(matches!(parse("M1"), Err(PathError::MissingNumber(_))));
        assert!(matches!(parse("M1 1X"), Err(PathError::Unexpected(_))));
        assert_eq!(parse(""), Ok(Vec::new()));
    }

    #[test]
    fn bounds_cover_every_point() {
        let segs = parse("M1 1L4 2L2 5z").unwrap();
        assert_eq!(bounds(&segs), Some(((1.0, 1.0), (4.0, 5.0))));
        assert_eq!(bounds(&[]), None);
    }
}
