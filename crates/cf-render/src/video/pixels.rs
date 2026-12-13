//! Copies decoded RGB32 frames out of Media Foundation buffers into tightly packed,
//! top-down BGRA with opaque alpha. Rows may be bottom-up (negative pitch) and padded.

use windows::Win32::Media::MediaFoundation::{
    IMF2DBuffer, IMFMediaBuffer, IMFMediaType, IMFSample, MF_E_BUFFERTOOSMALL,
    MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE,
};
use windows::core::Interface as _;

use crate::GpuError;

/// A rectangle in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Area {
    pub left: u32,
    pub top: u32,
    pub width: u32,
    pub height: u32,
}

/// Where a frame's pixels lie in a decoded buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Layout {
    /// Decoded frame size: the buffer's columns and rows.
    pub frame: (u32, u32),
    /// Bytes from one row to the next when the buffer has no 2D lock; negative when the
    /// rows are stored bottom-up.
    pub stride: isize,
    /// The part of the frame that is copied out.
    pub area: Area,
}

impl Layout {
    /// The layout of `ty` (an RGB32 media type): its whole frame, rows `MF_MT_DEFAULT_STRIDE`
    /// apart (`width * 4` when the type doesn't say).
    pub(crate) fn of(ty: &IMFMediaType) -> Result<Self, GpuError> {
        let (width, height) = frame_size(ty)?;
        // SAFETY: plain getter on a valid media type; the key is a constant.
        let stride = unsafe { ty.GetUINT32(&MF_MT_DEFAULT_STRIDE) }
            .ok()
            .and_then(|raw| isize::try_from(raw.cast_signed()).ok())
            .filter(|&stride| stride != 0)
            .unwrap_or_else(|| isize::try_from(u64::from(width) * 4).unwrap_or(isize::MAX));
        Ok(Self {
            frame: (width, height),
            stride,
            area: Area {
                left: 0,
                top: 0,
                width,
                height,
            },
        })
    }

    /// The same buffer, copying only `area` (clamped to the frame).
    pub(crate) fn with_area(self, area: Area) -> Self {
        let left = area.left.min(self.frame.0);
        let top = area.top.min(self.frame.1);
        let area = Area {
            left,
            top,
            width: area.width.min(self.frame.0 - left),
            height: area.height.min(self.frame.1 - top),
        };
        Self { area, ..self }
    }

    /// The copied size in pixels.
    pub(crate) fn size(&self) -> (u32, u32) {
        (self.area.width, self.area.height)
    }
}

/// `MF_MT_FRAME_SIZE` of `ty` as (width, height).
pub(crate) fn frame_size(ty: &IMFMediaType) -> Result<(u32, u32), GpuError> {
    // SAFETY: plain getter on a valid media type; the key is a constant.
    let packed = unsafe { ty.GetUINT64(&MF_MT_FRAME_SIZE)? };
    Ok(unpack(packed))
}

/// Splits a packed `UINT64` attribute (frame size, frame rate) into its high and low halves.
pub(crate) fn unpack(packed: u64) -> (u32, u32) {
    let high = u32::try_from(packed >> 32).unwrap_or(0);
    let low = u32::try_from(packed & 0xFFFF_FFFF).unwrap_or(0);
    (high, low)
}

/// Replaces `out` with the pixels of `sample` described by `layout`.
pub(crate) fn copy_sample(
    sample: &IMFSample,
    layout: &Layout,
    out: &mut Vec<u8>,
) -> Result<(), GpuError> {
    // SAFETY: plain getters on a valid sample.
    let buffer = unsafe {
        if sample.GetBufferCount()? == 1 {
            sample.GetBufferByIndex(0)?
        } else {
            sample.ConvertToContiguousBuffer()?
        }
    };
    if let Ok(buffer_2d) = buffer.cast::<IMF2DBuffer>() {
        match copy_2d(&buffer_2d, layout, out) {
            Ok(()) => return Ok(()),
            Err(err) => tracing::debug!("2D lock failed ({}); locking linearly", err.0),
        }
    }
    copy_linear(&buffer, layout, out)
}

