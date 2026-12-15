//! Pixels of the on-screen drawing layer: pen strokes rasterized (antialiased, round caps)
//! into premultiplied BGRA, the format a layered window shows. All ink of a recording has
//! one colour, so overlapping strokes keep the stronger alpha instead of piling up.

/// How a stroke is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pen {
    /// Line width in pixels.
    pub width: f32,
    /// Colour, `0xRRGGBB`.
    pub rgb: u32,
    /// 0 (invisible) to 1.
    pub opacity: f32,
}

/// A premultiplied BGRA buffer with ink on it.
#[derive(Debug, Clone)]
pub struct Ink {
    width: usize,
    height: usize,
    pixels: Vec<u8>,
}

impl Ink {
    /// A transparent buffer of `width × height`.
    pub fn new(width: u32, height: u32) -> Self {
        let (width, height) = (width as usize, height as usize);
        Self {
            width,
            height,
            pixels: vec![0; width * height * 4],
        }
    }

    /// The pixels (premultiplied BGRA, top-down).
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Fills everything with black at `alpha` (1 makes a window catch clicks everywhere
    /// while staying invisible).
    pub fn clear(&mut self, alpha: u8) {
        for px in self.pixels.as_chunks_mut::<4>().0 {
            *px = [0, 0, 0, alpha];
        }
    }

    /// Draws a polyline with `pen`.
    pub fn stroke(&mut self, points: &[(f32, f32)], pen: Pen) {
        match points {
            [] => {}
            [p] => self.segment(*p, *p, pen),
            _ => {
                for pair in points.windows(2) {
                    self.segment(pair[0], pair[1], pen);
                }
            }
        }
    }

    /// Draws one round-capped segment.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )] // pixel coordinates, clamped to the buffer
    pub fn segment(&mut self, a: (f32, f32), b: (f32, f32), pen: Pen) {
        let Pen {
            width,
            rgb,
            opacity,
        } = pen;
        let r = (width / 2.0).max(0.5);
        let reach = r + 1.0;
        let clamp_x = |v: f32| (v.max(0.0) as usize).min(self.width);
        let clamp_y = |v: f32| (v.max(0.0) as usize).min(self.height);
        let (x0, x1) = (
            clamp_x(a.0.min(b.0) - reach),
            clamp_x(a.0.max(b.0) + reach + 1.0),
        );
        let (y0, y1) = (
            clamp_y(a.1.min(b.1) - reach),
            clamp_y(a.1.max(b.1) + reach + 1.0),
        );
        let color = [
            (rgb & 0xFF) as u8,
            (rgb >> 8 & 0xFF) as u8,
            (rgb >> 16 & 0xFF) as u8,
        ];
        let opacity = opacity.clamp(0.0, 1.0);
        for (x, y) in (y0..y1).flat_map(|y| (x0..x1).map(move |x| (x, y))) {
            let d = distance((x as f32 + 0.5, y as f32 + 0.5), a, b);
            let coverage = (r + 0.5 - d).clamp(0.0, 1.0) * opacity;
            if coverage > 0.0 {
                self.put(x, y, color, (coverage * 255.0).round() as u8);
            }
        }
    }

    fn put(&mut self, x: usize, y: usize, color: [u8; 3], alpha: u8) {
        let i = (y * self.width + x) * 4;
        if alpha <= self.pixels[i + 3] {
            return;
        }
        for (out, c) in self.pixels[i..i + 3].iter_mut().zip(color) {
            *out = premultiply(c, alpha);
        }
        self.pixels[i + 3] = alpha;
    }
}

#[allow(clippy::cast_possible_truncation)] // the product / 255 fits a byte
const fn premultiply(c: u8, alpha: u8) -> u8 {
    ((c as u16 * alpha as u16 + 127) / 255) as u8
}

/// Distance from `p` to the segment `a`–`b`.
fn distance(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p.0 - (a.0 + t * dx)).hypot(p.1 - (a.1 + t * dy))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pen(width: f32, rgb: u32, opacity: f32) -> Pen {
        Pen {
            width,
            rgb,
            opacity,
        }
    }

    fn alpha(ink: &Ink, x: usize, y: usize) -> u8 {
        ink.pixels()[(y * ink.width + x) * 4 + 3]
    }

    #[test]
    fn a_line_covers_its_path_only() {
        let mut ink = Ink::new(20, 10);
        ink.stroke(&[(2.0, 5.0), (17.0, 5.0)], pen(4.0, 0x00FF_0000, 1.0));
        assert_eq!(alpha(&ink, 10, 5), 255);
        assert_eq!(alpha(&ink, 10, 0), 0);
        let px = &ink.pixels()[(5 * 20 + 10) * 4..][..4];
        assert_eq!(px, [0, 0, 255, 255], "red in BGRA");
    }

    #[test]
    fn opacity_is_premultiplied_and_overlaps_keep_the_stronger() {
        let mut ink = Ink::new(10, 10);
        ink.stroke(&[(5.0, 5.0)], pen(6.0, 0x00FF_FFFF, 0.5));
        assert_eq!(alpha(&ink, 5, 5), 128);
        assert_eq!(ink.pixels()[(5 * 10 + 5) * 4], 128);
        ink.stroke(&[(5.0, 5.0)], pen(6.0, 0x00FF_FFFF, 0.25));
        assert_eq!(alpha(&ink, 5, 5), 128);
    }

    #[test]
    fn clearing_leaves_a_faint_background() {
        let mut ink = Ink::new(3, 3);
        ink.clear(1);
        assert!(
            ink.pixels()
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == [0, 0, 0, 1])
        );
        ink.segment((-50.0, -50.0), (-40.0, -40.0), pen(3.0, 0, 1.0)); // off the buffer
    }
}
