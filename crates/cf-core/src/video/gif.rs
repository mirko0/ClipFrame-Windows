//! GIF export: frames reduced to a 256-colour palette with `NeuQuant` (the `color_quant`
//! crate, MIT) and written with the `gif` crate. Screen recordings change little between
//! frames, so each frame only stores the rectangle that changed, and identical frames just
//! lengthen the previous one.

use std::io::Write;

use gif::{DisposalMethod, Encoder, Frame, Repeat};

/// Quantizer speed: 1 is best, 30 fastest; 10 is the crate's recommended balance.
const SPEED: i32 = 10;

/// A GIF export failed.
#[derive(Debug, thiserror::Error)]
#[error("GIF encoding failed: {0}")]
pub struct GifError(#[from] gif::EncodingError);

/// Writes an animated GIF from BGRA frames of one size.
pub struct GifWriter<W: Write> {
    encoder: Encoder<W>,
    size: (u16, u16),
    /// The last frame pushed (BGRA), for finding what changed.
    previous: Vec<u8>,
    /// A frame waiting for its final delay: its changed rectangle (RGBA) and placement.
    pending: Option<Pending>,
    /// Rounding carried between frame delays, in milliseconds.
    carry_ms: u32,
}

impl<W: Write> std::fmt::Debug for GifWriter<W> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GifWriter")
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
struct Pending {
    rgba: Vec<u8>,
    rect: [u16; 4],
    delay_ms: u32,
}

impl<W: Write> GifWriter<W> {
    /// Starts a looping GIF of `width × height`.
    ///
    /// # Errors
    /// When writing the header fails.
    pub fn new(out: W, width: u16, height: u16) -> Result<Self, GifError> {
        let mut encoder = Encoder::new(out, width, height, &[])?;
        encoder.set_repeat(Repeat::Infinite)?;
        Ok(Self {
            encoder,
            size: (width, height),
            previous: Vec::new(),
            pending: None,
            carry_ms: 0,
        })
    }

    /// Adds a frame (BGRA, tightly packed, the GIF's size) shown for `delay_ms`.
    ///
    /// # Errors
    /// When writing fails or the frame has the wrong size.
    pub fn push(&mut self, bgra: &[u8], delay_ms: u32) -> Result<(), GifError> {
        let (w, h) = (usize::from(self.size.0), usize::from(self.size.1));
        if bgra.len() != w * h * 4 {
            return Err(GifError(gif::EncodingError::Format(
                gif::EncodingFormatError::MissingColorPalette,
            )));
        }
        let changed = if self.previous.is_empty() {
            Some([0, 0, self.size.0, self.size.1])
        } else {
            changed_rect(&self.previous, bgra, self.size.0)
        };
        match (changed, self.pending.as_mut()) {
            (None, Some(pending)) => pending.delay_ms += delay_ms,
            (None, None) => {}
            (Some(rect), _) => {
                self.flush()?;
                self.pending = Some(Pending {
                    rgba: crop_rgba(bgra, w, rect),
                    rect,
                    delay_ms,
                });
            }
        }
        self.previous.clear();
        self.previous.extend_from_slice(bgra);
        Ok(())
    }

    fn flush(&mut self) -> Result<(), GifError> {
        let Some(mut pending) = self.pending.take() else {
            return Ok(());
        };
        let [left, top, width, height] = pending.rect;
        let mut frame = Frame::from_rgba_speed(width, height, &mut pending.rgba, SPEED);
        frame.left = left;
        frame.top = top;
        frame.dispose = DisposalMethod::Keep;
        let total = pending.delay_ms + self.carry_ms;
        frame.delay = u16::try_from(total / 10).unwrap_or(u16::MAX).max(2);
        self.carry_ms = total.saturating_sub(u32::from(frame.delay) * 10);
        self.encoder.write_frame(&frame)?;
        Ok(())
    }

    /// Writes the last frame and the trailer.
    ///
    /// # Errors
    /// When writing fails.
    pub fn finish(mut self) -> Result<W, GifError> {
        self.flush()?;
        Ok(self.encoder.into_inner()?)
    }
}

/// The smallest rectangle `[left, top, width, height]` holding every pixel that differs,
/// `None` when the frames are equal.
fn changed_rect(a: &[u8], b: &[u8], w: u16) -> Option<[u16; 4]> {
    let row = usize::from(w) * 4;
    let rows = || a.chunks_exact(row).zip(b.chunks_exact(row));
    let top = rows().position(|(x, y)| x != y)?;
    let bottom = rows().rposition(|(x, y)| x != y)?;
    let (mut left, mut right) = (usize::from(w), 0);
    for (x, y) in rows().skip(top).take(bottom - top + 1) {
        let px = |i: usize| x[i * 4..i * 4 + 3] != y[i * 4..i * 4 + 3];
        if let Some(l) = (0..left).find(|&i| px(i)) {
            left = l;
        }
        if let Some(r) = (right..usize::from(w)).rev().find(|&i| px(i)) {
            right = r;
        }
    }
    if left > right {
        return None; // only alpha differed
    }
    let fit = |v: usize| u16::try_from(v).unwrap_or(u16::MAX);
    Some([
        fit(left),
        fit(top),
        fit(right - left + 1),
        fit(bottom - top + 1),
    ])
}

/// The rectangle of a BGRA frame `width` pixels wide, as opaque RGBA.
fn crop_rgba(bgra: &[u8], width: usize, [left, top, w, h]: [u16; 4]) -> Vec<u8> {
    let (left, top, w, h) = (
        usize::from(left),
        usize::from(top),
        usize::from(w),
        usize::from(h),
    );
    let mut out = Vec::with_capacity(w * h * 4);
    for y in top..top + h {
        let start = (y * width + left) * 4;
        for px in bgra[start..start + w * 4].as_chunks::<4>().0 {
            out.extend_from_slice(&[px[2], px[1], px[0], 255]);
        }
    }
    out
}

/// GIF size for an output of `size` limited to `max_width` (aspect kept, at least 16 px).
pub fn gif_size(size: (u32, u32), max_width: u32) -> (u16, u16) {
    let width = size.0.min(max_width).clamp(16, u32::from(u16::MAX));
    let height = u64::from(size.1) * u64::from(width) / u64::from(size.0.max(1));
    (
        u16::try_from(width).unwrap_or(u16::MAX),
        u16::try_from(height.max(16)).unwrap_or(u16::MAX),
    )
}

/// A rough file size for a GIF of `size` at `fps` lasting `duration_ms`: a full first frame
/// and, for screen content, about a fifth of the frame changing each frame.
pub fn estimate_bytes(size: (u16, u16), fps: u32, duration_ms: u64) -> u64 {
    let pixels = u64::from(size.0) * u64::from(size.1);
    let frames = duration_ms * u64::from(fps) / 1000;
    // About half a byte per pixel after LZW for UI content.
    pixels / 2 + frames * pixels / 10
}

/// `bytes` for people: `850 KB`, `12.4 MB`.
#[allow(clippy::cast_precision_loss)] // file sizes
pub fn format_size(bytes: u64) -> String {
    if bytes < 1_000_000 {
        format!("{} KB", bytes.div_ceil(1_000))
    } else {
        format!("{:.1} MB", bytes as f64 / 1_000_000.0)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn solid(w: usize, h: usize, bgr: [u8; 3]) -> Vec<u8> {
        std::iter::repeat_n([bgr[0], bgr[1], bgr[2], 255], w * h)
            .flatten()
            .collect()
    }

    #[test]
    fn writes_a_readable_animation_with_only_changes() {
        let a = solid(8, 6, [0, 0, 255]);
        let mut b = a.clone();
        b[(2 * 8 + 3) * 4] = 255; // one pixel changes
        let mut writer = GifWriter::new(Vec::new(), 8, 6).unwrap();
        writer.push(&a, 100).unwrap();
        writer.push(&a, 100).unwrap(); // identical: lengthens the first frame
        writer.push(&b, 100).unwrap();
        let bytes = writer.finish().unwrap();
        let mut decoder = gif::DecodeOptions::new()
            .read_info(bytes.as_slice())
            .unwrap();
        let first = decoder.read_next_frame().unwrap().unwrap().clone();
        assert_eq!((first.width, first.height, first.delay), (8, 6, 20));
        let second = decoder.read_next_frame().unwrap().unwrap().clone();
        assert_eq!(
            (second.left, second.top, second.width, second.height),
            (3, 2, 1, 1)
        );
        assert!(decoder.read_next_frame().unwrap().is_none());
    }

    #[test]
    fn wrong_sizes_are_refused() {
        let mut writer = GifWriter::new(Vec::new(), 4, 4).unwrap();
        assert!(writer.push(&[0; 10], 50).is_err());
    }

    #[test]
    fn sizes_and_estimates() {
        assert_eq!(gif_size((1920, 1080), 800), (800, 450));
        assert_eq!(gif_size((400, 300), 800), (400, 300));
        assert!(estimate_bytes((800, 450), 15, 10_000) > estimate_bytes((800, 450), 10, 10_000));
        assert_eq!(format_size(850_000), "850 KB");
        assert_eq!(format_size(12_400_000), "12.4 MB");
    }
}