fn copy_2d(buffer: &IMF2DBuffer, layout: &Layout, out: &mut Vec<u8>) -> Result<(), GpuError> {
    let mut scanline0 = std::ptr::null_mut();
    let mut pitch = 0i32;
    // SAFETY: both out-pointers are valid; the buffer is unlocked below.
    unsafe { buffer.Lock2D(&raw mut scanline0, &raw mut pitch)? };
    let pitch = isize::try_from(pitch).unwrap_or(0);
    let rows = usize::try_from(layout.frame.1).unwrap_or(0);
    let row = usize::try_from(layout.frame.0).unwrap_or(0) * 4;
    let back = pitch.unsigned_abs() * rows.saturating_sub(1);
    let copied = if scanline0.is_null() || rows == 0 || pitch.unsigned_abs() < row {
        false
    } else {
        let (base, top) = if pitch < 0 {
            (scanline0.wrapping_sub(back).cast_const(), back)
        } else {
            (scanline0.cast_const(), 0)
        };
        // SAFETY: a locked 2D buffer holds the frame's `rows` rows of at least `row` bytes,
        // `pitch` apart from scanline 0, so [base, base + back + row) is readable until the
        // unlock below; whether the rows go up or down only moves where `base` is.
        let source = unsafe { std::slice::from_raw_parts(base, back + row) };
        copy_area(source, top, pitch, layout, out)
    };
    // SAFETY: paired with the successful Lock2D above.
    unsafe { buffer.Unlock2D()? };
    checked(copied)
}

fn copy_linear(
    buffer: &IMFMediaBuffer,
    layout: &Layout,
    out: &mut Vec<u8>,
) -> Result<(), GpuError> {
    let mut data = std::ptr::null_mut();
    let mut length = 0u32;
    // SAFETY: the out-pointers are valid; the buffer is unlocked below.
    unsafe { buffer.Lock(&raw mut data, None, Some(&raw mut length))? };
    let rows = usize::try_from(layout.frame.1).unwrap_or(0);
    let top = if layout.stride < 0 {
        layout.stride.unsigned_abs() * rows.saturating_sub(1)
    } else {
        0
    };
    let copied = if data.is_null() {
        false
    } else {
        // SAFETY: a locked buffer's `length` bytes from `data` are readable until the unlock.
        let source = unsafe { std::slice::from_raw_parts(data.cast_const(), length as usize) };
        copy_area(source, top, layout.stride, layout, out)
    };
    // SAFETY: paired with the successful Lock above.
    unsafe { buffer.Unlock()? };
    checked(copied)
}

fn checked(copied: bool) -> Result<(), GpuError> {
    if copied {
        Ok(())
    } else {
        Err(GpuError(MF_E_BUFFERTOOSMALL.into()))
    }
}

/// Copies `layout.area` from a buffer whose top frame row starts at `top` in `source`.
fn copy_area(source: &[u8], top: usize, pitch: isize, layout: &Layout, out: &mut Vec<u8>) -> bool {
    let first = isize::try_from(top).ok().and_then(|top| {
        let down = pitch.checked_mul(isize::try_from(layout.area.top).ok()?)?;
        let right = isize::try_from(layout.area.left).ok()?.checked_mul(4)?;
        top.checked_add(down)?.checked_add(right)
    });
    match first.and_then(|first| usize::try_from(first).ok()) {
        Some(first) => copy_rows(source, first, pitch, layout.size(), out),
        None => false,
    }
}

/// Replaces `out` with `size.1` rows of `size.0` BGRA pixels read from `src`, the first at
/// `first_row_offset` and each next one `pitch` bytes further (negative: the rows go up in
/// memory), with alpha forced to 255. False (and `out` unspecified) when a row falls
/// outside `src` or is wider than `pitch` (rows would overlap).
pub(crate) fn copy_rows(
    src: &[u8],
    first_row_offset: usize,
    pitch: isize,
    (width, height): (u32, u32),
    out: &mut Vec<u8>,
) -> bool {
    let row = usize::try_from(width)
        .unwrap_or(usize::MAX)
        .saturating_mul(4);
    out.clear();
    if row > pitch.unsigned_abs() {
        return false;
    }
    let Ok(first) = isize::try_from(first_row_offset) else {
        return false;
    };
    for y in 0..height {
        let start = isize::try_from(y)
            .ok()
            .and_then(|y| pitch.checked_mul(y))
            .and_then(|step| first.checked_add(step))
            .and_then(|start| usize::try_from(start).ok());
        let line = start.and_then(|start| src.get(start..start.checked_add(row)?));
        let Some(line) = line else { return false };
        out.extend_from_slice(line);
    }
    for pixel in out.as_chunks_mut::<4>().0 {
        pixel[3] = 255;
    }
    true
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    /// A 2×3 image with 12-byte rows (4 bytes of padding), alpha 0, pixel value = row.
    fn padded_top_down() -> Vec<u8> {
        (0u8..3)
            .flat_map(|y| [y, y, y, 0, y, y, y, 0, 9, 9, 9, 9])
            .collect()
    }

    #[test]
    fn copy_rows_drops_padding_and_forces_alpha() {
        let mut out = Vec::new();
        assert!(copy_rows(&padded_top_down(), 0, 12, (2, 3), &mut out));
        assert_eq!(
            out,
            [
                0, 0, 0, 255, 0, 0, 0, 255, 1, 1, 1, 255, 1, 1, 1, 255, 2, 2, 2, 255, 2, 2, 2, 255
            ]
        );
    }

    #[test]
    fn copy_rows_with_negative_pitch_flips_bottom_up_rows() {
        let mut out = Vec::new();
        assert!(copy_rows(&padded_top_down(), 24, -12, (1, 3), &mut out));
        assert_eq!(out, [2, 2, 2, 255, 1, 1, 1, 255, 0, 0, 0, 255]);
    }

    #[test]
    fn copy_rows_rejects_rows_outside_the_source() {
        let mut out = Vec::new();
        assert!(!copy_rows(&padded_top_down(), 0, 12, (2, 4), &mut out));
        assert!(!copy_rows(&padded_top_down(), 12, -24, (1, 2), &mut out));
        assert!(!copy_rows(&padded_top_down(), 0, 12, (4, 1), &mut out));
    }

    #[test]
    fn copy_rows_reuses_the_output_buffer() {
        let mut out = vec![7; 100];
        assert!(copy_rows(&padded_top_down(), 12, 12, (1, 1), &mut out));
        assert_eq!(out, [1, 1, 1, 255]);
    }

    #[test]
    fn copy_area_reads_an_offset_aperture_bottom_up() {
        let layout = Layout {
            frame: (2, 3),
            stride: -12,
            area: Area {
                left: 1,
                top: 1,
                width: 1,
                height: 2,
            },
        };
        let mut out = Vec::new();
        assert!(copy_area(&padded_top_down(), 24, -12, &layout, &mut out));
        assert_eq!(out, [1, 1, 1, 255, 0, 0, 0, 255]);
    }

    #[test]
    fn with_area_clamps_to_the_frame() {
        let layout = Layout {
            frame: (1920, 1088),
            stride: 7680,
            area: Area {
                left: 0,
                top: 0,
                width: 1920,
                height: 1088,
            },
        }
        .with_area(Area {
            left: 0,
            top: 0,
            width: 4000,
            height: 1080,
        });
        assert_eq!(layout.size(), (1920, 1080));
    }

    #[test]
    fn unpack_splits_high_and_low_halves() {
        assert_eq!(unpack((1280 << 32) | 0x2D0), (1280, 720));
    }
}
